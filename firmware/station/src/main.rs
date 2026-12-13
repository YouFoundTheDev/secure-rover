#![no_std]
#![no_main]
#![allow(dead_code)]

mod rp2350_boot;
#[cfg(feature = "wifi")]
mod wifi_link;

use core::fmt::Write;

use defmt::info;
use embassy_executor::Spawner;
use embassy_rp::{
    adc::{self, Adc, Async, Channel, Config as AdcConfig},
    bind_interrupts,
    gpio::{Input, Pull},
    i2c::{self, I2c},
    peripherals::I2C1,
};
#[cfg(feature = "wifi")]
use embassy_rp::peripherals::{DMA_CH0, PIO0};
use embassy_time::{Duration, Instant, Ticker, Timer};
use embedded_graphics::{
    mono_font::{ascii::FONT_5X8, MonoTextStyleBuilder},
    pixelcolor::BinaryColor,
    prelude::*,
    text::{Baseline, Text},
};
use heapless::String;
use rover_core::{FaultMode, LinkStatus, Mode, RoverState};
#[cfg(feature = "wifi")]
use rover_core::decode_telemetry_packet;
use ssd1306::{mode, prelude::*, I2CDisplayInterface, Ssd1306Async};
#[cfg(feature = "wifi")]
use station_core::{decode_dashboard_command, encode_station_report};
use station_core::{
    AuthoritySource, DashboardCommandState, REMOTE_AUTHORITY_TIMEOUT_MS, StationRuntime,
};
use {defmt_rtt as _, panic_probe as _};

const ADC_MAX: u32 = 4095;
const CONTROL_PERIOD_MS: u64 = station_core::CONTROL_PERIOD_MS as u64;
const OLED_ADDRESS_NOTE: &str = "OLED GP2/GP3";

#[cfg(feature = "wifi")]
struct WifiDeferred {
    spawner: Spawner,
    pio0: embassy_rp::Peri<'static, embassy_rp::peripherals::PIO0>,
    pwr_pin: embassy_rp::Peri<'static, embassy_rp::peripherals::PIN_23>,
    dio_pin: embassy_rp::Peri<'static, embassy_rp::peripherals::PIN_24>,
    cs_pin: embassy_rp::Peri<'static, embassy_rp::peripherals::PIN_25>,
    clk_pin: embassy_rp::Peri<'static, embassy_rp::peripherals::PIN_29>,
    dma: embassy_rp::Peri<'static, embassy_rp::peripherals::DMA_CH0>,
}

bind_interrupts!(struct Irqs {
    I2C1_IRQ => i2c::InterruptHandler<I2C1>;
    ADC_IRQ_FIFO => adc::InterruptHandler;
    #[cfg(feature = "wifi")]
    PIO0_IRQ_0 => embassy_rp::pio::InterruptHandler<PIO0>;
    #[cfg(feature = "wifi")]
    DMA_IRQ_0 => embassy_rp::dma::InterruptHandler<DMA_CH0>;
});

#[embassy_executor::main]
async fn main(spawner: Spawner) {
    #[cfg(not(feature = "wifi"))]
    let _ = &spawner;

    let p = embassy_rp::init(Default::default());
    info!("Unit B control station local hardware firmware boot");

    #[cfg(feature = "wifi")]
    let mut wifi = Some(WifiDeferred {
        spawner,
        pio0: p.PIO0,
        pwr_pin: p.PIN_23,
        dio_pin: p.PIN_24,
        cs_pin: p.PIN_25,
        clk_pin: p.PIN_29,
        dma: p.DMA_CH0,
    });
    #[cfg(not(feature = "wifi"))]
    let mut wifi = ();

    let i2c = I2c::new_async(p.I2C1, p.PIN_3, p.PIN_2, Irqs, Default::default());
    let interface = I2CDisplayInterface::new(i2c);
    let mut display = Ssd1306Async::new(interface, DisplaySize128x64, DisplayRotation::Rotate0)
        .into_buffered_graphics_mode();
    let _ = display.init().await;
    display.clear_buffer();
    let _ = display.flush().await;

    let _ = render_station_boot(&mut display).await;
    Timer::after_millis(700).await;

    let mut adc = Adc::new(p.ADC, Irqs, AdcConfig::default());
    let mut loss_pot = Channel::new_pin(p.PIN_26, Pull::None);
    let mut delay_pot = Channel::new_pin(p.PIN_27, Pull::None);
    let inputs = ControlInputs {
        jam: Input::new(p.PIN_6, Pull::Up),
        spoof: Input::new(p.PIN_7, Pull::Up),
        replay: Input::new(p.PIN_8, Pull::Up),
        flood: Input::new(p.PIN_9, Pull::Up),
        reset: Input::new(p.PIN_10, Pull::Up),
        estop: Input::new(p.PIN_11, Pull::Up),
        mode: Input::new(p.PIN_12, Pull::Up),
        enable: Input::new(p.PIN_13, Pull::Up),
    };

    let mut runtime = StationRuntime::new();
    let mut local = InputSourceState::default();
    let mut remote = RemoteSourceState::default();
    let mut edges = ButtonEdges::default();
    let mut ticker = Ticker::every(Duration::from_millis(CONTROL_PERIOD_MS));

    let _ = render_station_oled(
        &mut display,
        DisplayState::from_runtime(
            runtime.snapshot(),
            false,
            false,
            0,
            AuthoritySource::Local,
        ),
    )
    .await;

    loop {
        start_wifi_if_pending(&mut wifi);
        let now = now_ms();
        let snapshot = ButtonSnapshot::read(&inputs);
        let presses = edges.update(snapshot);
        apply_button_presses(&mut local, presses, now);

        update_pots(&mut local, &mut adc, &mut loss_pot, &mut delay_pot, now).await;
        receive_dashboard_commands(&mut remote);
        let (wifi_ready, wifi_error, wifi_stage) = update_wireless_status();
        runtime.set_transport_status(wifi_ready, wifi_error);
        receive_rover_telemetry(&mut runtime);

        let authority = apply_authority(&mut runtime, &mut local, &mut remote, now);
        send_control_update(&mut runtime, now);
        queue_station_report(&runtime, wifi_ready, wifi_error, wifi_stage, authority);
        let _ = render_station_oled(
            &mut display,
            DisplayState::from_runtime(runtime.snapshot(), wifi_ready, wifi_error, wifi_stage, authority),
        )
        .await;

        ticker.next().await;
    }
}

fn start_wifi_if_pending(
    #[cfg(feature = "wifi")] wifi: &mut Option<WifiDeferred>,
    #[cfg(not(feature = "wifi"))] _wifi: &mut (),
) {
    #[cfg(feature = "wifi")]
    if let Some(wifi) = wifi.take() {
        wifi_link::start(
            &wifi.spawner,
            wifi.pio0,
            wifi.pwr_pin,
            wifi.dio_pin,
            wifi.cs_pin,
            wifi.clk_pin,
            wifi.dma,
        );
    }
}

#[derive(Clone, Copy)]
struct DisplayState {
    mode: Mode,
    attack: FaultMode,
    armed: bool,
    estop: bool,
    loss_percent: u8,
    delay_percent: u8,
    delay_ms: u16,
    reset_count: u16,
    wifi_ready: bool,
    wifi_error: bool,
    wifi_stage: u8,
    last_telemetry_ms: u32,
    rover_state: Option<RoverState>,
    rover_link: LinkStatus,
    rover_threat: u8,
    rover_last_sequence: u32,
    authority: AuthoritySource,
}

impl DisplayState {
    fn from_runtime(
        snapshot: station_core::StationSnapshot,
        wifi_ready: bool,
        wifi_error: bool,
        wifi_stage: u8,
        authority: AuthoritySource,
    ) -> Self {
        Self {
            mode: snapshot.mode,
            attack: snapshot.attack,
            armed: snapshot.armed,
            estop: snapshot.estop,
            loss_percent: snapshot.loss_percent,
            delay_percent: snapshot.delay_percent,
            delay_ms: snapshot.delay_ms,
            reset_count: snapshot.reset_count,
            wifi_ready,
            wifi_error,
            wifi_stage,
            last_telemetry_ms: snapshot.last_telemetry_ms,
            rover_state: Some(snapshot.rover.state),
            rover_link: snapshot.rover.link_status,
            rover_threat: snapshot.rover.threat_score,
            rover_last_sequence: snapshot.rover.last_sequence,
            authority,
        }
    }
}

#[derive(Clone, Copy, Default)]
struct InputSourceState {
    desired: DashboardCommandState,
    override_until_ms: u32,
}

#[derive(Clone, Copy, Default)]
struct RemoteSourceState {
    desired: DashboardCommandState,
    override_until_ms: u32,
    last_reset_count: u16,
}

impl InputSourceState {
    fn mark_active(&mut self, now_ms: u32) {
        self.override_until_ms = now_ms.wrapping_add(REMOTE_AUTHORITY_TIMEOUT_MS);
    }
}

struct ControlInputs {
    jam: Input<'static>,
    spoof: Input<'static>,
    replay: Input<'static>,
    flood: Input<'static>,
    reset: Input<'static>,
    estop: Input<'static>,
    mode: Input<'static>,
    enable: Input<'static>,
}

#[derive(Clone, Copy, Default)]
struct ButtonSnapshot {
    jam: bool,
    spoof: bool,
    replay: bool,
    flood: bool,
    reset: bool,
    estop: bool,
    mode: bool,
    enable: bool,
}

impl ButtonSnapshot {
    fn read(inputs: &ControlInputs) -> Self {
        Self {
            jam: inputs.jam.is_low(),
            spoof: inputs.spoof.is_low(),
            replay: inputs.replay.is_low(),
            flood: inputs.flood.is_low(),
            reset: inputs.reset.is_low(),
            estop: inputs.estop.is_low(),
            mode: inputs.mode.is_low(),
            enable: inputs.enable.is_low(),
        }
    }
}

#[derive(Clone, Copy, Default)]
struct ButtonPresses {
    jam: bool,
    spoof: bool,
    replay: bool,
    flood: bool,
    reset: bool,
    estop: bool,
    mode: bool,
    enable: bool,
}

#[derive(Default)]
struct ButtonEdges {
    previous: ButtonSnapshot,
}

impl ButtonEdges {
    fn update(&mut self, current: ButtonSnapshot) -> ButtonPresses {
        let presses = ButtonPresses {
            jam: current.jam && !self.previous.jam,
            spoof: current.spoof && !self.previous.spoof,
            replay: current.replay && !self.previous.replay,
            flood: current.flood && !self.previous.flood,
            reset: current.reset && !self.previous.reset,
            estop: current.estop && !self.previous.estop,
            mode: current.mode && !self.previous.mode,
            enable: current.enable && !self.previous.enable,
        };

        self.previous = current;
        presses
    }
}

fn apply_button_presses(state: &mut InputSourceState, presses: ButtonPresses, now_ms: u32) {
    if presses.reset {
        let loss_percent = state.desired.loss_percent;
        let delay_ms = state.desired.delay_ms;
        let reset_count = state.desired.reset_count.wrapping_add(1);
        state.desired = DashboardCommandState {
            loss_percent,
            delay_ms,
            reset_count,
            ..DashboardCommandState::default()
        };
        state.mark_active(now_ms);
        return;
    }

    if presses.estop {
        state.desired.estop = true;
        state.desired.armed = false;
        state.desired.attack = FaultMode::None;
        state.desired.mode = Mode::Hold;
        state.desired.drive = rover_core::ManualDrive::STOP;
        state.mark_active(now_ms);
        return;
    }

    if state.desired.estop {
        return;
    }

    if presses.mode {
        state.desired.mode = next_mode(state.desired.mode);
        state.mark_active(now_ms);
    }

    if presses.enable {
        state.desired.armed = !state.desired.armed;
        state.mark_active(now_ms);
    }

    if presses.jam {
        state.desired.attack = FaultMode::Loss;
        state.mark_active(now_ms);
    } else if presses.spoof {
        state.desired.attack = FaultMode::Spoof;
        state.mark_active(now_ms);
    } else if presses.replay {
        state.desired.attack = FaultMode::Replay;
        state.mark_active(now_ms);
    } else if presses.flood {
        state.desired.attack = FaultMode::Flood;
        state.mark_active(now_ms);
    }
}

async fn update_pots(
    state: &mut InputSourceState,
    adc: &mut Adc<'static, Async>,
    loss_pot: &mut Channel<'static>,
    delay_pot: &mut Channel<'static>,
    now_ms: u32,
) {
    let loss_raw = adc.read(loss_pot).await.unwrap_or(0);
    let delay_raw = adc.read(delay_pot).await.unwrap_or(0);

    let loss_percent = percent_from_adc(loss_raw);
    let delay_percent = percent_from_adc(delay_raw);
    let delay_ms = u16::from(delay_percent) * 10;

    if state.desired.loss_percent != loss_percent || state.desired.delay_ms != delay_ms {
        state.desired.loss_percent = loss_percent;
        state.desired.delay_ms = delay_ms;
        state.mark_active(now_ms);
    }
}

fn percent_from_adc(raw: u16) -> u8 {
    ((u32::from(raw).min(ADC_MAX) * 100) / ADC_MAX) as u8
}

fn next_mode(mode: Mode) -> Mode {
    match mode {
        Mode::Hold => Mode::Manual,
        Mode::Manual => Mode::Patrol,
        Mode::Patrol => Mode::Hold,
    }
}

fn update_wireless_status() -> (bool, bool, u8) {
    #[cfg(feature = "wifi")]
    {
        return (
            wifi_link::is_ready(),
            wifi_link::has_error(),
            wifi_link::stage(),
        );
    }

    #[cfg(not(feature = "wifi"))]
    {
        (false, false, 0)
    }
}

fn receive_rover_telemetry(runtime: &mut StationRuntime) {
    #[cfg(feature = "wifi")]
    while let Some(packet) = wifi_link::try_recv_telemetry_packet() {
        if let Ok(decoded) = decode_telemetry_packet(&packet) {
            runtime.accept_telemetry_payload(decoded.payload, now_ms());
        }
    }

    #[cfg(not(feature = "wifi"))]
    let _ = runtime;
}

fn receive_dashboard_commands(remote: &mut RemoteSourceState) {
    #[cfg(not(feature = "wifi"))]
    let _ = remote;

    #[cfg(feature = "wifi")]
    while let Some(packet) = wifi_link::try_recv_dashboard_command() {
        if let Ok(command) = decode_dashboard_command(&packet) {
            remote.desired = command;
            remote.override_until_ms = now_ms().wrapping_add(REMOTE_AUTHORITY_TIMEOUT_MS);
        }
    }
}

fn apply_authority(
    runtime: &mut StationRuntime,
    local: &mut InputSourceState,
    remote: &mut RemoteSourceState,
    now_ms: u32,
) -> AuthoritySource {
    let local_reset = local.desired.reset_count;
    if remote.desired.reset_count != remote.last_reset_count {
        remote.last_reset_count = remote.desired.reset_count;
        runtime.soft_reset();
    } else if local_reset != 0 && local_reset == local.desired.reset_count {
        // local reset is edge-driven via incremented counter; once observed,
        // consume it and reset runtime.
        runtime.soft_reset();
        local.desired.reset_count = 0;
    }

    let authority = if local.override_until_ms.wrapping_sub(now_ms) < u32::MAX / 2
        && local.override_until_ms > now_ms
    {
        AuthoritySource::Local
    } else if remote.override_until_ms.wrapping_sub(now_ms) < u32::MAX / 2
        && remote.override_until_ms > now_ms
    {
        AuthoritySource::Remote
    } else {
        AuthoritySource::Local
    };

    let selected = match authority {
        AuthoritySource::Local => local.desired,
        AuthoritySource::Remote => remote.desired,
    };

    runtime.set_mode(selected.mode);
    runtime.set_attack_mode(selected.attack);
    runtime.set_loss_percent(selected.loss_percent);
    runtime.set_delay_ms(selected.delay_ms);
    runtime.set_drive(selected.drive);
    runtime.set_armed(selected.armed);
    runtime.set_estop(local.desired.estop || selected.estop);

    authority
}

fn send_control_update(runtime: &mut StationRuntime, now_ms: u32) {
    for packet in runtime.build_outbound_packets(now_ms) {
        queue_control_packet(packet);
    }
}

fn queue_station_report(
    runtime: &StationRuntime,
    wifi_ready: bool,
    wifi_error: bool,
    wifi_stage: u8,
    authority: AuthoritySource,
) {
    #[cfg(feature = "wifi")]
    if let Ok(packet) = encode_station_report(&station_core::StationReport {
        snapshot: runtime.snapshot(),
        authority,
        wifi_ready,
        wifi_error,
        wifi_stage,
    }) {
        wifi_link::queue_station_report(packet);
    }

    #[cfg(not(feature = "wifi"))]
    let _ = (runtime, wifi_ready, wifi_error, wifi_stage, authority);
}

fn queue_control_packet(packet: [u8; rover_core::PACKET_LEN]) {
    #[cfg(feature = "wifi")]
    wifi_link::queue_control_packet(packet);

    #[cfg(not(feature = "wifi"))]
    let _ = packet;
}

async fn render_station_oled<DI>(
    display: &mut Ssd1306Async<
        DI,
        DisplaySize128x64,
        mode::BufferedGraphicsModeAsync<DisplaySize128x64>,
    >,
    state: DisplayState,
) -> Result<(), ()>
where
    DI: display_interface::AsyncWriteOnlyDataCommand,
{
    let style = MonoTextStyleBuilder::new()
        .font(&FONT_5X8)
        .text_color(BinaryColor::On)
        .build();
    let mut line: String<32> = String::new();
    display.clear_buffer();

    draw_line(display, style, 0, "SECURE STATION")?;

    line.clear();
    let _ = write!(
        line,
        "MODE {} ARM {}",
        mode_label(state.mode),
        if state.armed { "ON" } else { "OFF" }
    );
    draw_line(display, style, 11, &line)?;

    line.clear();
    let _ = write!(
        line,
        "ATK  {} L{:03} D{:03}",
        attack_label(state.attack),
        state.loss_percent,
        state.delay_percent
    );
    draw_line(display, style, 22, &line)?;

    line.clear();
    let _ = write!(line, "LINK {}", link_label(state));
    draw_line(display, style, 33, &line)?;

    line.clear();
    let _ = write!(
        line,
        "ROV  {} T{:03}",
        state.rover_state.map(state_label).unwrap_or("---"),
        state.rover_threat
    );
    draw_line(display, style, 44, &line)?;

    line.clear();
    let _ = write!(
        line,
        "SEQ {:04} {}",
        state.rover_last_sequence % 10_000,
        authority_label(state.authority)
    );
    draw_line(display, style, 55, &line)?;

    display.flush().await.map_err(|_| ())
}

async fn render_station_boot<DI>(
    display: &mut Ssd1306Async<
        DI,
        DisplaySize128x64,
        mode::BufferedGraphicsModeAsync<DisplaySize128x64>,
    >,
) -> Result<(), ()>
where
    DI: display_interface::AsyncWriteOnlyDataCommand,
{
    let style = MonoTextStyleBuilder::new()
        .font(&FONT_5X8)
        .text_color(BinaryColor::On)
        .build();

    display.clear_buffer();

    for (text, y) in [
        ("SECURE STATION", 0),
        ("LOCAL CONTROL", 11),
        ("8 BUTTONS READY", 22),
        ("POTS GP26/27", 33),
        (OLED_ADDRESS_NOTE, 44),
        ("BOOT OK", 55),
    ] {
        draw_line(display, style, y, text)?;
    }

    display.flush().await.map_err(|_| ())
}

fn mode_label(mode: Mode) -> &'static str {
    match mode {
        Mode::Manual => "MANUAL",
        Mode::Patrol => "PATROL",
        Mode::Hold => "HOLD",
    }
}

fn attack_label(mode: FaultMode) -> &'static str {
    match mode {
        FaultMode::None => "NONE",
        FaultMode::Loss => "JAM",
        FaultMode::Delay => "DELAY",
        FaultMode::Spoof => "SPOOF",
        FaultMode::Replay => "REPLAY",
        FaultMode::Flood => "FLOOD",
    }
}

fn state_label(state: RoverState) -> &'static str {
    match state {
        RoverState::Boot => "BOOT",
        RoverState::Ready => "READY",
        RoverState::Manual => "MAN",
        RoverState::Patrol => "PTRL",
        RoverState::UnderAttack => "ALRT",
        RoverState::SafeMode => "SAFE",
        RoverState::Recovery => "RCVR",
    }
}

fn link_label(state: DisplayState) -> &'static str {
    if state.wifi_error {
        return wifi_stage_label(state.wifi_stage);
    }

    if !state.wifi_ready {
        return wifi_stage_label(state.wifi_stage);
    }

    if state.last_telemetry_ms == 0 {
        return "NO ROVER";
    }

    if now_ms().wrapping_sub(state.last_telemetry_ms) > 900 {
        return "STALE";
    }

    match state.rover_link {
        LinkStatus::NoSession => "UDP OK",
        LinkStatus::Healthy => "LINK OK",
        LinkStatus::Degraded => "DEGRADED",
        LinkStatus::Lost => "LOST",
    }
}

fn authority_label(authority: AuthoritySource) -> &'static str {
    match authority {
        AuthoritySource::Local => "LOCAL",
        AuthoritySource::Remote => "REMOTE",
    }
}

fn wifi_stage_label(stage: u8) -> &'static str {
    match stage {
        0 => "WIFI OFF",
        1 => "WIFI SPAWN",
        2 => "FW LOAD",
        3 => "CLM LOAD",
        4 => "NVRAM LOAD",
        5 => "PRE PIO",
        6 => "POST PIO",
        7 => "PRE DMA",
        8 => "POST DMA",
        9 => "PRE SPI",
        10 => "POST SPI",
        11 => "PRE STATE",
        12 => "POST STATE",
        13 => "PRE NEW",
        14 => "POST NEW",
        15 => "PRE RUN",
        16 => "POST RUN",
        17 => "PRE INIT",
        18 => "POST INIT",
        19 => "PRE NET",
        20 => "POST NET",
        21 => "PRE AP",
        22 => "AP UP",
        23 => "UDP UP",
        _ => "WIFI WAIT",
    }
}

fn now_ms() -> u32 {
    Instant::now().as_millis().min(u64::from(u32::MAX)) as u32
}

fn draw_line(
    display: &mut impl DrawTarget<Color = BinaryColor>,
    style: embedded_graphics::mono_font::MonoTextStyle<'static, BinaryColor>,
    y: i32,
    text: &str,
) -> Result<(), ()> {
    Text::with_baseline(text, Point::new(0, y), style, Baseline::Top)
        .draw(display)
        .map(|_| ())
        .map_err(|_| ())
}
