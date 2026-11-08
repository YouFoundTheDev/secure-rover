#![no_std]
#![no_main]

#[path = "../rp2350_boot.rs"]
mod rp2350_boot;

use embassy_executor::Spawner;
use embassy_rp::gpio::{Level, Output};
use embassy_time::{Duration, Timer};
use {defmt_rtt as _, panic_probe as _};

#[embassy_executor::main]
async fn main(_spawner: Spawner) {
    let p = embassy_rp::init(Default::default());

    let mut stby = Output::new(p.PIN_11, Level::Low);
    let mut test_pin = Output::new(p.PIN_12, Level::Low);

    stby.set_high();
    test_pin.set_high();

    loop {
        Timer::after(Duration::from_secs(60)).await;
    }
}
