use rover_core::{MotorOutput, RoverState, Telemetry};

pub trait DigitalOutput {
    fn set_high(&mut self);
    fn set_low(&mut self);
}

pub trait DigitalInput {
    fn is_high(&self) -> bool;

    fn is_low(&self) -> bool {
        !self.is_high()
    }
}

pub trait PwmOutput {
    fn max_duty(&self) -> u16;
    fn set_duty(&mut self, duty: u16);
}

pub trait AnalogRead {
    fn read_u16(&mut self) -> u16;
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DriverError {
    EchoTimeout,
    InvalidEcho,
}

pub struct Tb6612Motor<In1, In2, Pwm> {
    in1: In1,
    in2: In2,
    pwm: Pwm,
    inverted: bool,
}

impl<In1, In2, Pwm> Tb6612Motor<In1, In2, Pwm>
where
    In1: DigitalOutput,
    In2: DigitalOutput,
    Pwm: PwmOutput,
{
    pub fn new(in1: In1, in2: In2, pwm: Pwm) -> Self {
        Self {
            in1,
            in2,
            pwm,
            inverted: false,
        }
    }

    pub fn new_inverted(in1: In1, in2: In2, pwm: Pwm) -> Self {
        Self {
            in1,
            in2,
            pwm,
            inverted: true,
        }
    }

    pub fn set_speed(&mut self, speed: i16) {
        let speed = speed.clamp(-1000, 1000);
        if speed == 0 {
            self.coast();
            return;
        }

        let forward = if self.inverted { speed < 0 } else { speed > 0 };

        if forward {
            self.in1.set_high();
            self.in2.set_low();
        } else {
            self.in1.set_low();
            self.in2.set_high();
        }

        self.pwm
            .set_duty(scale_duty(speed.unsigned_abs(), self.pwm.max_duty()));
    }

    pub fn brake(&mut self) {
        self.in1.set_high();
        self.in2.set_high();
        self.pwm.set_duty(self.pwm.max_duty());
    }

    pub fn coast(&mut self) {
        self.in1.set_low();
        self.in2.set_low();
        self.pwm.set_duty(0);
    }
}

pub trait SignedMotor {
    fn set_speed(&mut self, speed: i16);
}

impl<In1, In2, Pwm> SignedMotor for Tb6612Motor<In1, In2, Pwm>
where
    In1: DigitalOutput,
    In2: DigitalOutput,
    Pwm: PwmOutput,
{
    fn set_speed(&mut self, speed: i16) {
        Tb6612Motor::set_speed(self, speed);
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MotorId {
    LeftFront,
    LeftRear,
    RightFront,
    RightRear,
}

pub struct RoverDrive<Stby, Lf, Rf, Lr, Rr> {
    stby: Stby,
    left_front: Lf,
    right_front: Rf,
    left_rear: Lr,
    right_rear: Rr,
}

impl<Stby, Lf, Rf, Lr, Rr> RoverDrive<Stby, Lf, Rf, Lr, Rr>
where
    Stby: DigitalOutput,
    Lf: SignedMotor,
    Rf: SignedMotor,
    Lr: SignedMotor,
    Rr: SignedMotor,
{
    pub fn new(stby: Stby, left_front: Lf, right_front: Rf, left_rear: Lr, right_rear: Rr) -> Self {
        Self {
            stby,
            left_front,
            right_front,
            left_rear,
            right_rear,
        }
    }

    pub fn enable(&mut self) {
        self.stby.set_high();
    }

    pub fn disable(&mut self) {
        self.stop();
        self.stby.set_low();
    }

    pub fn apply(&mut self, output: MotorOutput) {
        self.enable();
        self.left_front.set_speed(output.left);
        self.left_rear.set_speed(output.left);
        self.right_front.set_speed(output.right);
        self.right_rear.set_speed(output.right);
    }

    pub fn stop(&mut self) {
        self.left_front.set_speed(0);
        self.left_rear.set_speed(0);
        self.right_front.set_speed(0);
        self.right_rear.set_speed(0);
    }

    pub fn stop_all(&mut self) {
        self.stop();
        self.stby.set_high();
    }

    pub fn forward_all(&mut self, speed: i16) {
        self.apply(MotorOutput {
            left: speed,
            right: speed,
        });
    }

    pub fn reverse_all(&mut self, speed: i16) {
        let speed = -speed.abs();
        self.apply(MotorOutput {
            left: speed,
            right: speed,
        });
    }

    pub fn turn_left_in_place(&mut self, speed: i16) {
        let speed = speed.abs();
        self.apply(MotorOutput {
            left: -speed,
            right: speed,
        });
    }

    pub fn turn_right_in_place(&mut self, speed: i16) {
        let speed = speed.abs();
        self.apply(MotorOutput {
            left: speed,
            right: -speed,
        });
    }

    pub fn run_single_forward(&mut self, motor: MotorId, speed: i16) {
        self.enable();
        self.stop();

        let speed = speed.abs();
        match motor {
            MotorId::LeftFront => self.left_front.set_speed(speed),
            MotorId::LeftRear => self.left_rear.set_speed(speed),
            MotorId::RightFront => self.right_front.set_speed(speed),
            MotorId::RightRear => self.right_rear.set_speed(speed),
        }
    }
}

pub struct Servo<Pwm> {
    pwm: Pwm,
    min_pulse_us: u16,
    max_pulse_us: u16,
    period_us: u16,
}

impl<Pwm> Servo<Pwm>
where
    Pwm: PwmOutput,
{
    pub fn mg90s(pwm: Pwm) -> Self {
        Self {
            pwm,
            min_pulse_us: 500,
            max_pulse_us: 2500,
            period_us: 20_000,
        }
    }

    pub fn set_angle_deg(&mut self, angle: i16) {
        let angle = angle.clamp(-90, 90) + 90;
        let pulse_span = u32::from(self.max_pulse_us - self.min_pulse_us);
        let pulse_us = u32::from(self.min_pulse_us) + (pulse_span * angle as u32 / 180);
        let duty = pulse_us * u32::from(self.pwm.max_duty()) / u32::from(self.period_us);
        self.pwm.set_duty(duty.min(u32::from(u16::MAX)) as u16);
    }
}

pub struct HcSr04<Trig, Echo> {
    trig: Trig,
    echo: Echo,
}

impl<Trig, Echo> HcSr04<Trig, Echo>
where
    Trig: DigitalOutput,
    Echo: DigitalInput,
{
    pub fn new(trig: Trig, echo: Echo) -> Self {
        Self { trig, echo }
    }

    pub fn trigger(&mut self) {
        self.trig.set_low();
        self.trig.set_high();
        self.trig.set_low();
    }

    pub fn echo_pin_high(&self) -> bool {
        self.echo.is_high()
    }

    pub fn distance_cm_from_echo_us(echo_us: u32) -> Result<u16, DriverError> {
        if echo_us == 0 {
            return Err(DriverError::InvalidEcho);
        }

        let cm = echo_us / 58;
        Ok(cm.min(u32::from(u16::MAX)) as u16)
    }
}

pub struct BatteryAdc<Adc> {
    adc: Adc,
    reference_mv: u32,
    divider_top_ohm: u32,
    divider_bottom_ohm: u32,
}

impl<Adc> BatteryAdc<Adc>
where
    Adc: AnalogRead,
{
    pub fn two_cell(adc: Adc) -> Self {
        Self {
            adc,
            reference_mv: 3300,
            divider_top_ohm: 100_000,
            divider_bottom_ohm: 47_000,
        }
    }

    pub fn read_battery_mv(&mut self) -> u16 {
        let raw = u32::from(self.adc.read_u16());
        let pin_mv = raw * self.reference_mv / 65_535;
        let battery_mv =
            pin_mv * (self.divider_top_ohm + self.divider_bottom_ohm) / self.divider_bottom_ohm;

        battery_mv.min(u32::from(u16::MAX)) as u16
    }
}

pub trait StatusLed {
    fn set_status_color(&mut self, red: u8, green: u8, blue: u8);
}

pub struct AlertOutputs<Led, Buzzer> {
    led: Led,
    buzzer: Buzzer,
}

impl<Led, Buzzer> AlertOutputs<Led, Buzzer>
where
    Led: StatusLed,
    Buzzer: DigitalOutput,
{
    pub fn new(led: Led, buzzer: Buzzer) -> Self {
        Self { led, buzzer }
    }

    pub fn apply(&mut self, telemetry: Telemetry) {
        match telemetry.state {
            RoverState::SafeMode => {
                self.led.set_status_color(255, 0, 32);
                self.buzzer.set_high();
            }
            RoverState::UnderAttack => {
                self.led.set_status_color(255, 180, 0);
                self.buzzer.set_low();
            }
            _ => {
                self.led.set_status_color(0, 180, 80);
                self.buzzer.set_low();
            }
        }
    }
}

pub fn scale_duty(value_per_mille: u16, max_duty: u16) -> u16 {
    let value = u32::from(value_per_mille.min(1000));
    ((value * u32::from(max_duty)) / 1000) as u16
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn echo_duration_converts_to_distance() {
        assert_eq!(
            HcSr04::<DummyOut, DummyIn>::distance_cm_from_echo_us(5800),
            Ok(100)
        );
    }

    #[test]
    fn servo_center_uses_middle_pulse() {
        let pwm = DummyPwm::new(20_000);
        let mut servo = Servo::mg90s(pwm);

        servo.set_angle_deg(0);

        assert_eq!(servo.pwm.duty, 1500);
    }

    #[derive(Clone, Copy)]
    struct DummyOut;

    impl DigitalOutput for DummyOut {
        fn set_high(&mut self) {}
        fn set_low(&mut self) {}
    }

    struct DummyIn;

    impl DigitalInput for DummyIn {
        fn is_high(&self) -> bool {
            false
        }
    }

    struct DummyPwm {
        max: u16,
        duty: u16,
    }

    impl DummyPwm {
        fn new(max: u16) -> Self {
            Self { max, duty: 0 }
        }
    }

    impl PwmOutput for DummyPwm {
        fn max_duty(&self) -> u16 {
            self.max
        }

        fn set_duty(&mut self, duty: u16) {
            self.duty = duty;
        }
    }
}
