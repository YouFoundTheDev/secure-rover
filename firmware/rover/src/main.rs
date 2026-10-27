#![no_std]
#![no_main]
#![allow(dead_code)]

mod app;
mod drivers;

use app::RoverFirmware;
use core::cell::Cell;
use defmt::info;
use drivers::{DigitalOutput, PwmOutput, RoverDrive, Tb6612Motor};
use embassy_executor::Spawner;
use embassy_rp::{
    bind_interrupts,
    block::{item_image_type_exe, item_vector_table, Architecture, Block, Security},
    gpio::{Input, Level, Output, Pull},
    i2c::{self, I2c},
    peripherals::{I2C1, PIO0, USB},
    pwm::{Config as PwmConfig, Pwm, SetDutyCycle},
};
use embassy_sync::{
    blocking_mutex::{raw::CriticalSectionRawMutex, Mutex},
    signal::Signal,
};
use embassy_time::{Duration, Instant, Ticker, Timer};
use rover_core::{MotorOutput, Telemetry, PACKET_LEN};
use static_cell::StaticCell;
use {defmt_rtt as _, panic_probe as _};

type PacketSignal = Signal<CriticalSectionRawMutex, [u8; PACKET_LEN]>;
type MotorSignal = Signal<CriticalSectionRawMutex, MotorOutput>;
type SharedTelemetry = Mutex<CriticalSectionRawMutex, Cell<Telemetry>>;
type SharedSensors = Mutex<CriticalSectionRawMutex, Cell<SensorSnapshot>>;

static RX_PACKET: StaticCell<PacketSignal> = StaticCell::new();
static MOTORS: StaticCell<MotorSignal> = StaticCell::new();
static TELEMETRY: StaticCell<SharedTelemetry> = StaticCell::new();
static SENSORS: StaticCell<SharedSensors> = StaticCell::new();

#[link_section = ".start_block"]
#[used]
static IMAGE_DEF: Block<3> = Block::new([
    item_image_type_exe(Security::Secure, Architecture::Arm),
    item_vector_table(0x1000_0100)[0],
    item_vector_table(0x1000_0100)[1],
]);

const OLED_WIDTH: usize = 128;
const OLED_PAGES: usize = 8;
const OLED_BUFFER_LEN: usize = OLED_WIDTH * OLED_PAGES;

#[derive(Clone, Copy, Default)]
struct SensorSnapshot {
    front_distance_cm: u16,
    radar_distance_cm: u16,
    battery_mv: u16,
}

struct GpioOut(Output<'static>);

impl DigitalOutput for GpioOut {
    fn set_high(&mut self) {
        self.0.set_high();
    }

    fn set_low(&mut self) {
        self.0.set_low();
    }
}

struct MotorPwm(Pwm<'static>);

impl PwmOutput for MotorPwm {
    fn max_duty(&self) -> u16 {
        self.0.max_duty_cycle()
    }

    fn set_duty(&mut self, duty: u16) {
        let _ = self.0.set_duty_cycle(duty);
    }
}

bind_interrupts!(struct Irqs {
    I2C1_IRQ => i2c::InterruptHandler<I2C1>;
    USBCTRL_IRQ => embassy_rp::usb::InterruptHandler<USB>;
    PIO0_IRQ_0 => embassy_rp::pio::InterruptHandler<PIO0>;
});

#[embassy_executor::main]
async fn main(spawner: Spawner) {
    let p = embassy_rp::init(Default::default());
    info!("Unit A rover firmware boot");

    let rx_packet = RX_PACKET.init(Signal::new());
    let motors = MOTORS.init(Signal::new());
    let telemetry = TELEMETRY.init(Mutex::new(Cell::new(Telemetry::default())));
    let sensors = SENSORS.init(Mutex::new(Cell::new(SensorSnapshot::default())));

    let i2c = I2c::new_blocking(p.I2C1, p.PIN_3, p.PIN_2, Default::default());
    let servo_pwm = Pwm::new_output_a(p.PWM_SLICE4, p.PIN_8, pwm_50hz_config());

    let front_trig = Output::new(p.PIN_4, Level::Low);
    let front_echo = Input::new(p.PIN_5, Pull::Down);
    let radar_trig = Output::new(p.PIN_6, Level::Low);
    let radar_echo = Input::new(p.PIN_7, Pull::Down);
    let buzzer = Output::new(p.PIN_10, Level::Low);

    let stby = GpioOut(Output::new(p.PIN_11, Level::Low));
    let driver1_a = Tb6612Motor::new_inverted(
        GpioOut(Output::new(p.PIN_12, Level::Low)),
        GpioOut(Output::new(p.PIN_13, Level::Low)),
        MotorPwm(Pwm::new_output_a(
            p.PWM_SLICE7,
            p.PIN_14,
            pwm_motor_config(),
        )),
    );
    let driver1_b = Tb6612Motor::new_inverted(
        GpioOut(Output::new(p.PIN_15, Level::Low)),
        GpioOut(Output::new(p.PIN_16, Level::Low)),
        MotorPwm(Pwm::new_output_b(
            p.PWM_SLICE0,
            p.PIN_17,
            pwm_motor_config(),
        )),
    );
    let driver2_a = Tb6612Motor::new(
        GpioOut(Output::new(p.PIN_18, Level::Low)),
        GpioOut(Output::new(p.PIN_19, Level::Low)),
        MotorPwm(Pwm::new_output_a(
            p.PWM_SLICE2,
            p.PIN_20,
            pwm_motor_config(),
        )),
    );
    let driver2_b = Tb6612Motor::new(
        GpioOut(Output::new(p.PIN_21, Level::Low)),
        GpioOut(Output::new(p.PIN_22, Level::Low)),
        MotorPwm(Pwm::new_output_a(
            p.PWM_SLICE6,
            p.PIN_28,
            pwm_motor_config(),
        )),
    );
    let mut drive = RoverDrive::new(stby, driver1_a, driver2_a, driver1_b, driver2_b);
    drive.disable();

    spawner
        .spawn(rover_control_task(rx_packet, telemetry, sensors, motors).unwrap());
    spawner.spawn(sensor_task(front_trig, front_echo, radar_trig, radar_echo, sensors).unwrap());
    spawner.spawn(oled_task(i2c, telemetry).unwrap());
    spawner.spawn(alert_task(buzzer, telemetry).unwrap());
    spawner.spawn(servo_task(servo_pwm, telemetry).unwrap());
    spawner.spawn(rover_link_task(rx_packet, telemetry).unwrap());

    loop {
        let output = motors.wait().await;
        if output == MotorOutput::STOP {
            drive.stop();
        } else {
            drive.apply(output);
        }
    }
}

#[embassy_executor::task]
async fn rover_control_task(
    rx_packet: &'static PacketSignal,
    telemetry_state: &'static SharedTelemetry,
    sensor_state: &'static SharedSensors,
    motor_signal: &'static MotorSignal,
) {
    let mut app = RoverFirmware::new();
    let mut ticker = Ticker::every(Duration::from_millis(50));

    loop {
        if let Some(packet) = rx_packet.try_take() {
            app.receive_command_bytes(&packet, now_ms());
        }

        let sensors = sensor_state.lock(|snapshot| snapshot.get());
        if sensors.front_distance_cm != 0 {
            app.update_front_ultrasonic(sensors.front_distance_cm);
        }
        if sensors.radar_distance_cm != 0 {
            app.update_radar_ultrasonic(sensors.radar_distance_cm);
        }
        if sensors.battery_mv != 0 {
            app.update_battery(sensors.battery_mv);
        }

        let motors = app.tick(now_ms());
        let telemetry = app.telemetry();
        telemetry_state.lock(|shared| shared.set(telemetry));
        motor_signal.signal(motors);
        ticker.next().await;
    }
}

#[embassy_executor::task]
async fn sensor_task(
    mut front_trig: Output<'static>,
    front_echo: Input<'static>,
    mut radar_trig: Output<'static>,
    radar_echo: Input<'static>,
    sensor_state: &'static SharedSensors,
) {
    let mut ticker = Ticker::every(Duration::from_millis(80));
    let mut sensors = SensorSnapshot::default();

    loop {
        if let Some(front_cm) = sample_hcsr04_cm(&mut front_trig, &front_echo).await {
            sensors.front_distance_cm = front_cm;
        }
        if let Some(radar_cm) = sample_hcsr04_cm(&mut radar_trig, &radar_echo).await {
            sensors.radar_distance_cm = radar_cm;
        }

        sensor_state.lock(|shared| shared.set(sensors));
        ticker.next().await;
    }
}

#[embassy_executor::task]
async fn oled_task(
    mut i2c: I2c<'static, I2C1, i2c::Blocking>,
    telemetry_state: &'static SharedTelemetry,
) {
    let mut frame = [0u8; OLED_BUFFER_LEN];
    init_ssd1306(&mut i2c, 0x3c);
    init_ssd1306(&mut i2c, 0x3d);

    loop {
        let telemetry = telemetry_state.lock(|shared| shared.get());
        render_oled_status(&mut frame, telemetry);
        flush_oled_frame(&mut i2c, 0x3c, &frame);
        flush_oled_frame(&mut i2c, 0x3d, &frame);
        Timer::after_millis(250).await;
    }
}

#[embassy_executor::task]
async fn alert_task(mut buzzer: Output<'static>, telemetry_state: &'static SharedTelemetry) {
    loop {
        let telemetry = telemetry_state.lock(|shared| shared.get());
        match telemetry.state {
            rover_core::RoverState::SafeMode => buzzer.set_high(),
            _ => buzzer.set_low(),
        }
        Timer::after_millis(100).await;
    }
}

#[embassy_executor::task]
async fn servo_task(mut servo: Pwm<'static>, telemetry_state: &'static SharedTelemetry) {
    loop {
        let telemetry = telemetry_state.lock(|shared| shared.get());
        set_servo_angle(&mut servo, telemetry.radar_angle_deg);
        Timer::after_millis(60).await;
    }
}

#[embassy_executor::task]
async fn rover_link_task(
    _rx_packet: &'static PacketSignal,
    telemetry_state: &'static SharedTelemetry,
) {
    loop {
        let telemetry = telemetry_state.lock(|shared| shared.get());
        let _ = postcard::to_vec_cobs::<_, 64>(&telemetry);
        // Hardware transport is left open until CYW43 or UART wiring is finalized.
        Timer::after_millis(20).await;
    }
}

async fn sample_hcsr04_cm(trig: &mut Output<'static>, echo: &Input<'static>) -> Option<u16> {
    trig.set_low();
    Timer::after_micros(2).await;
    trig.set_high();
    Timer::after_micros(10).await;
    trig.set_low();

    let start_wait = Instant::now();
    while echo.is_low() {
        if start_wait.elapsed() > Duration::from_millis(20) {
            return None;
        }
    }

    let pulse_start = Instant::now();
    while echo.is_high() {
        if pulse_start.elapsed() > Duration::from_millis(30) {
            return None;
        }
    }

    let echo_us = pulse_start.elapsed().as_micros();
    Some((echo_us / 58).min(u64::from(u16::MAX)) as u16)
}

fn render_oled_status(frame: &mut [u8; OLED_BUFFER_LEN], telemetry: Telemetry) {
    frame.fill(0);
    draw_text(frame, 0, 0, "SECURE ROVER");
    draw_text(frame, 0, 10, "STATE:");
    draw_text(frame, 42, 10, state_label(telemetry.state));
    draw_text(frame, 0, 20, "MODE :");
    draw_text(frame, 42, 20, mode_label(telemetry.mode));
    draw_text(frame, 0, 30, "LINK :");
    draw_text(frame, 42, 30, link_label(telemetry.state));
    draw_text(frame, 0, 40, "EW   :");
    draw_u8(frame, 42, 40, telemetry.threat_score);
    draw_text(frame, 0, 54, "F");
    draw_u16(frame, 12, 54, telemetry.front_distance_cm);
    draw_text(frame, 42, 54, "R");
    draw_u16(frame, 54, 54, telemetry.radar_distance_cm);
    draw_text(frame, 84, 54, "B");
    draw_battery(frame, 96, 54, telemetry.battery_mv);
}

fn init_ssd1306(i2c: &mut I2c<'static, I2C1, i2c::Blocking>, address: u8) {
    let cmds = [
        0xAE, 0xD5, 0x80, 0xA8, 0x3F, 0xD3, 0x00, 0x40, 0x8D, 0x14, 0x20, 0x00, 0xA1, 0xC8,
        0xDA, 0x12, 0x81, 0xCF, 0xD9, 0xF1, 0xDB, 0x40, 0xA4, 0xA6, 0xAF,
    ];

    for cmd in cmds {
        oled_command(i2c, address, cmd);
    }
}

fn flush_oled_frame(
    i2c: &mut I2c<'static, I2C1, i2c::Blocking>,
    address: u8,
    frame: &[u8; OLED_BUFFER_LEN],
) {
    for page in 0..OLED_PAGES {
        oled_command(i2c, address, 0xB0 + page as u8);
        oled_command(i2c, address, 0x00);
        oled_command(i2c, address, 0x10);

        let row = &frame[(page * OLED_WIDTH)..((page + 1) * OLED_WIDTH)];
        for chunk in row.chunks(16) {
            let mut bytes = [0u8; 17];
            bytes[0] = 0x40;
            let mut i = 0;
            while i < chunk.len() {
                bytes[i + 1] = chunk[i];
                i += 1;
            }
            let _ = i2c.blocking_write(address, &bytes[..chunk.len() + 1]);
        }
    }
}

fn oled_command(i2c: &mut I2c<'static, I2C1, i2c::Blocking>, address: u8, cmd: u8) {
    let _ = i2c.blocking_write(address, &[0x00, cmd]);
}

fn state_label(state: rover_core::RoverState) -> &'static str {
    match state {
        rover_core::RoverState::Boot => "BOOT",
        rover_core::RoverState::Ready => "READY",
        rover_core::RoverState::Manual => "MANUAL",
        rover_core::RoverState::Patrol => "PATROL",
        rover_core::RoverState::UnderAttack => "ATTACK",
        rover_core::RoverState::SafeMode => "SAFE",
        rover_core::RoverState::Recovery => "RECOV",
    }
}

fn mode_label(mode: rover_core::Mode) -> &'static str {
    match mode {
        rover_core::Mode::Manual => "MANUAL",
        rover_core::Mode::Patrol => "PATROL",
        rover_core::Mode::Hold => "HOLD",
    }
}

fn link_label(state: rover_core::RoverState) -> &'static str {
    match state {
        rover_core::RoverState::UnderAttack => "EW WARN",
        rover_core::RoverState::SafeMode => "SAFE",
        _ => "OK",
    }
}

fn draw_battery(frame: &mut [u8; OLED_BUFFER_LEN], x: usize, y: usize, battery_mv: u16) {
    if battery_mv == 0 {
        draw_text(frame, x, y, "---");
    } else {
        draw_u16(frame, x, y, battery_mv / 100);
    }
}

fn draw_u8(frame: &mut [u8; OLED_BUFFER_LEN], x: usize, y: usize, value: u8) {
    draw_digit(frame, x, y, value / 100);
    draw_digit(frame, x + 6, y, (value / 10) % 10);
    draw_digit(frame, x + 12, y, value % 10);
}

fn draw_u16(frame: &mut [u8; OLED_BUFFER_LEN], x: usize, y: usize, value: u16) {
    let value = value.min(999);
    draw_digit(frame, x, y, (value / 100) as u8);
    draw_digit(frame, x + 6, y, ((value / 10) % 10) as u8);
    draw_digit(frame, x + 12, y, (value % 10) as u8);
}

fn draw_digit(frame: &mut [u8; OLED_BUFFER_LEN], x: usize, y: usize, digit: u8) {
    draw_char(frame, x, y, b'0' + digit.min(9));
}

fn draw_text(frame: &mut [u8; OLED_BUFFER_LEN], mut x: usize, y: usize, text: &str) {
    for byte in text.bytes() {
        draw_char(frame, x, y, byte);
        x += 6;
    }
}

fn draw_char(frame: &mut [u8; OLED_BUFFER_LEN], x: usize, y: usize, ch: u8) {
    let glyph = glyph(ch);
    let mut col = 0;
    while col < 5 {
        let bits = glyph[col];
        let mut row = 0;
        while row < 7 {
            if ((bits >> row) & 1) != 0 {
                set_pixel(frame, x + col, y + row);
            }
            row += 1;
        }
        col += 1;
    }
}

fn set_pixel(frame: &mut [u8; OLED_BUFFER_LEN], x: usize, y: usize) {
    if x >= OLED_WIDTH || y >= 64 {
        return;
    }
    let page = y / 8;
    let bit = y % 8;
    frame[page * OLED_WIDTH + x] |= 1 << bit;
}

fn glyph(ch: u8) -> [u8; 5] {
    match ch {
        b' ' => [0x00, 0x00, 0x00, 0x00, 0x00],
        b'-' => [0x08, 0x08, 0x08, 0x08, 0x08],
        b':' => [0x00, 0x36, 0x36, 0x00, 0x00],
        b'0' => [0x3E, 0x51, 0x49, 0x45, 0x3E],
        b'1' => [0x00, 0x42, 0x7F, 0x40, 0x00],
        b'2' => [0x42, 0x61, 0x51, 0x49, 0x46],
        b'3' => [0x21, 0x41, 0x45, 0x4B, 0x31],
        b'4' => [0x18, 0x14, 0x12, 0x7F, 0x10],
        b'5' => [0x27, 0x45, 0x45, 0x45, 0x39],
        b'6' => [0x3C, 0x4A, 0x49, 0x49, 0x30],
        b'7' => [0x01, 0x71, 0x09, 0x05, 0x03],
        b'8' => [0x36, 0x49, 0x49, 0x49, 0x36],
        b'9' => [0x06, 0x49, 0x49, 0x29, 0x1E],
        b'A' => [0x7E, 0x11, 0x11, 0x11, 0x7E],
        b'B' => [0x7F, 0x49, 0x49, 0x49, 0x36],
        b'C' => [0x3E, 0x41, 0x41, 0x41, 0x22],
        b'D' => [0x7F, 0x41, 0x41, 0x22, 0x1C],
        b'E' => [0x7F, 0x49, 0x49, 0x49, 0x41],
        b'F' => [0x7F, 0x09, 0x09, 0x09, 0x01],
        b'H' => [0x7F, 0x08, 0x08, 0x08, 0x7F],
        b'I' => [0x00, 0x41, 0x7F, 0x41, 0x00],
        b'K' => [0x7F, 0x08, 0x14, 0x22, 0x41],
        b'L' => [0x7F, 0x40, 0x40, 0x40, 0x40],
        b'M' => [0x7F, 0x02, 0x0C, 0x02, 0x7F],
        b'N' => [0x7F, 0x04, 0x08, 0x10, 0x7F],
        b'O' => [0x3E, 0x41, 0x41, 0x41, 0x3E],
        b'P' => [0x7F, 0x09, 0x09, 0x09, 0x06],
        b'R' => [0x7F, 0x09, 0x19, 0x29, 0x46],
        b'S' => [0x46, 0x49, 0x49, 0x49, 0x31],
        b'T' => [0x01, 0x01, 0x7F, 0x01, 0x01],
        b'U' => [0x3F, 0x40, 0x40, 0x40, 0x3F],
        b'V' => [0x1F, 0x20, 0x40, 0x20, 0x1F],
        b'W' => [0x7F, 0x20, 0x18, 0x20, 0x7F],
        b'Y' => [0x07, 0x08, 0x70, 0x08, 0x07],
        _ => [0x7F, 0x41, 0x5D, 0x41, 0x7F],
    }
}

fn set_servo_angle(servo: &mut Pwm<'static>, angle: i16) {
    let angle = angle.clamp(-90, 90) + 90;
    let pulse_us = 500u32 + (2000u32 * angle as u32 / 180);
    let duty = pulse_us * u32::from(servo.max_duty_cycle()) / 20_000;
    let _ = servo.set_duty_cycle(duty as u16);
}

fn pwm_50hz_config() -> PwmConfig {
    let mut config = PwmConfig::default();
    config.top = 20_000;
    config.divider = 125u8.into();
    config
}

fn pwm_motor_config() -> PwmConfig {
    let mut config = PwmConfig::default();
    config.top = 1000;
    config.divider = 125u8.into();
    config
}

fn now_ms() -> u32 {
    Instant::now().as_millis().min(u64::from(u32::MAX)) as u32
}
