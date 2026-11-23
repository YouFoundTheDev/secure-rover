#![no_std]
#![no_main]

mod rp2350_boot;

use defmt::info;
use embassy_executor::Spawner;
use embassy_rp::pwm::{Config as PwmConfig, Pwm, SetDutyCycle};
use embassy_time::{Duration, Timer};
use {defmt_rtt as _, panic_probe as _};

// MG90S radar servo signal is wired to GP8 in this project.
//
// Standard hobby servos expect:
// - about 50 Hz update rate, which means a 20 ms period
// - about 1.5 ms high pulse for the center position
// - shorter pulse for one side, longer pulse for the other side
//
// On RP235x with Embassy's default clock config, clk_sys is 150 MHz.
// We use a PWM divider of 150 so the PWM counter ticks at 1 MHz:
// - 1 tick = 1 microsecond
// - top = 20_000 gives a 20 ms period -> 50 Hz
// - duty = 1_500 gives a 1.5 ms pulse -> centered servo
const SERVO_PERIOD_US: u16 = 20_000;
const SERVO_CENTER_PULSE_US: u16 = 1_500;
const RP235X_DEFAULT_SYS_DIVIDER: u8 = 150;

#[embassy_executor::main]
async fn main(_spawner: Spawner) {
    let p = embassy_rp::init(Default::default());

    let mut servo = Pwm::new_output_a(p.PWM_SLICE4, p.PIN_8, servo_pwm_config());

    // Set the servo to the center pulse immediately on boot.
    let _ = servo.set_duty_cycle(SERVO_CENTER_PULSE_US);
    info!("servo_center_test boot");
    info!("servo on GP8, holding center pulse at 1500us");

    // The PWM hardware keeps outputting the configured waveform.
    // We re-apply the same duty periodically just to keep the intent explicit
    // and make the loop easy to extend later if you want angle commands.
    loop {
        let _ = servo.set_duty_cycle(SERVO_CENTER_PULSE_US);
        Timer::after(Duration::from_secs(1)).await;
    }
}

fn servo_pwm_config() -> PwmConfig {
    let mut config = PwmConfig::default();

    // 150 MHz / 150 = 1 MHz -> 1 tick per microsecond
    config.divider = RP235X_DEFAULT_SYS_DIVIDER.into();

    // 20,000 ticks at 1 us/tick = 20 ms period = 50 Hz
    config.top = SERVO_PERIOD_US;

    config
}
