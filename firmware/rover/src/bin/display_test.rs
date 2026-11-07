#![no_std]
#![no_main]

#[path = "../rp2350_boot.rs"]
mod rp2350_boot;

use defmt::info;
use embassy_executor::Spawner;
use embassy_rp::{
    bind_interrupts,
    i2c::{self, I2c},
    peripherals::I2C1,
};
use embassy_time::{Duration, Timer};
use embedded_graphics::{
    mono_font::{ascii::FONT_6X10, MonoTextStyleBuilder},
    pixelcolor::BinaryColor,
    prelude::*,
    text::{Baseline, Text},
};
use ssd1306::{prelude::*, I2CDisplayInterface, Ssd1306Async};
use {defmt_rtt as _, panic_probe as _};

bind_interrupts!(struct Irqs {
    I2C1_IRQ => i2c::InterruptHandler<I2C1>;
});

#[embassy_executor::main]
async fn main(_spawner: Spawner) {
    let p = embassy_rp::init(Default::default());
    info!("display_test boot");

    let mut i2c = I2c::new_async(p.I2C1, p.PIN_3, p.PIN_2, Irqs, Default::default());
    let oled_addr = probe_oled_address(&mut i2c).await.unwrap_or(0x3C);
    info!("oled addr={=u8:x}", oled_addr);
    let interface = I2CDisplayInterface::new_custom_address(i2c, oled_addr);
    let mut display = Ssd1306Async::new(interface, DisplaySize128x64, DisplayRotation::Rotate0)
        .into_buffered_graphics_mode();

    let _ = display.init().await;

    let style = MonoTextStyleBuilder::new()
        .font(&FONT_6X10)
        .text_color(BinaryColor::On)
        .build();

    display.clear_buffer();
    let _ = Text::with_baseline("DISPLAY TEST", Point::new(0, 0), style, Baseline::Top)
        .draw(&mut display);
    let _ =
        Text::with_baseline("PICO 2 W", Point::new(0, 16), style, Baseline::Top).draw(&mut display);
    let _ = Text::with_baseline("GP2 SDA GP3 SCL", Point::new(0, 32), style, Baseline::Top)
        .draw(&mut display);
    let _ =
        Text::with_baseline("BOOT OK", Point::new(0, 48), style, Baseline::Top).draw(&mut display);
    let _ = display.flush().await;

    loop {
        Timer::after(Duration::from_secs(60)).await;
    }
}

async fn probe_oled_address(i2c: &mut I2c<'static, I2C1, i2c::Async>) -> Option<u8> {
    for addr in [0x3C_u8, 0x3D_u8] {
        if i2c.write_async(addr, [0x00, 0xAE]).await.is_ok() {
            return Some(addr);
        }
    }
    None
}
