#![no_std]
#![no_main]

use defmt::info;
use embassy_executor::Spawner;
use embassy_rp::{
    block::{item_image_type_exe, item_vector_table, Architecture, Block, Security},
    gpio::{Level, Output},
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
    let mut test_pin = Output::new(p.PIN_12, Level::Low);

    info!("standby pin blink test");

    loop {
        info!("pins high");
        stby.set_high();
        test_pin.set_high();
        Timer::after(Duration::from_millis(1000)).await;

        info!("pins low");
        stby.set_low();
        test_pin.set_low();
        Timer::after(Duration::from_millis(1000)).await;
    }
}
