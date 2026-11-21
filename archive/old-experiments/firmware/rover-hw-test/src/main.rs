#![no_std]
#![no_main]

mod rp2350_boot;

use core::fmt::Write;
use defmt::{info, warn};
use display_interface_i2c::I2CInterface;
use embassy_executor::Spawner;
use embassy_rp::{
    bind_interrupts,
    gpio::{Input, Level, Output, Pull},
    i2c::{self, I2c},
    peripherals::I2C1,
    pwm::{Config as PwmConfig, Pwm, SetDutyCycle},
};
use embassy_time::{Duration, Instant, Timer};
use embedded_graphics::{
    mono_font::{ascii::FONT_5X8, MonoTextStyleBuilder},
    pixelcolor::BinaryColor,
    prelude::*,
    text::{Baseline, Text},
};
use heapless::String;
use ssd1306::{mode, prelude::*, I2CDisplayInterface, Ssd1306Async};
use {defmt_rtt as _, panic_probe as _};

const CLEAR_THRESHOLD_CM: u16 = 20;
const SINGLE_MOTOR_DUTY: u16 = 780;
const DRIVE_DUTY: u16 = 700;
const CRUISE_DUTY: u16 = 560;

// These were calibrated during earlier bring-up. Flip any of them if a wheel
// spins opposite to the intended direction on your physical rover.
const MD1_A_INVERTED: bool = true;
const MD1_B_INVERTED: bool = true;
const MD2_A_INVERTED: bool = false;
const MD2_B_INVERTED: bool = false;

type OledI2c = I2c<'static, I2C1, i2c::Async>;
type OledInterface = I2CInterface<OledI2c>;
type OledDisplay =
    Ssd1306Async<OledInterface, DisplaySize128x64, mode::BufferedGraphicsModeAsync<DisplaySize128x64>>;

bind_interrupts!(struct Irqs {
    I2C1_IRQ => i2c::InterruptHandler<I2C1>;
});

#[derive(Clone, Copy)]
enum Proximity {
    Clear,
    Obstacle,
    NoEcho,
}

impl Proximity {
    fn label(self) -> &'static str {
        match self {
            Self::Clear => "CLEAR",
            Self::Obstacle => "OBSTACLE",
            Self::NoEcho => "NO ECHO",
        }
    }
}

#[embassy_executor::main]
async fn main(_spawner: Spawner) {
    let p = embassy_rp::init(Default::default());
    info!("rover_hw_test boot");

    let i2c = I2c::new_async(p.I2C1, p.PIN_3, p.PIN_2, Irqs, Default::default());
    let mut display = display::init(i2c).await;
    let _ = display::render_boot(
        &mut display,
        "READY",
        "OK",
        "INIT",
        "INIT",
        "MOTOR+OLED+SONAR",
    )
    .await;

    let mut motors = motors::MotorBank::new(
        Output::new(p.PIN_11, Level::Low),
        motors::MotorChannel::new(
            Output::new(p.PIN_12, Level::Low),
            Output::new(p.PIN_13, Level::Low),
            motors::MotorPwm(Pwm::new_output_a(
                p.PWM_SLICE7,
                p.PIN_14,
                motors::pwm_motor_config(),
            )),
            MD1_A_INVERTED,
        ),
        motors::MotorChannel::new(
            Output::new(p.PIN_15, Level::Low),
            Output::new(p.PIN_16, Level::Low),
            motors::MotorPwm(Pwm::new_output_b(
                p.PWM_SLICE0,
                p.PIN_17,
                motors::pwm_motor_config(),
            )),
            MD1_B_INVERTED,
        ),
        motors::MotorChannel::new(
            Output::new(p.PIN_18, Level::Low),
            Output::new(p.PIN_19, Level::Low),
            motors::MotorPwm(Pwm::new_output_a(
                p.PWM_SLICE2,
                p.PIN_20,
                motors::pwm_motor_config(),
            )),
            MD2_A_INVERTED,
        ),
        motors::MotorChannel::new(
            Output::new(p.PIN_21, Level::Low),
            Output::new(p.PIN_22, Level::Low),
            motors::MotorPwm(Pwm::new_output_a(
                p.PWM_SLICE6,
                p.PIN_28,
                motors::pwm_motor_config(),
            )),
            MD2_B_INVERTED,
        ),
    );

    let mut front_sensor = ultrasonic::FrontUltrasonic::new(
        Output::new(p.PIN_4, Level::Low),
        Input::new(p.PIN_5, Pull::Down),
    );

    let _ = display::render_boot(
        &mut display,
        "READY",
        "OK",
        "READY",
        "READY",
        "STARTING MOTOR TEST",
    )
    .await;
    Timer::after(Duration::from_millis(800)).await;

    motor_test_sequence(&mut display, &mut motors).await;

    let _ = display::render_boot(
        &mut display,
        "MONITOR",
        "OK",
        "LIVE",
        "READY",
        "FRONT SAFETY LOOP",
    )
    .await;
    Timer::after(Duration::from_millis(700)).await;

    loop {
        let distance = front_sensor.read_distance_cm().await;
        let proximity = classify_distance(distance);

        match proximity {
            Proximity::Clear => {
                motors.forward_all(CRUISE_DUTY);
                let _ = display::render_runtime(&mut display, distance, proximity, true).await;
                Timer::after(Duration::from_millis(180)).await;
                motors.stop_all();
                Timer::after(Duration::from_millis(80)).await;
            }
            Proximity::Obstacle | Proximity::NoEcho => {
                motors.stop_all();
                let _ = display::render_runtime(&mut display, distance, proximity, false).await;
                Timer::after(Duration::from_millis(180)).await;
            }
        }
    }
}

async fn motor_test_sequence(display: &mut OledDisplay, motors: &mut motors::MotorBank) {
    let steps = [
        ("CH1 FWD", motors::MotorTarget::Channel1),
        ("CH2 FWD", motors::MotorTarget::Channel2),
        ("CH3 FWD", motors::MotorTarget::Channel3),
        ("CH4 FWD", motors::MotorTarget::Channel4),
    ];

    for (label, target) in steps {
        let _ = display::render_boot(
            display,
            "MOTOR TEST",
            "OK",
            "READY",
            label,
            "INDIVIDUAL CHANNEL",
        )
        .await;
        motors.run_single_forward(target, SINGLE_MOTOR_DUTY);
        Timer::after(Duration::from_millis(900)).await;
        motors.stop_all();
        Timer::after(Duration::from_millis(350)).await;
    }

    let _ = display::render_boot(
        display,
        "MOTOR TEST",
        "OK",
        "READY",
        "ALL STOP",
        "PAUSE",
    )
    .await;
    motors.stop_all();
    Timer::after(Duration::from_millis(500)).await;

    let _ = display::render_boot(
        display,
        "MOTOR TEST",
        "OK",
        "READY",
        "ROVER FWD",
        "ALL 4 CHANNELS",
    )
    .await;
    motors.forward_all(DRIVE_DUTY);
    Timer::after(Duration::from_millis(1200)).await;
    motors.stop_all();
    Timer::after(Duration::from_millis(500)).await;

    let _ = display::render_boot(
        display,
        "MOTOR TEST",
        "OK",
        "READY",
        "ROVER REV",
        "ALL 4 CHANNELS",
    )
    .await;
    motors.reverse_all(DRIVE_DUTY);
    Timer::after(Duration::from_millis(1200)).await;
    motors.stop_all();
    Timer::after(Duration::from_millis(700)).await;
}

fn classify_distance(distance: Option<u16>) -> Proximity {
    match distance {
        Some(cm) if cm > CLEAR_THRESHOLD_CM => Proximity::Clear,
        Some(_) => Proximity::Obstacle,
        None => Proximity::NoEcho,
    }
}

mod display {
    use super::*;
    use embedded_graphics::mono_font::MonoTextStyle;

    pub async fn init(mut i2c: OledI2c) -> OledDisplay {
        let addr = probe_address(&mut i2c).await.unwrap_or(0x3C);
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
        display_status: &str,
        sensor_status: &str,
        motor_status: &str,
        footer: &str,
    ) -> Result<(), ()> {
        let style = text_style();
        let mut line: String<32> = String::new();

        display.clear_buffer();
        draw_line(display, style, 0, "SECURE ROVER")?;
        draw_line(display, style, 9, "HW TEST")?;

        let _ = write!(line, "STATE   {state}");
        draw_line(display, style, 18, &line)?;

        line.clear();
        let _ = write!(line, "DISPLAY {display_status}");
        draw_line(display, style, 27, &line)?;

        line.clear();
        let _ = write!(line, "FRONT   {sensor_status}");
        draw_line(display, style, 36, &line)?;

        line.clear();
        let _ = write!(line, "MOTORS  {motor_status}");
        draw_line(display, style, 45, &line)?;

        if footer.len() <= 21 {
            draw_line(display, style, 54, footer)?;
        }

        display.flush().await.map_err(|_| ())
    }

    pub async fn render_runtime(
        display: &mut OledDisplay,
        distance_cm: Option<u16>,
        proximity: Proximity,
        moving: bool,
    ) -> Result<(), ()> {
        let style = text_style();
        let mut line: String<32> = String::new();

        display.clear_buffer();
        draw_line(display, style, 0, "SECURE ROVER")?;
        draw_line(display, style, 9, "STATE   MONITOR")?;

        match distance_cm {
            Some(cm) => {
                let _ = write!(line, "FRONT   {:03} cm", cm);
            }
            None => {
                let _ = write!(line, "FRONT   --- cm");
            }
        }
        draw_line(display, style, 18, &line)?;

        line.clear();
        let _ = write!(line, "PATH    {}", proximity.label());
        draw_line(display, style, 27, &line)?;

        line.clear();
        let _ = write!(line, "MOTORS  {}", if moving { "FWD" } else { "STOP" });
        draw_line(display, style, 36, &line)?;

        line.clear();
        let _ = write!(line, "THRESH  {:02} cm", CLEAR_THRESHOLD_CM);
        draw_line(display, style, 45, &line)?;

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

mod motors {
    use super::*;

    pub trait PowerOutput {
        fn max_power(&self) -> u16;
        fn set_power(&mut self, duty: u16);
    }

    pub struct MotorPwm(pub Pwm<'static>);

    impl PowerOutput for MotorPwm {
        fn max_power(&self) -> u16 {
            self.0.max_duty_cycle()
        }

        fn set_power(&mut self, duty: u16) {
            let _ = self.0.set_duty_cycle(duty);
        }
    }

    pub struct MotorChannel<P: PowerOutput> {
        in1: Output<'static>,
        in2: Output<'static>,
        power: P,
        inverted: bool,
    }

    impl<P: PowerOutput> MotorChannel<P> {
        pub fn new(in1: Output<'static>, in2: Output<'static>, power: P, inverted: bool) -> Self {
            Self {
                in1,
                in2,
                power,
                inverted,
            }
        }

        pub fn forward(&mut self, duty: u16) {
            if self.inverted {
                self.in1.set_low();
                self.in2.set_high();
            } else {
                self.in1.set_high();
                self.in2.set_low();
            }
            self.power.set_power(duty.min(self.power.max_power()));
        }

        pub fn reverse(&mut self, duty: u16) {
            if self.inverted {
                self.in1.set_high();
                self.in2.set_low();
            } else {
                self.in1.set_low();
                self.in2.set_high();
            }
            self.power.set_power(duty.min(self.power.max_power()));
        }

        pub fn stop(&mut self) {
            self.in1.set_low();
            self.in2.set_low();
            self.power.set_power(0);
        }
    }

    pub enum MotorTarget {
        Channel1,
        Channel2,
        Channel3,
        Channel4,
    }

    pub struct MotorBank {
        stby: Output<'static>,
        ch1: MotorChannel<MotorPwm>,
        ch2: MotorChannel<MotorPwm>,
        ch3: MotorChannel<MotorPwm>,
        ch4: MotorChannel<MotorPwm>,
    }

    impl MotorBank {
        pub fn new(
            stby: Output<'static>,
            ch1: MotorChannel<MotorPwm>,
            ch2: MotorChannel<MotorPwm>,
            ch3: MotorChannel<MotorPwm>,
            ch4: MotorChannel<MotorPwm>,
        ) -> Self {
            Self {
                stby,
                ch1,
                ch2,
                ch3,
                ch4,
            }
        }

        pub fn enable(&mut self) {
            self.stby.set_high();
        }

        pub fn stop_all(&mut self) {
            self.ch1.stop();
            self.ch2.stop();
            self.ch3.stop();
            self.ch4.stop();
            self.stby.set_high();
        }

        pub fn run_single_forward(&mut self, target: MotorTarget, duty: u16) {
            self.enable();
            self.stop_all();
            match target {
                MotorTarget::Channel1 => self.ch1.forward(duty),
                MotorTarget::Channel2 => self.ch2.forward(duty),
                MotorTarget::Channel3 => self.ch3.forward(duty),
                MotorTarget::Channel4 => self.ch4.forward(duty),
            }
        }

        pub fn forward_all(&mut self, duty: u16) {
            self.enable();
            self.ch1.forward(duty);
            self.ch2.forward(duty);
            self.ch3.forward(duty);
            self.ch4.forward(duty);
        }

        pub fn reverse_all(&mut self, duty: u16) {
            self.enable();
            self.ch1.reverse(duty);
            self.ch2.reverse(duty);
            self.ch3.reverse(duty);
            self.ch4.reverse(duty);
        }
    }

    pub fn pwm_motor_config() -> PwmConfig {
        let mut config = PwmConfig::default();
        config.top = 1000;
        config.divider = 125u8.into();
        config
    }
}

mod ultrasonic {
    use super::*;

    pub struct FrontUltrasonic {
        trig: Output<'static>,
        echo: Input<'static>,
    }

    impl FrontUltrasonic {
        pub fn new(trig: Output<'static>, echo: Input<'static>) -> Self {
            Self { trig, echo }
        }

        pub async fn read_distance_cm(&mut self) -> Option<u16> {
            self.trig.set_low();
            Timer::after_micros(2).await;
            self.trig.set_high();
            Timer::after_micros(10).await;
            self.trig.set_low();

            let wait_start = Instant::now();
            while self.echo.is_low() {
                if wait_start.elapsed() > Duration::from_millis(20) {
                    warn!("front echo start timeout");
                    return None;
                }
            }

            let pulse_start = Instant::now();
            while self.echo.is_high() {
                if pulse_start.elapsed() > Duration::from_millis(30) {
                    warn!("front echo pulse timeout");
                    return None;
                }
            }

            let echo_us = pulse_start.elapsed().as_micros();
            Some((echo_us / 58).min(u64::from(u16::MAX)) as u16)
        }
    }
}
