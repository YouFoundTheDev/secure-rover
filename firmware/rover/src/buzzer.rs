use embassy_rp::gpio::Output;
use embassy_time::{Duration, Timer};

pub struct Buzzer {
    pin: Output<'static>,
}

impl Buzzer {
    pub fn new(pin: Output<'static>) -> Self {
        Self { pin }
    }

    pub async fn boot_chirp(&mut self) {
        self.pulse(35).await;
        Timer::after(Duration::from_millis(55)).await;
        self.pulse(55).await;
    }

    pub async fn ready_beep(&mut self) {
        self.pulse(45).await;
    }

    pub async fn obstacle_warning(&mut self) {
        self.pulse(35).await;
        Timer::after(Duration::from_millis(65)).await;
        self.pulse(115).await;
    }

    pub async fn under_attack_alert(&mut self) {
        for _ in 0..4 {
            self.pulse(35).await;
            Timer::after(Duration::from_millis(40)).await;
        }
    }

    pub async fn safe_mode_tick(&mut self) {
        self.pulse(180).await;
        Timer::after(Duration::from_millis(120)).await;
        self.pulse(180).await;
    }

    pub async fn recovery_ack(&mut self) {
        self.pulse(40).await;
        Timer::after(Duration::from_millis(60)).await;
        self.pulse(75).await;
    }

    pub async fn critical_fault(&mut self) {
        self.pulse(420).await;
    }

    async fn pulse(&mut self, ms: u64) {
        self.pin.set_high();
        Timer::after(Duration::from_millis(ms)).await;
        self.pin.set_low();
    }
}
