use defmt::warn;
use embassy_rp::gpio::{Input, Output};
use embassy_time::{Duration, Instant, Timer};

use crate::local_config::{ULTRASONIC_PULSE_TIMEOUT_MS, ULTRASONIC_WAIT_START_MS};

pub struct HcSr04 {
    name: &'static str,
    trig: Output<'static>,
    echo: Input<'static>,
}

impl HcSr04 {
    pub fn new(name: &'static str, trig: Output<'static>, echo: Input<'static>) -> Self {
        Self { name, trig, echo }
    }

    pub async fn read_distance_cm(&mut self) -> Option<u16> {
        self.trig.set_low();
        Timer::after_micros(2).await;
        self.trig.set_high();
        Timer::after_micros(10).await;
        self.trig.set_low();

        let wait_start = Instant::now();
        while self.echo.is_low() {
            if wait_start.elapsed() > Duration::from_millis(ULTRASONIC_WAIT_START_MS) {
                warn!("{=str} echo start timeout", self.name);
                return None;
            }
        }

        let pulse_start = Instant::now();
        while self.echo.is_high() {
            if pulse_start.elapsed() > Duration::from_millis(ULTRASONIC_PULSE_TIMEOUT_MS) {
                warn!("{=str} echo pulse timeout", self.name);
                return None;
            }
        }

        Some(distance_cm_from_echo_us(pulse_start.elapsed().as_micros()))
    }

    pub async fn read_min_of(&mut self, attempts: u8) -> Option<u16> {
        let mut best: Option<u16> = None;

        for _ in 0..attempts {
            if let Some(cm) = self.read_distance_cm().await {
                best = Some(best.map_or(cm, |current| current.min(cm)));
            }
            Timer::after(Duration::from_millis(28)).await;
        }

        best
    }

    pub async fn read_max_of(&mut self, attempts: u8) -> Option<u16> {
        let mut best: Option<u16> = None;

        for _ in 0..attempts {
            if let Some(cm) = self.read_distance_cm().await {
                best = Some(best.map_or(cm, |current| current.max(cm)));
            }
            Timer::after(Duration::from_millis(28)).await;
        }

        best
    }
}

pub fn distance_cm_from_echo_us(echo_us: u64) -> u16 {
    (echo_us / 58).min(u64::from(u16::MAX)) as u16
}
