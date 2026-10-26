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

struct MotorChannel {
    in1: Output<'static>,
    in2: Output<'static>,
    pwm: Pwm<'static>,
    inverted: bool,
}

impl MotorChannel {
    fn forward(&mut self, duty: u16) {
        self.set_direction(true);
        let _ = self.pwm.set_duty_cycle(duty);
    }

    fn reverse(&mut self, duty: u16) {
        self.set_direction(false);
        let _ = self.pwm.set_duty_cycle(duty);
    }

    fn stop(&mut self) {
        self.in1.set_low();
        self.in2.set_low();
        let _ = self.pwm.set_duty_cycle(0);
    }

    fn set_direction(&mut self, forward: bool) {
        let normal_forward = if self.inverted { !forward } else { forward };

        if normal_forward {
            self.in1.set_high();
            self.in2.set_low();
        } else {
            self.in1.set_low();
            self.in2.set_high();
        }
    }
}

#[embassy_executor::main]
async fn main(_spawner: Spawner) {
    let p = embassy_rp::init(Default::default());

    info!("motor bench test");
    info!("single-channel sweep");

    let mut stby = Output::new(p.PIN_11, Level::Low);

    let mut left_front = MotorChannel {
        in1: Output::new(p.PIN_12, Level::Low),
        in2: Output::new(p.PIN_13, Level::Low),
        pwm: Pwm::new_output_a(p.PWM_SLICE7, p.PIN_14, pwm_motor_config()),
        inverted: true,
    };

    let mut left_rear = MotorChannel {
        in1: Output::new(p.PIN_15, Level::Low),
        in2: Output::new(p.PIN_16, Level::Low),
        pwm: Pwm::new_output_b(p.PWM_SLICE0, p.PIN_17, pwm_motor_config()),
        inverted: true,
    };

    let mut right_front = MotorChannel {
        in1: Output::new(p.PIN_18, Level::Low),
        in2: Output::new(p.PIN_19, Level::Low),
        pwm: Pwm::new_output_a(p.PWM_SLICE2, p.PIN_20, pwm_motor_config()),
        inverted: false,
    };

    let mut right_rear = MotorChannel {
        in1: Output::new(p.PIN_21, Level::Low),
        in2: Output::new(p.PIN_22, Level::Low),
        pwm: Pwm::new_output_a(p.PWM_SLICE6, p.PIN_28, pwm_motor_config()),
        inverted: false,
    };

    all_stop(
        &mut left_front,
        &mut right_front,
        &mut left_rear,
        &mut right_rear,
    );
    Timer::after_millis(1200).await;

    stby.set_high();
    info!("STBY high");

    loop {
        test_motor("left_front forward", &mut left_front, true).await;
        test_motor("left_front reverse", &mut left_front, false).await;

        test_motor("right_front forward", &mut right_front, true).await;
        test_motor("right_front reverse", &mut right_front, false).await;

        test_motor("left_rear forward", &mut left_rear, true).await;
        test_motor("left_rear reverse", &mut left_rear, false).await;

        test_motor("right_rear forward", &mut right_rear, true).await;
        test_motor("right_rear reverse", &mut right_rear, false).await;

        info!("all forward");
        left_front.forward(700);
        right_front.forward(700);
        left_rear.forward(700);
        right_rear.forward(700);
        Timer::after(Duration::from_millis(1800)).await;

        info!("all stop");
        all_stop(
            &mut left_front,
            &mut right_front,
            &mut left_rear,
            &mut right_rear,
        );
        Timer::after(Duration::from_millis(1400)).await;
    }
}

async fn test_motor(label: &str, motor: &mut MotorChannel, forward: bool) {
    info!("{}", label);

    if forward {
        motor.forward(760);
    } else {
        motor.reverse(760);
    }

    Timer::after(Duration::from_millis(1400)).await;
    motor.stop();
    Timer::after(Duration::from_millis(900)).await;
}

fn all_stop(
    left_front: &mut MotorChannel,
    right_front: &mut MotorChannel,
    left_rear: &mut MotorChannel,
    right_rear: &mut MotorChannel,
) {
    left_front.stop();
    right_front.stop();
    left_rear.stop();
    right_rear.stop();
}

fn pwm_motor_config() -> PwmConfig {
    let mut config = PwmConfig::default();
    config.top = 1000;
    config.divider = 125u8.into();
    config
}
