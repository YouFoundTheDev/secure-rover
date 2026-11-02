use embassy_rp::gpio::Output;
use embassy_time::{Duration, Timer};

pub struct Buzzer {
    pin: Output<'static>,
}

impl Buzzer {
    pub fn new(pin: Output<'static>) -> Self {
        Self { pin }
    }

    pub async fn beep_short(&mut self) {
        self.pin.set_high();
        Timer::after(Duration::from_millis(80)).await;
        self.pin.set_low();
        Timer::after(Duration::from_millis(120)).await;
    }

    pub async fn beep_warning(&mut self) {
        self.pin.set_high();
        Timer::after(Duration::from_millis(60)).await;
        self.pin.set_low();
        Timer::after(Duration::from_millis(80)).await;
        self.pin.set_high();
        Timer::after(Duration::from_millis(60)).await;
        self.pin.set_low();
    }

    pub async fn beep_safe_mode_tick(&mut self) {
        self.pin.set_high();
        Timer::after(Duration::from_millis(120)).await;
        self.pin.set_low();
    }
}
