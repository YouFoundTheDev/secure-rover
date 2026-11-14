#![no_std]
#![no_main]
#![allow(dead_code)]

mod app;
mod rp2350_boot;

use app::StationFirmware;
use core::{cell::Cell, fmt::Write};
use defmt::info;
use embassy_executor::Spawner;
use embassy_rp::{
    adc::{self, Adc, Async, Channel, Config as AdcConfig},
    bind_interrupts,
    gpio::{Input, Pull},
    i2c::{self, I2c},
    peripherals::{I2C1, PIN_26, PIN_27, USB},
    Peri,
};
use embassy_sync::{
    blocking_mutex::{raw::CriticalSectionRawMutex, Mutex},
    signal::Signal,
};
use embassy_time::{Duration, Instant, Ticker, Timer};
use embedded_graphics::{
    mono_font::{ascii::FONT_5X8, MonoTextStyleBuilder},
    pixelcolor::BinaryColor,
    prelude::*,
    text::{Baseline, Text},
};
use heapless::String;
use rover_core::{FaultConfig, FaultMode, ManualDrive, Mode, Telemetry, PACKET_LEN};
use ssd1306::{mode, prelude::*, I2CDisplayInterface, Ssd1306Async};
use static_cell::StaticCell;
use {defmt_rtt as _, panic_probe as _};

type PacketSignal = Signal<CriticalSectionRawMutex, [u8; PACKET_LEN]>;
type SharedCommand = Mutex<CriticalSectionRawMutex, Cell<(Mode, ManualDrive)>>;
type SharedFault = Mutex<CriticalSectionRawMutex, Cell<FaultConfig>>;
type SharedTelemetry = Mutex<CriticalSectionRawMutex, Cell<Telemetry>>;

static DASHBOARD_COMMAND: StaticCell<SharedCommand> = StaticCell::new();
static FAULT_CONFIG: StaticCell<SharedFault> = StaticCell::new();
static TX_PACKET: StaticCell<PacketSignal> = StaticCell::new();
static TELEMETRY: StaticCell<SharedTelemetry> = StaticCell::new();

bind_interrupts!(struct Irqs {
    I2C1_IRQ => i2c::InterruptHandler<I2C1>;
    ADC_IRQ_FIFO => adc::InterruptHandler;
    USBCTRL_IRQ => embassy_rp::usb::InterruptHandler<USB>;
});

#[embassy_executor::main]
async fn main(spawner: Spawner) {
    let p = embassy_rp::init(Default::default());
    info!("Unit B control station firmware boot");

    let dashboard_command =
        DASHBOARD_COMMAND.init(Mutex::new(Cell::new((Mode::Manual, ManualDrive::STOP))));
    let fault_config = FAULT_CONFIG.init(Mutex::new(Cell::new(FaultConfig::default())));
    let tx_packet = TX_PACKET.init(Signal::new());
    let telemetry = TELEMETRY.init(Mutex::new(Cell::new(Telemetry::default())));

    let i2c = I2c::new_async(p.I2C1, p.PIN_3, p.PIN_2, Irqs, Default::default());
    let adc = Adc::new(p.ADC, Irqs, AdcConfig::default());

    let btn_jam = Input::new(p.PIN_6, Pull::Up);
    let btn_spoof = Input::new(p.PIN_7, Pull::Up);
    let btn_replay = Input::new(p.PIN_8, Pull::Up);
    let btn_flood = Input::new(p.PIN_9, Pull::Up);
    let btn_reset = Input::new(p.PIN_10, Pull::Up);
    let btn_estop = Input::new(p.PIN_11, Pull::Up);
    let btn_mode = Input::new(p.PIN_12, Pull::Up);
    let btn_enable = Input::new(p.PIN_13, Pull::Up);

    spawner.spawn(station_packet_task(dashboard_command, fault_config, tx_packet).unwrap());
    spawner.spawn(
        controls_task(
            adc,
            btn_jam,
            btn_spoof,
            btn_replay,
            btn_flood,
            btn_reset,
            btn_estop,
            btn_mode,
            btn_enable,
            p.PIN_26,
            p.PIN_27,
            dashboard_command,
            fault_config,
        )
        .unwrap(),
    );
    spawner.spawn(oled_task(i2c, telemetry, fault_config).unwrap());
    spawner.spawn(station_link_task(tx_packet, telemetry).unwrap());
    spawner.spawn(dashboard_task(dashboard_command, fault_config, telemetry).unwrap());

    loop {
        Timer::after_secs(1).await;
    }
}

#[embassy_executor::task]
async fn station_packet_task(
    dashboard_command: &'static SharedCommand,
    fault_config: &'static SharedFault,
    tx_packet: &'static PacketSignal,
) {
    let mut app = StationFirmware::new();
    let mut ticker = Ticker::every(Duration::from_millis(100));

    loop {
        let (mode, drive) = dashboard_command.lock(|shared| shared.get());
        let fault = fault_config.lock(|shared| shared.get());

        app.set_mode(mode);
        app.set_drive(drive);
        app.set_fault(fault);

        let packet = if fault.enabled && fault.mode == FaultMode::Replay {
            app.replay_packet()
                .unwrap_or_else(|| app.build_next_packet(now_ms()))
        } else {
            app.build_next_packet(now_ms())
        };

        tx_packet.signal(packet);
        ticker.next().await;
    }
}

#[embassy_executor::task]
async fn controls_task(
    mut adc: Adc<'static, Async>,
    btn_jam: Input<'static>,
    btn_spoof: Input<'static>,
    btn_replay: Input<'static>,
    btn_flood: Input<'static>,
    _btn_reset: Input<'static>,
    btn_estop: Input<'static>,
    btn_mode: Input<'static>,
    btn_enable: Input<'static>,
    pot_loss: Peri<'static, PIN_26>,
    pot_delay: Peri<'static, PIN_27>,
    dashboard_command: &'static SharedCommand,
    fault_config: &'static SharedFault,
) {
    let mut loss_pot = Channel::new_pin(pot_loss, Pull::None);
    let mut delay_pot = Channel::new_pin(pot_delay, Pull::None);
    let mut ticker = Ticker::every(Duration::from_millis(120));

    loop {
        let loss_raw = adc.read(&mut loss_pot).await.unwrap_or(0);
        let delay_raw = adc.read(&mut delay_pot).await.unwrap_or(0);
        let loss_percent = ((u32::from(loss_raw) * 100) / 4095) as u8;
        let delay_ms = ((u32::from(delay_raw) * 1000) / 4095) as u16;

        let mode = if btn_mode.is_low() {
            Mode::Patrol
        } else {
            Mode::Manual
        };
        let drive = if btn_enable.is_low() {
            ManualDrive {
                throttle: 250,
                steering: 0,
            }
        } else {
            ManualDrive::STOP
        };

        let fault_mode = if btn_estop.is_low() {
            FaultMode::Flood
        } else if btn_replay.is_low() {
            FaultMode::Replay
        } else if btn_spoof.is_low() {
            FaultMode::Spoof
        } else if btn_flood.is_low() {
            FaultMode::Flood
        } else if btn_jam.is_low() {
            FaultMode::Loss
        } else {
            FaultMode::None
        };

        let fault = FaultConfig {
            mode: fault_mode,
            enabled: fault_mode != FaultMode::None,
            loss_percent,
            delay_ms,
        };

        dashboard_command.lock(|shared| shared.set((mode, drive)));
        fault_config.lock(|shared| shared.set(fault));
        ticker.next().await;
    }
}

#[embassy_executor::task]
async fn station_link_task(
    tx_packet: &'static PacketSignal,
    telemetry_state: &'static SharedTelemetry,
) {
    loop {
        let packet = tx_packet.wait().await;
        send_packet_to_rover(packet).await;

        if let Some(telemetry) = receive_rover_telemetry().await {
            let _ = postcard::to_vec_cobs::<_, 96>(&telemetry);
            telemetry_state.lock(|shared| shared.set(telemetry));
        }
    }
}

#[embassy_executor::task]
async fn dashboard_task(
    dashboard_command: &'static SharedCommand,
    fault_config: &'static SharedFault,
    telemetry_state: &'static SharedTelemetry,
) {
    loop {
        let _ = dashboard_command.lock(|shared| shared.get());
        let _ = fault_config.lock(|shared| shared.get());
        let _ = telemetry_state.lock(|shared| shared.get());
        // TODO: replace this stub with CYW43 + embassy-net dashboard serving.
        Timer::after_millis(50).await;
    }
}

#[embassy_executor::task]
async fn oled_task(
    i2c: I2c<'static, I2C1, i2c::Async>,
    telemetry_state: &'static SharedTelemetry,
    fault_state: &'static SharedFault,
) {
    let interface = I2CDisplayInterface::new(i2c);
    let mut display = Ssd1306Async::new(interface, DisplaySize128x64, DisplayRotation::Rotate0)
        .into_buffered_graphics_mode();
    let _ = display.init().await;
    let _ = render_station_boot(&mut display).await;
    Timer::after_millis(700).await;

    loop {
        let telemetry = telemetry_state.lock(|shared| shared.get());
        let fault = fault_state.lock(|shared| shared.get());
        let _ = render_station_oled(&mut display, telemetry, fault).await;
        Timer::after_millis(250).await;
    }
}

async fn send_packet_to_rover(packet: [u8; PACKET_LEN]) {
    let _ = packet;
    // TODO: hook to CYW43/embassy-net UDP send to Unit A.
}

async fn receive_rover_telemetry() -> Option<Telemetry> {
    // TODO: hook to CYW43/embassy-net UDP receive from Unit A.
    None
}

async fn render_station_oled<DI>(
    display: &mut Ssd1306Async<
        DI,
        DisplaySize128x64,
        mode::BufferedGraphicsModeAsync<DisplaySize128x64>,
    >,
    telemetry: Telemetry,
    fault: FaultConfig,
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

    let _ = write!(line, "SECURE STATION");
    Text::with_baseline(&line, Point::new(0, 0), style, Baseline::Top)
        .draw(display)
        .map_err(|_| ())?;

    line.clear();
    let _ = write!(line, "FAULT {:?}", fault.mode);
    Text::with_baseline(&line, Point::new(0, 11), style, Baseline::Top)
        .draw(display)
        .map_err(|_| ())?;

    line.clear();
    let _ = write!(
        line,
        "LOSS {:03}% DLY {:04}",
        fault.loss_percent, fault.delay_ms
    );
    Text::with_baseline(&line, Point::new(0, 22), style, Baseline::Top)
        .draw(display)
        .map_err(|_| ())?;

    line.clear();
    let _ = write!(line, "ROVER {:?}", telemetry.state);
    Text::with_baseline(&line, Point::new(0, 33), style, Baseline::Top)
        .draw(display)
        .map_err(|_| ())?;

    line.clear();
    let _ = write!(line, "THREAT {:03}", telemetry.threat_score);
    Text::with_baseline(&line, Point::new(0, 44), style, Baseline::Top)
        .draw(display)
        .map_err(|_| ())?;

    line.clear();
    let _ = write!(line, "SEQ {}", telemetry.last_sequence);
    Text::with_baseline(&line, Point::new(0, 55), style, Baseline::Top)
        .draw(display)
        .map_err(|_| ())?;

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
        ("OLED READY", 11),
        ("GP2 SDA", 22),
        ("GP3 SCL", 33),
        ("FAULT HUB", 44),
        ("BOOT OK", 55),
    ] {
        Text::with_baseline(text, Point::new(0, y), style, Baseline::Top)
            .draw(display)
            .map_err(|_| ())?;
    }

    display.flush().await.map_err(|_| ())
}

fn now_ms() -> u32 {
    Instant::now().as_millis().min(u64::from(u32::MAX)) as u32
}
