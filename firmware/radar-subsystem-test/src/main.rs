#![no_std]
#![no_main]

mod rp2350_boot;

use core::fmt::Write;
use defmt::{info, warn};
use display_interface_i2c::I2CInterface;
use embassy_executor::Spawner;
use embassy_rp::{
    bind_interrupts,
    clocks::clk_sys_freq,
    gpio::{Input, Level, Output, Pull},
    i2c::{self, I2c},
    peripherals::I2C1,
    pwm::{Config as PwmConfig, Pwm, SetDutyCycle},
};
use embassy_time::{Duration, Instant, Timer};
use embedded_graphics::{
    mono_font::{ascii::FONT_5X8, MonoTextStyle, MonoTextStyleBuilder},
    pixelcolor::BinaryColor,
    prelude::*,
    text::{Baseline, Text},
};
use heapless::String;
use ssd1306::{mode, prelude::*, I2CDisplayInterface, Ssd1306Async};
use {defmt_rtt as _, panic_probe as _};

// Servo timing notes:
// - Standard hobby servos use about 50 Hz, which means a 20 ms period.
// - A pulse near 1.5 ms is the center position.
// - Shorter pulses move left, longer pulses move right.
//
// We intentionally stay away from hard extremes. These values are easy to tune
// later if your specific MG90S bracket needs a little more or less travel.
const SERVO_PERIOD_US: u16 = 20_000;
const SERVO_CENTER_US: u16 = 1_500;
const SERVO_LEFT_US: u16 = 1_180;
const SERVO_RIGHT_US: u16 = 1_820;
const SERVO_STEP_US: u16 = 20;
const SERVO_STEP_DELAY_MS: u64 = 18;
const SERVO_SETTLE_MS: u64 = 220;

const RADAR_CLEAR_THRESHOLD_CM: u16 = 25;
const OLED_DEFAULT_ADDR: u8 = 0x3C;

type OledI2c = I2c<'static, I2C1, i2c::Async>;
type OledInterface = I2CInterface<OledI2c>;
type OledDisplay =
    Ssd1306Async<OledInterface, DisplaySize128x64, mode::BufferedGraphicsModeAsync<DisplaySize128x64>>;

bind_interrupts!(struct Irqs {
    I2C1_IRQ => i2c::InterruptHandler<I2C1>;
});

#[derive(Clone, Copy)]
enum SweepPosition {
    Left,
    Center,
    Right,
}

impl SweepPosition {
    fn label(self) -> &'static str {
        match self {
            Self::Left => "LEFT",
            Self::Center => "CENTER",
            Self::Right => "RIGHT",
        }
    }

    fn pulse_us(self) -> u16 {
        match self {
            Self::Left => SERVO_LEFT_US,
            Self::Center => SERVO_CENTER_US,
            Self::Right => SERVO_RIGHT_US,
        }
    }
}

#[derive(Clone, Copy)]
enum RangeLabel {
    Clear,
    Close,
    NoEcho,
}

impl RangeLabel {
    fn label(self) -> &'static str {
        match self {
            Self::Clear => "CLEAR",
            Self::Close => "CLOSE",
            Self::NoEcho => "NO ECHO",
        }
    }
}

#[embassy_executor::main]
async fn main(_spawner: Spawner) {
    let p = embassy_rp::init(Default::default());
    info!("radar_subsystem_test boot");

    let i2c = I2c::new_async(p.I2C1, p.PIN_3, p.PIN_2, Irqs, Default::default());
    let mut display = display::init(i2c).await;
    let _ = display::render_boot(&mut display, "READY", "INIT", "INIT").await;

    let mut servo = servo::RadarServo::new(Pwm::new_output_a(
        p.PWM_SLICE4,
        p.PIN_8,
        servo::servo_pwm_config(),
    ));

    let mut radar = ultrasonic::RadarSensor::new(
        Output::new(p.PIN_6, Level::Low),
        Input::new(p.PIN_7, Pull::Down),
    );

    servo.center();
    let _ = display::render_boot(&mut display, "READY", "CENTER", "INIT").await;
    Timer::after(Duration::from_millis(600)).await;

    // Initial demo sweep so mounting and orientation are easy to verify.
    for pos in [
        SweepPosition::Center,
        SweepPosition::Left,
        SweepPosition::Center,
        SweepPosition::Right,
        SweepPosition::Center,
    ] {
        let _ = display::render_position(&mut display, pos, None, RangeLabel::NoEcho).await;
        servo.move_smooth_to(pos.pulse_us()).await;
        Timer::after(Duration::from_millis(SERVO_SETTLE_MS)).await;
    }

    loop {
        for pos in [
            SweepPosition::Center,
            SweepPosition::Left,
            SweepPosition::Center,
            SweepPosition::Right,
            SweepPosition::Center,
        ] {
            let _ = display::render_position(&mut display, pos, None, RangeLabel::NoEcho).await;
            servo.move_smooth_to(pos.pulse_us()).await;
            Timer::after(Duration::from_millis(SERVO_SETTLE_MS)).await;

            let distance = radar.measure_cm().await;
            let label = classify_distance(distance);
            let _ = display::render_position(&mut display, pos, distance, label).await;
            Timer::after(Duration::from_millis(380)).await;
        }
    }
}

fn classify_distance(distance_cm: Option<u16>) -> RangeLabel {
    match distance_cm {
        Some(cm) if cm > RADAR_CLEAR_THRESHOLD_CM => RangeLabel::Clear,
        Some(_) => RangeLabel::Close,
        None => RangeLabel::NoEcho,
    }
}

mod display {
    use super::*;

    pub async fn init(mut i2c: OledI2c) -> OledDisplay {
        let addr = probe_address(&mut i2c).await.unwrap_or(OLED_DEFAULT_ADDR);
        info!("oled addr={=u8:x}", addr);

        let interface = I2CDisplayInterface::new_custom_address(i2c, addr);
        let mut display = Ssd1306Async::new(interface, DisplaySize128x64, DisplayRotation::Rotate0)
            .into_buffered_graphics_mode();
        let _ = display.init().await;
        display
    }

    async fn probe_address(i2c: &mut OledI2c) -> Option<u8> {
        for addr in [0x3C_u8, 0x3D_u8] {
            if i2c.write_async(addr, [0x00, 0xAE]).await.is_ok() {
                return Some(addr);
            }
        }
        None
    }

    pub async fn render_boot(
        display: &mut OledDisplay,
        state: &str,
        servo_status: &str,
        radar_status: &str,
    ) -> Result<(), ()> {
        let style = text_style();
        let mut line: String<32> = String::new();

        display.clear_buffer();
        draw_line(display, style, 0, "SECURE ROVER")?;
        draw_line(display, style, 9, "RADAR TEST")?;

        let _ = write!(line, "STATE  {state}");
        draw_line(display, style, 18, &line)?;

        line.clear();
        let _ = write!(line, "SERVO  {servo_status}");
        draw_line(display, style, 27, &line)?;

        line.clear();
        let _ = write!(line, "RADAR  {radar_status}");
        draw_line(display, style, 36, &line)?;

        draw_line(display, style, 50, "GP6 GP7 GP8")?;

        display.flush().await.map_err(|_| ())
    }

    pub async fn render_position(
        display: &mut OledDisplay,
        pos: SweepPosition,
        distance_cm: Option<u16>,
        label: RangeLabel,
    ) -> Result<(), ()> {
        let style = text_style();
        let mut line: String<32> = String::new();

        display.clear_buffer();
        draw_line(display, style, 0, "SECURE ROVER")?;
        draw_line(display, style, 9, "RADAR TEST")?;

        let _ = write!(line, "RADAR  {}", pos.label());
        draw_line(display, style, 18, &line)?;

        line.clear();
        match distance_cm {
            Some(cm) => {
                let _ = write!(line, "DIST   {:03} cm", cm);
            }
            None => {
                let _ = write!(line, "DIST   --- cm");
            }
        }
        draw_line(display, style, 27, &line)?;

        line.clear();
        let _ = write!(line, "STATE  {}", label.label());
        draw_line(display, style, 36, &line)?;

        line.clear();
        let _ = write!(line, "PULSE  {:04} us", pos.pulse_us());
        draw_line(display, style, 45, &line)?;

        line.clear();
        let _ = write!(line, "THR    {:02} cm", RADAR_CLEAR_THRESHOLD_CM);
        draw_line(display, style, 54, &line)?;

        display.flush().await.map_err(|_| ())
    }

    fn text_style() -> MonoTextStyle<'static, BinaryColor> {
        MonoTextStyleBuilder::new()
            .font(&FONT_5X8)
            .text_color(BinaryColor::On)
            .build()
    }

    fn draw_line(
        display: &mut OledDisplay,
        style: MonoTextStyle<'static, BinaryColor>,
        y: i32,
        text: &str,
    ) -> Result<(), ()> {
        Text::with_baseline(text, Point::new(0, y), style, Baseline::Top)
            .draw(display)
            .map(|_| ())
            .map_err(|_| ())
    }
}

mod servo {
    use super::*;

    pub struct RadarServo {
        pwm: Pwm<'static>,
        pulse_us: u16,
    }

    impl RadarServo {
        pub fn new(mut pwm: Pwm<'static>) -> Self {
            let _ = pwm.set_duty_cycle(SERVO_CENTER_US);
            Self {
                pwm,
                pulse_us: SERVO_CENTER_US,
            }
        }

        pub fn center(&mut self) {
            self.set_pulse_us(SERVO_CENTER_US);
        }

        pub fn set_pulse_us(&mut self, pulse_us: u16) {
            let _ = self.pwm.set_duty_cycle(pulse_us);
            self.pulse_us = pulse_us;
        }

        pub async fn move_smooth_to(&mut self, target_pulse_us: u16) {
            if self.pulse_us == target_pulse_us {
                self.set_pulse_us(target_pulse_us);
                return;
            }

            let step = if target_pulse_us > self.pulse_us {
                SERVO_STEP_US as i32
            } else {
                -(SERVO_STEP_US as i32)
            };

            let mut current = self.pulse_us as i32;
            let target = target_pulse_us as i32;

            while current != target {
                let next = if step > 0 {
                    (current + step).min(target)
                } else {
                    (current + step).max(target)
                };

                self.set_pulse_us(next as u16);
                current = next;
                Timer::after(Duration::from_millis(SERVO_STEP_DELAY_MS)).await;
            }
        }
    }

    pub fn servo_pwm_config() -> PwmConfig {
        let mut config = PwmConfig::default();

        // Embassy's default RP235x clock config runs the system clock at 150 MHz.
        // We divide it down to 1 MHz so:
        // - 1 PWM tick = 1 microsecond
        // - servo pulse widths can be expressed directly in microseconds
        let divider = (clk_sys_freq() / 1_000_000) as u8;
        config.divider = divider.into();

        // Period is top + 1 ticks. With 1 us ticks, 20,000 ticks = 20 ms = 50 Hz.
        config.top = SERVO_PERIOD_US - 1;
        config
    }
}

mod ultrasonic {
    use super::*;

    pub struct RadarSensor {
        trig: Output<'static>,
        echo: Input<'static>,
    }

    impl RadarSensor {
        pub fn new(trig: Output<'static>, echo: Input<'static>) -> Self {
            Self { trig, echo }
        }

        pub async fn measure_cm(&mut self) -> Option<u16> {
            self.trig.set_low();
            Timer::after_micros(2).await;
            self.trig.set_high();
            Timer::after_micros(10).await;
            self.trig.set_low();

            let wait_start = Instant::now();
            while self.echo.is_low() {
                if wait_start.elapsed() > Duration::from_millis(20) {
                    warn!("radar echo start timeout");
                    return None;
                }
            }

            let pulse_start = Instant::now();
            while self.echo.is_high() {
                if pulse_start.elapsed() > Duration::from_millis(30) {
                    warn!("radar echo pulse timeout");
                    return None;
                }
            }

            Some(distance_cm_from_echo_us(pulse_start.elapsed().as_micros()))
        }
    }

    pub fn distance_cm_from_echo_us(echo_us: u64) -> u16 {
        (echo_us / 58).min(u64::from(u16::MAX)) as u16
    }
}
