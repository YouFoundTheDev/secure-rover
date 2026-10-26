#![no_std]
#![no_main]

use defmt::info;
use embassy_executor::Spawner;
use embassy_rp::{
    block::{item_image_type_exe, item_vector_table, Architecture, Block, Security},
    gpio::{Level, Output},
    pwm::{Config as PwmConfig, Pwm, SetDutyCycle},
};
use embassy_time::{Duration, Timer};
use {defmt_rtt as _, panic_probe as _};

#[link_section = ".start_block"]
#[used]
static IMAGE_DEF: Block<3> = Block::new([
    item_image_type_exe(Security::Secure, Architecture::Arm),
    item_vector_table(0x1000_0100)[0],
    item_vector_table(0x1000_0100)[1],
]);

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

    info!("single motor bench test");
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
