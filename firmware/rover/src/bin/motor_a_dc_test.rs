#![no_std]
#![no_main]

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

    let mut stby = Output::new(p.PIN_11, Level::High);
    let mut ain1 = Output::new(p.PIN_12, Level::Low);
    let mut ain2 = Output::new(p.PIN_13, Level::High);
    let mut pwma = Output::new(p.PIN_14, Level::High);

    loop {
        stby.set_high();
        ain1.set_low();
        ain2.set_high();
        pwma.set_high();
        Timer::after(Duration::from_secs(60)).await;
    }
}
