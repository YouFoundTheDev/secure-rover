use embassy_rp::{
    gpio::Output,
    pwm::{Config as PwmConfig, Pwm, SetDutyCycle},
};

pub struct MotorPwm(pub Pwm<'static>);

impl MotorPwm {
    fn max_power(&self) -> u16 {
        self.0.max_duty_cycle()
    }

    fn set_power(&mut self, duty: u16) {
        let _ = self.0.set_duty_cycle(duty.min(self.max_power()));
    }
}

pub struct MotorChannel {
    in1: Output<'static>,
    in2: Output<'static>,
    pwm: MotorPwm,
    inverted: bool,
}

impl MotorChannel {
    pub fn new(
        in1: Output<'static>,
        in2: Output<'static>,
        pwm: Pwm<'static>,
        inverted: bool,
    ) -> Self {
        Self {
            in1,
            in2,
            pwm: MotorPwm(pwm),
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
        self.pwm.set_power(duty);
    }

    pub fn reverse(&mut self, duty: u16) {
        if self.inverted {
            self.in1.set_high();
            self.in2.set_low();
        } else {
            self.in1.set_low();
            self.in2.set_high();
        }
        self.pwm.set_power(duty);
    }

    pub fn stop(&mut self) {
        self.in1.set_low();
        self.in2.set_low();
        self.pwm.set_power(0);
    }
}

#[derive(Clone, Copy)]
pub enum MotorId {
    LeftFront,
    LeftRear,
    RightFront,
    RightRear,
}

pub struct MotorBank {
    stby: Output<'static>,
    pub left_front: MotorChannel,
    pub left_rear: MotorChannel,
    pub right_front: MotorChannel,
    pub right_rear: MotorChannel,
}

impl MotorBank {
    pub fn new(
        stby: Output<'static>,
        left_front: MotorChannel,
        left_rear: MotorChannel,
        right_front: MotorChannel,
        right_rear: MotorChannel,
    ) -> Self {
        Self {
            stby,
            left_front,
            left_rear,
            right_front,
            right_rear,
        }
    }

    pub fn enable(&mut self) {
        self.stby.set_high();
    }

    pub fn stop_all(&mut self) {
        self.left_front.stop();
        self.left_rear.stop();
        self.right_front.stop();
        self.right_rear.stop();
        self.stby.set_high();
    }

    pub fn run_single_forward(&mut self, motor: MotorId, duty: u16) {
        self.enable();
        self.stop_all();
        match motor {
            MotorId::LeftFront => self.left_front.forward(duty),
            MotorId::LeftRear => self.left_rear.forward(duty),
            MotorId::RightFront => self.right_front.forward(duty),
            MotorId::RightRear => self.right_rear.forward(duty),
        }
    }

    pub fn forward_all(&mut self, duty: u16) {
        self.enable();
        self.left_front.forward(duty);
        self.left_rear.forward(duty);
        self.right_front.forward(duty);
        self.right_rear.forward(duty);
    }

    pub fn reverse_all(&mut self, duty: u16) {
        self.enable();
        self.left_front.reverse(duty);
        self.left_rear.reverse(duty);
        self.right_front.reverse(duty);
        self.right_rear.reverse(duty);
    }

    pub fn turn_left_in_place(&mut self, duty: u16) {
        self.enable();
        self.left_front.reverse(duty);
        self.left_rear.reverse(duty);
        self.right_front.forward(duty);
        self.right_rear.forward(duty);
    }

    pub fn turn_right_in_place(&mut self, duty: u16) {
        self.enable();
        self.left_front.forward(duty);
        self.left_rear.forward(duty);
        self.right_front.reverse(duty);
        self.right_rear.reverse(duty);
    }
}

pub fn pwm_motor_config() -> PwmConfig {
    let mut config = PwmConfig::default();
    config.top = 1000;
    config.divider = 125u8.into();
    config
}
