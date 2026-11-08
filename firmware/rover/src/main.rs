#![no_std]
#![no_main]
#![allow(dead_code)]

mod app;
mod drivers;
mod rp2350_boot;

use app::RoverFirmware;
use core::{cell::Cell, fmt::Write};
use defmt::info;
use drivers::{DigitalOutput, PwmOutput, RoverDrive, Tb6612Motor};
use embassy_executor::Spawner;
use embassy_rp::{
    bind_interrupts,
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
use embedded_graphics::{
    mono_font::{ascii::FONT_5X8, MonoTextStyleBuilder},
    pixelcolor::BinaryColor,
    prelude::*,
    text::{Baseline, Text},
};
use heapless::String;
use rover_core::{MotorOutput, Telemetry, PACKET_LEN};
use ssd1306::{mode, prelude::*, I2CDisplayInterface, Ssd1306Async};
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

    let i2c = I2c::new_async(p.I2C1, p.PIN_3, p.PIN_2, Irqs, Default::default());
    let servo_pwm = Pwm::new_output_a(p.PWM_SLICE4, p.PIN_8, pwm_50hz_config());

    let front_trig = Output::new(p.PIN_4, Level::Low);
    let front_echo = Input::new(p.PIN_5, Pull::Down);
    let radar_trig = Output::new(p.PIN_6, Level::Low);
    let radar_echo = Input::new(p.PIN_7, Pull::Down);
    let buzzer = Output::new(p.PIN_10, Level::Low);

    let stby = GpioOut(Output::new(p.PIN_11, Level::Low));
    let left_front = Tb6612Motor::new_inverted(
        GpioOut(Output::new(p.PIN_12, Level::Low)),
        GpioOut(Output::new(p.PIN_13, Level::Low)),
        MotorPwm(Pwm::new_output_a(
            p.PWM_SLICE7,
            p.PIN_14,
            pwm_motor_config(),
        )),
    );
    let left_rear = Tb6612Motor::new_inverted(
        GpioOut(Output::new(p.PIN_15, Level::Low)),
        GpioOut(Output::new(p.PIN_16, Level::Low)),
        MotorPwm(Pwm::new_output_b(
            p.PWM_SLICE0,
            p.PIN_17,
            pwm_motor_config(),
        )),
    );
    let right_front = Tb6612Motor::new(
        GpioOut(Output::new(p.PIN_18, Level::Low)),
        GpioOut(Output::new(p.PIN_19, Level::Low)),
        MotorPwm(Pwm::new_output_a(
            p.PWM_SLICE2,
            p.PIN_20,
            pwm_motor_config(),
        )),
    );
    let right_rear = Tb6612Motor::new(
        GpioOut(Output::new(p.PIN_21, Level::Low)),
        GpioOut(Output::new(p.PIN_22, Level::Low)),
        MotorPwm(Pwm::new_output_a(
            p.PWM_SLICE6,
            p.PIN_28,
            pwm_motor_config(),
        )),
    );
    let mut drive = RoverDrive::new(stby, left_front, right_front, left_rear, right_rear);
    drive.disable();

    spawner.spawn(rover_control_task(rx_packet, telemetry, sensors, motors).unwrap());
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
    let mut front_invalid_count = 0u8;

    loop {
        if let Some(front_cm) = sample_hcsr04_min_cm(&mut front_trig, &front_echo, 2).await {
            sensors.front_distance_cm = front_cm;
            front_invalid_count = 0;
        } else {
            front_invalid_count = front_invalid_count.saturating_add(1);
            if front_invalid_count >= 3 {
                sensors.front_distance_cm = 1;
            }
        }

        if let Some(radar_cm) = sample_hcsr04_min_cm(&mut radar_trig, &radar_echo, 1).await {
            sensors.radar_distance_cm = radar_cm;
        }

        sensor_state.lock(|shared| shared.set(sensors));
        ticker.next().await;
    }
}

#[embassy_executor::task]
async fn oled_task(i2c: I2c<'static, I2C1, i2c::Async>, telemetry_state: &'static SharedTelemetry) {
    let interface = I2CDisplayInterface::new(i2c);
    let mut display = Ssd1306Async::new(interface, DisplaySize128x64, DisplayRotation::Rotate0)
        .into_buffered_graphics_mode();
    let _ = display.init().await;

    loop {
        let telemetry = telemetry_state.lock(|shared| shared.get());
        let _ = render_oled_status(&mut display, telemetry).await;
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
        // TODO: replace this stub with CYW43/embassy-net or UART transport on hardware bring-up.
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
        if start_wait.elapsed() > Duration::from_millis(12) {
            return None;
        }
    }

    let pulse_start = Instant::now();
    while echo.is_high() {
        if pulse_start.elapsed() > Duration::from_millis(24) {
            return None;
        }
    }

    let echo_us = pulse_start.elapsed().as_micros();
    Some((echo_us / 58).min(u64::from(u16::MAX)) as u16)
}

async fn sample_hcsr04_min_cm(
    trig: &mut Output<'static>,
    echo: &Input<'static>,
    attempts: u8,
) -> Option<u16> {
    let mut best: Option<u16> = None;

    for _ in 0..attempts {
        if let Some(cm) = sample_hcsr04_cm(trig, echo).await {
            best = Some(best.map_or(cm, |current| current.min(cm)));
        }
        Timer::after_millis(25).await;
    }

    best
}

async fn render_oled_status<DI>(
    display: &mut Ssd1306Async<
        DI,
        DisplaySize128x64,
        mode::BufferedGraphicsModeAsync<DisplaySize128x64>,
    >,
    telemetry: Telemetry,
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

    let _ = write!(line, "SECURE ROVER");
    Text::with_baseline(&line, Point::new(0, 0), style, Baseline::Top)
        .draw(display)
        .map_err(|_| ())?;

    line.clear();
    let _ = write!(line, "STATE {:?}", telemetry.state);
    Text::with_baseline(&line, Point::new(0, 11), style, Baseline::Top)
        .draw(display)
        .map_err(|_| ())?;

    line.clear();
    let _ = write!(line, "THREAT {:03}", telemetry.threat_score);
    Text::with_baseline(&line, Point::new(0, 22), style, Baseline::Top)
        .draw(display)
        .map_err(|_| ())?;

    line.clear();
    let _ = write!(line, "FRONT {:03} cm", telemetry.front_distance_cm);
    Text::with_baseline(&line, Point::new(0, 33), style, Baseline::Top)
        .draw(display)
        .map_err(|_| ())?;

    line.clear();
    let _ = write!(
        line,
        "RADAR {:+03} {:03}cm",
        telemetry.radar_angle_deg, telemetry.radar_distance_cm
    );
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

fn set_servo_angle(servo: &mut Pwm<'static>, angle: i16) {
    let angle = angle.clamp(-85, 85) + 85;
    let pulse_us = 1050u32 + (900u32 * angle as u32 / 170);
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
