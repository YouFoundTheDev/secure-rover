#![no_std]
#![no_main]

#[path = "../rp2350_boot.rs"]
mod rp2350_boot;

use defmt::info;
use embassy_executor::Spawner;
use embassy_rp::{
    gpio::{Level, Output},
    pwm::{Config as PwmConfig, Pwm, SetDutyCycle},
};
use embassy_time::{Duration, Timer};
use {defmt_rtt as _, panic_probe as _};

#[embassy_executor::main]
async fn main(_spawner: Spawner) {
    let p = embassy_rp::init(Default::default());

    let mut stby = Output::new(p.PIN_11, Level::Low);
    let mut ain1 = Output::new(p.PIN_12, Level::Low);
    let mut ain2 = Output::new(p.PIN_13, Level::Low);
    let mut pwm = Pwm::new_output_a(p.PWM_SLICE7, p.PIN_14, pwm_motor_config());

    let _ = pwm.set_duty_cycle(0);
    ain1.set_low();
    ain2.set_low();

    info!("motor_single_test boot");
    Timer::after_millis(1200).await;

    stby.set_high();
    info!("STBY high");

    loop {
        info!("forward");
        ain1.set_low();
        ain2.set_high();
        let _ = pwm.set_duty_cycle(760);
        Timer::after(Duration::from_millis(1800)).await;

        info!("stop");
        ain1.set_low();
        ain2.set_low();
        let _ = pwm.set_duty_cycle(0);
        Timer::after(Duration::from_millis(1400)).await;

        info!("reverse");
        ain1.set_high();
        ain2.set_low();
        let _ = pwm.set_duty_cycle(760);
        Timer::after(Duration::from_millis(1800)).await;

        info!("stop");
        ain1.set_low();
        ain2.set_low();
        let _ = pwm.set_duty_cycle(0);
        Timer::after(Duration::from_millis(1800)).await;
    }
}

fn pwm_motor_config() -> PwmConfig {
    let mut config = PwmConfig::default();
    config.top = 1000;
    config.divider = 125u8.into();
    config
}
