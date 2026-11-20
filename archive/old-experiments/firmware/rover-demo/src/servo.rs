use embassy_rp::{
    clocks::clk_sys_freq,
    pwm::{Config as PwmConfig, Pwm, SetDutyCycle},
};
use embassy_time::{Duration, Timer};

use crate::config::{
    SERVO_CENTER_US, SERVO_MAX_US, SERVO_MIN_US, SERVO_PERIOD_US, SERVO_STEP_DELAY_MS,
    SERVO_STEP_US,
};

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

    pub async fn move_to_angle(&mut self, angle_deg: i16) {
        self.move_smooth_to(pulse_for_angle(angle_deg)).await;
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

pub fn pulse_for_angle(angle_deg: i16) -> u16 {
    let angle_deg = angle_deg.clamp(-90, 90);
    if angle_deg < 0 {
        let span = SERVO_CENTER_US - SERVO_MIN_US;
        SERVO_CENTER_US - ((span as i32 * (-angle_deg as i32)) / 90) as u16
    } else {
        let span = SERVO_MAX_US - SERVO_CENTER_US;
        SERVO_CENTER_US + ((span as i32 * angle_deg as i32) / 90) as u16
    }
}

pub fn servo_pwm_config() -> PwmConfig {
    let mut config = PwmConfig::default();

    // Embassy's default RP235x clock is 150 MHz. Dividing down to 1 MHz gives
    // 1 PWM tick = 1 microsecond, which lets us express servo pulse widths
    // directly in microseconds. A standard hobby servo expects about 50 Hz
    // (20 ms period), and ~1.5 ms is the center pulse.
    let divider = (clk_sys_freq() / 1_000_000) as u8;
    config.divider = divider.into();
    config.top = SERVO_PERIOD_US - 1;
    config
}
