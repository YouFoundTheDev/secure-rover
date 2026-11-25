#![no_std]
#![no_main]

use cortex_m_rt::entry;
use embassy_rp::{
    block::{item_image_type_exe, item_vector_table, Architecture, Block, Security},
    gpio::{Level, Output},
};
use {defmt_rtt as _, panic_probe as _};

#[link_section = ".start_block"]
#[used]
static IMAGE_DEF: Block<3> = Block::new([
    item_image_type_exe(Security::Secure, Architecture::Arm),
    item_vector_table(0x1000_0100)[0],
    item_vector_table(0x1000_0100)[1],
]);

#[entry]
fn main() -> ! {
    let p = embassy_rp::init(Default::default());

    let mut stby = Output::new(p.PIN_11, Level::Low);

    // TB6612 #1
    let mut md1_ain1 = Output::new(p.PIN_12, Level::Low);
    let mut md1_ain2 = Output::new(p.PIN_13, Level::Low);
    let mut md1_pwma = Output::new(p.PIN_14, Level::Low);

    let mut md1_bin1 = Output::new(p.PIN_15, Level::Low);
    let mut md1_bin2 = Output::new(p.PIN_16, Level::Low);
    let mut md1_pwmb = Output::new(p.PIN_17, Level::Low);

    // TB6612 #2
    let mut md2_ain1 = Output::new(p.PIN_18, Level::Low);
    let mut md2_ain2 = Output::new(p.PIN_19, Level::Low);
    let mut md2_pwma = Output::new(p.PIN_20, Level::Low);

    let mut md2_bin1 = Output::new(p.PIN_21, Level::Low);
    let mut md2_bin2 = Output::new(p.PIN_22, Level::Low);
    let mut md2_pwmb = Output::new(p.PIN_28, Level::Low);

    loop {
        stby.set_high();

        all_forward(
            &mut md1_ain1,
            &mut md1_ain2,
            &mut md1_pwma,
            &mut md1_bin1,
            &mut md1_bin2,
            &mut md1_pwmb,
            &mut md2_ain1,
            &mut md2_ain2,
            &mut md2_pwma,
            &mut md2_bin1,
            &mut md2_bin2,
            &mut md2_pwmb,
        );
        delay_seconds(3);

        all_stop(
            &mut md1_pwma,
            &mut md1_pwmb,
            &mut md2_pwma,
            &mut md2_pwmb,
        );
        delay_seconds(2);

        all_reverse(
            &mut md1_ain1,
            &mut md1_ain2,
            &mut md1_pwma,
            &mut md1_bin1,
            &mut md1_bin2,
            &mut md1_pwmb,
            &mut md2_ain1,
            &mut md2_ain2,
            &mut md2_pwma,
            &mut md2_bin1,
            &mut md2_bin2,
            &mut md2_pwmb,
        );
        delay_seconds(3);

        all_stop(
            &mut md1_pwma,
            &mut md1_pwmb,
            &mut md2_pwma,
            &mut md2_pwmb,
        );
        delay_seconds(2);

        spin_left(
            &mut md1_ain1,
            &mut md1_ain2,
            &mut md1_pwma,
            &mut md1_bin1,
            &mut md1_bin2,
            &mut md1_pwmb,
            &mut md2_ain1,
            &mut md2_ain2,
            &mut md2_pwma,
            &mut md2_bin1,
            &mut md2_bin2,
            &mut md2_pwmb,
        );
        delay_seconds(3);

        all_stop(
            &mut md1_pwma,
            &mut md1_pwmb,
            &mut md2_pwma,
            &mut md2_pwmb,
        );
        delay_seconds(2);

        spin_right(
            &mut md1_ain1,
            &mut md1_ain2,
            &mut md1_pwma,
            &mut md1_bin1,
            &mut md1_bin2,
            &mut md1_pwmb,
            &mut md2_ain1,
            &mut md2_ain2,
            &mut md2_pwma,
            &mut md2_bin1,
            &mut md2_bin2,
            &mut md2_pwmb,
        );
        delay_seconds(3);

        all_stop(
            &mut md1_pwma,
            &mut md1_pwmb,
            &mut md2_pwma,
            &mut md2_pwmb,
        );
        delay_seconds(3);
    }
}

fn delay_seconds(seconds: u32) {
    cortex_m::asm::delay(12_000_000 * seconds);
}

fn left_forward(
    md1_ain1: &mut Output<'static>,
    md1_ain2: &mut Output<'static>,
    md1_pwma: &mut Output<'static>,
    md1_bin1: &mut Output<'static>,
    md1_bin2: &mut Output<'static>,
    md1_pwmb: &mut Output<'static>,
) {
    md1_ain1.set_low();
    md1_ain2.set_high();
    md1_pwma.set_high();
    md1_bin1.set_low();
    md1_bin2.set_high();
    md1_pwmb.set_high();
}

fn left_reverse(
    md1_ain1: &mut Output<'static>,
    md1_ain2: &mut Output<'static>,
    md1_pwma: &mut Output<'static>,
    md1_bin1: &mut Output<'static>,
    md1_bin2: &mut Output<'static>,
    md1_pwmb: &mut Output<'static>,
) {
    md1_ain1.set_high();
    md1_ain2.set_low();
    md1_pwma.set_high();
    md1_bin1.set_high();
    md1_bin2.set_low();
    md1_pwmb.set_high();
}

fn right_forward(
    md2_ain1: &mut Output<'static>,
    md2_ain2: &mut Output<'static>,
    md2_pwma: &mut Output<'static>,
    md2_bin1: &mut Output<'static>,
    md2_bin2: &mut Output<'static>,
    md2_pwmb: &mut Output<'static>,
) {
    md2_ain1.set_high();
    md2_ain2.set_low();
    md2_pwma.set_high();
    md2_bin1.set_high();
    md2_bin2.set_low();
    md2_pwmb.set_high();
}

fn right_reverse(
    md2_ain1: &mut Output<'static>,
    md2_ain2: &mut Output<'static>,
    md2_pwma: &mut Output<'static>,
    md2_bin1: &mut Output<'static>,
    md2_bin2: &mut Output<'static>,
    md2_pwmb: &mut Output<'static>,
) {
    md2_ain1.set_low();
    md2_ain2.set_high();
    md2_pwma.set_high();
    md2_bin1.set_low();
    md2_bin2.set_high();
    md2_pwmb.set_high();
}

#[allow(clippy::too_many_arguments)]
fn all_forward(
    md1_ain1: &mut Output<'static>,
    md1_ain2: &mut Output<'static>,
    md1_pwma: &mut Output<'static>,
    md1_bin1: &mut Output<'static>,
    md1_bin2: &mut Output<'static>,
    md1_pwmb: &mut Output<'static>,
    md2_ain1: &mut Output<'static>,
    md2_ain2: &mut Output<'static>,
    md2_pwma: &mut Output<'static>,
    md2_bin1: &mut Output<'static>,
    md2_bin2: &mut Output<'static>,
    md2_pwmb: &mut Output<'static>,
) {
    left_forward(md1_ain1, md1_ain2, md1_pwma, md1_bin1, md1_bin2, md1_pwmb);
    right_forward(md2_ain1, md2_ain2, md2_pwma, md2_bin1, md2_bin2, md2_pwmb);
}

#[allow(clippy::too_many_arguments)]
fn all_reverse(
    md1_ain1: &mut Output<'static>,
    md1_ain2: &mut Output<'static>,
    md1_pwma: &mut Output<'static>,
    md1_bin1: &mut Output<'static>,
    md1_bin2: &mut Output<'static>,
    md1_pwmb: &mut Output<'static>,
    md2_ain1: &mut Output<'static>,
    md2_ain2: &mut Output<'static>,
    md2_pwma: &mut Output<'static>,
    md2_bin1: &mut Output<'static>,
    md2_bin2: &mut Output<'static>,
    md2_pwmb: &mut Output<'static>,
) {
    left_reverse(md1_ain1, md1_ain2, md1_pwma, md1_bin1, md1_bin2, md1_pwmb);
    right_reverse(md2_ain1, md2_ain2, md2_pwma, md2_bin1, md2_bin2, md2_pwmb);
}

#[allow(clippy::too_many_arguments)]
fn spin_left(
    md1_ain1: &mut Output<'static>,
    md1_ain2: &mut Output<'static>,
    md1_pwma: &mut Output<'static>,
    md1_bin1: &mut Output<'static>,
    md1_bin2: &mut Output<'static>,
    md1_pwmb: &mut Output<'static>,
    md2_ain1: &mut Output<'static>,
    md2_ain2: &mut Output<'static>,
    md2_pwma: &mut Output<'static>,
    md2_bin1: &mut Output<'static>,
    md2_bin2: &mut Output<'static>,
    md2_pwmb: &mut Output<'static>,
) {
    left_reverse(md1_ain1, md1_ain2, md1_pwma, md1_bin1, md1_bin2, md1_pwmb);
    right_forward(md2_ain1, md2_ain2, md2_pwma, md2_bin1, md2_bin2, md2_pwmb);
}

#[allow(clippy::too_many_arguments)]
fn spin_right(
    md1_ain1: &mut Output<'static>,
    md1_ain2: &mut Output<'static>,
    md1_pwma: &mut Output<'static>,
    md1_bin1: &mut Output<'static>,
    md1_bin2: &mut Output<'static>,
    md1_pwmb: &mut Output<'static>,
    md2_ain1: &mut Output<'static>,
    md2_ain2: &mut Output<'static>,
    md2_pwma: &mut Output<'static>,
    md2_bin1: &mut Output<'static>,
    md2_bin2: &mut Output<'static>,
    md2_pwmb: &mut Output<'static>,
) {
    left_forward(md1_ain1, md1_ain2, md1_pwma, md1_bin1, md1_bin2, md1_pwmb);
    right_reverse(md2_ain1, md2_ain2, md2_pwma, md2_bin1, md2_bin2, md2_pwmb);
}

fn all_stop(
    md1_pwma: &mut Output<'static>,
    md1_pwmb: &mut Output<'static>,
    md2_pwma: &mut Output<'static>,
    md2_pwmb: &mut Output<'static>,
) {
    md1_pwma.set_low();
    md1_pwmb.set_low();
    md2_pwma.set_low();
    md2_pwmb.set_low();
}
