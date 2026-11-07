#![no_std]
#![no_main]

#[path = "../rp2350_boot.rs"]
mod rp2350_boot;

use core::fmt::Write;
use defmt::info;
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
    mono_font::{ascii::FONT_6X10, MonoTextStyleBuilder},
    pixelcolor::BinaryColor,
    prelude::*,
    text::{Baseline, Text},
};
use heapless::String;
use ssd1306::{mode, prelude::*, I2CDisplayInterface, Ssd1306Async};
use {defmt_rtt as _, panic_probe as _};

bind_interrupts!(struct Irqs {
    I2C1_IRQ => i2c::InterruptHandler<I2C1>;
});

enum Phase {
    Forward,
    StopA,
    Reverse,
    StopB,
}

impl Phase {
    fn label(&self) -> &'static str {
        match self {
            Self::Forward => "FORWARD",
            Self::StopA | Self::StopB => "STOP",
            Self::Reverse => "REVERSE",
        }
    }
}

#[embassy_executor::main]
async fn main(_spawner: Spawner) {
    let p = embassy_rp::init(Default::default());
    info!("bringup_test boot");

    let mut i2c = I2c::new_async(p.I2C1, p.PIN_3, p.PIN_2, Irqs, Default::default());
    let oled_addr = probe_oled_address(&mut i2c).await.unwrap_or(0x3C);
    info!("oled addr={=u8:x}", oled_addr);
    let interface = I2CDisplayInterface::new_custom_address(i2c, oled_addr);
    let mut display = Ssd1306Async::new(interface, DisplaySize128x64, DisplayRotation::Rotate0)
        .into_buffered_graphics_mode();
    let _ = display.init().await;

    let mut trig = Output::new(p.PIN_4, Level::Low);
    let echo = Input::new(p.PIN_5, Pull::Down);

    let mut stby = Output::new(p.PIN_11, Level::Low);
    let mut ain1 = Output::new(p.PIN_12, Level::Low);
    let mut ain2 = Output::new(p.PIN_13, Level::Low);
    let mut pwm = Pwm::new_output_a(p.PWM_SLICE7, p.PIN_14, pwm_motor_config());

    let _ = pwm.set_duty_cycle(0);
    ain1.set_low();
    ain2.set_low();
    stby.set_high();

    let mut phase = Phase::Forward;

    loop {
        match phase {
            Phase::Forward => {
                ain1.set_low();
                ain2.set_high();
                let _ = pwm.set_duty_cycle(760);
            }
            Phase::Reverse => {
                ain1.set_high();
                ain2.set_low();
                let _ = pwm.set_duty_cycle(760);
            }
            Phase::StopA | Phase::StopB => {
                ain1.set_low();
                ain2.set_low();
                let _ = pwm.set_duty_cycle(0);
            }
        }

        let distance = sample_hcsr04_cm(&mut trig, &echo).await.unwrap_or(0);
        let _ = render_status(&mut display, phase.label(), distance).await;

        match phase {
            Phase::Forward => {
                info!("bringup forward, front={}cm", distance);
                Timer::after(Duration::from_millis(1800)).await;
                phase = Phase::StopA;
            }
            Phase::StopA => {
                info!("bringup stop, front={}cm", distance);
                Timer::after(Duration::from_millis(1200)).await;
                phase = Phase::Reverse;
            }
            Phase::Reverse => {
                info!("bringup reverse, front={}cm", distance);
                Timer::after(Duration::from_millis(1800)).await;
                phase = Phase::StopB;
            }
            Phase::StopB => {
                info!("bringup stop, front={}cm", distance);
                Timer::after(Duration::from_millis(1400)).await;
                phase = Phase::Forward;
            }
        }
    }
}

async fn probe_oled_address(i2c: &mut I2c<'static, I2C1, i2c::Async>) -> Option<u8> {
    for addr in [0x3C_u8, 0x3D_u8] {
        if i2c.write_async(addr, [0x00, 0xAE]).await.is_ok() {
            return Some(addr);
        }
    }
    None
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

async fn render_status<DI>(
    display: &mut Ssd1306Async<
        DI,
        DisplaySize128x64,
        mode::BufferedGraphicsModeAsync<DisplaySize128x64>,
    >,
    phase: &str,
    distance_cm: u16,
) -> Result<(), ()>
where
    DI: display_interface::AsyncWriteOnlyDataCommand,
{
    let style = MonoTextStyleBuilder::new()
        .font(&FONT_6X10)
        .text_color(BinaryColor::On)
        .build();
    let mut line: String<32> = String::new();

    display.clear_buffer();

    Text::with_baseline("BRINGUP TEST", Point::new(0, 0), style, Baseline::Top)
        .draw(display)
        .map_err(|_| ())?;

    let _ = write!(line, "MOTOR {}", phase);
    Text::with_baseline(&line, Point::new(0, 16), style, Baseline::Top)
        .draw(display)
        .map_err(|_| ())?;

    line.clear();
    let _ = write!(line, "FRONT {:03} cm", distance_cm);
    Text::with_baseline(&line, Point::new(0, 32), style, Baseline::Top)
        .draw(display)
        .map_err(|_| ())?;

    Text::with_baseline("GP4/5  GP11-14", Point::new(0, 48), style, Baseline::Top)
        .draw(display)
        .map_err(|_| ())?;

    display.flush().await.map_err(|_| ())
}

fn pwm_motor_config() -> PwmConfig {
    let mut config = PwmConfig::default();
    config.top = 1000;
    config.divider = 125u8.into();
    config
}
