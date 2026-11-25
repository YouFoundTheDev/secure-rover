#![no_std]
#![no_main]

use cortex_m_rt::entry;
use embassy_rp::{
    block::{item_image_type_exe, item_vector_table, Architecture, Block, Security},
    i2c::{Config as I2cConfig, I2c},
};
use {defmt_rtt as _, panic_probe as _};

#[link_section = ".start_block"]
#[used]
static IMAGE_DEF: Block<3> = Block::new([
    item_image_type_exe(Security::Secure, Architecture::Arm),
    item_vector_table(0x1000_0100)[0],
    item_vector_table(0x1000_0100)[1],
]);

const WIDTH: usize = 128;
const HEIGHT_PAGES: usize = 8;
const BUFFER_LEN: usize = WIDTH * HEIGHT_PAGES;

#[entry]
fn main() -> ! {
    let p = embassy_rp::init(Default::default());
    let mut i2c = I2c::new_blocking(p.I2C1, p.PIN_3, p.PIN_2, I2cConfig::default());
    let mut frame = [0u8; BUFFER_LEN];
    let mut tick: u32 = 0;

    init_ssd1306(&mut i2c, 0x3c);
    init_ssd1306(&mut i2c, 0x3d);

    loop {
        frame.fill(0);

        draw_text(&mut frame, 0, 0, "SECURE ROVER");
        draw_text(&mut frame, 0, 10, "STATE: READY");
        draw_text(&mut frame, 0, 20, "MODE : PATROL");
        draw_text(&mut frame, 0, 30, "LINK : OK");
        draw_text(&mut frame, 0, 40, "EW   : SIM");

        if (tick / 4) % 2 == 0 {
            draw_text(&mut frame, 0, 54, "MOTORS ARMED");
        } else {
            draw_text(&mut frame, 0, 54, "OLED GP2/GP3");
        }

        flush_frame(&mut i2c, 0x3c, &frame);
        flush_frame(&mut i2c, 0x3d, &frame);

        tick = tick.wrapping_add(1);
        cortex_m::asm::delay(24_000_000);
    }
}

fn init_ssd1306<T>(i2c: &mut I2c<'_, T, embassy_rp::i2c::Blocking>, address: u8)
where
    T: embassy_rp::i2c::Instance,
{
    let cmds = [
        0xAE, 0xD5, 0x80, 0xA8, 0x3F, 0xD3, 0x00, 0x40, 0x8D, 0x14, 0x20, 0x00, 0xA1, 0xC8,
        0xDA, 0x12, 0x81, 0xCF, 0xD9, 0xF1, 0xDB, 0x40, 0xA4, 0xA6, 0xAF,
    ];

    for cmd in cmds {
        command(i2c, address, cmd);
    }
}

fn flush_frame<T>(i2c: &mut I2c<'_, T, embassy_rp::i2c::Blocking>, address: u8, frame: &[u8; BUFFER_LEN])
where
    T: embassy_rp::i2c::Instance,
{
    for page in 0..HEIGHT_PAGES {
        command(i2c, address, 0xB0 + page as u8);
        command(i2c, address, 0x00);
        command(i2c, address, 0x10);

        let row = &frame[(page * WIDTH)..((page + 1) * WIDTH)];
        for chunk in row.chunks(16) {
            let mut bytes = [0u8; 17];
            bytes[0] = 0x40;
            let mut i = 0;
            while i < chunk.len() {
                bytes[i + 1] = chunk[i];
                i += 1;
            }
            let _ = i2c.blocking_write(address, &bytes[..chunk.len() + 1]);
        }
    }
}

fn command<T>(i2c: &mut I2c<'_, T, embassy_rp::i2c::Blocking>, address: u8, cmd: u8)
where
    T: embassy_rp::i2c::Instance,
{
    let _ = i2c.blocking_write(address, &[0x00, cmd]);
}

fn draw_text(frame: &mut [u8; BUFFER_LEN], mut x: usize, y: usize, text: &str) {
    for byte in text.bytes() {
        draw_char(frame, x, y, byte);
        x += 6;
    }
}

fn draw_char(frame: &mut [u8; BUFFER_LEN], x: usize, y: usize, ch: u8) {
    let glyph = glyph(ch);
    let mut col = 0;
    while col < 5 {
        let bits = glyph[col];
        let mut row = 0;
        while row < 7 {
            if ((bits >> row) & 1) != 0 {
                set_pixel(frame, x + col, y + row);
            }
            row += 1;
        }
        col += 1;
    }
}

fn set_pixel(frame: &mut [u8; BUFFER_LEN], x: usize, y: usize) {
    if x >= WIDTH || y >= 64 {
        return;
    }
    let page = y / 8;
    let bit = y % 8;
    frame[page * WIDTH + x] |= 1 << bit;
}

fn glyph(ch: u8) -> [u8; 5] {
    match ch {
        b' ' => [0x00, 0x00, 0x00, 0x00, 0x00],
        b':' => [0x00, 0x36, 0x36, 0x00, 0x00],
        b'/' => [0x20, 0x10, 0x08, 0x04, 0x02],
        b'0' => [0x3E, 0x51, 0x49, 0x45, 0x3E],
        b'1' => [0x00, 0x42, 0x7F, 0x40, 0x00],
        b'2' => [0x42, 0x61, 0x51, 0x49, 0x46],
        b'3' => [0x21, 0x41, 0x45, 0x4B, 0x31],
        b'A' => [0x7E, 0x11, 0x11, 0x11, 0x7E],
        b'C' => [0x3E, 0x41, 0x41, 0x41, 0x22],
        b'D' => [0x7F, 0x41, 0x41, 0x22, 0x1C],
        b'E' => [0x7F, 0x49, 0x49, 0x49, 0x41],
        b'F' => [0x7F, 0x09, 0x09, 0x09, 0x01],
        b'G' => [0x3E, 0x41, 0x49, 0x49, 0x7A],
        b'I' => [0x00, 0x41, 0x7F, 0x41, 0x00],
        b'K' => [0x7F, 0x08, 0x14, 0x22, 0x41],
        b'L' => [0x7F, 0x40, 0x40, 0x40, 0x40],
        b'M' => [0x7F, 0x02, 0x0C, 0x02, 0x7F],
        b'N' => [0x7F, 0x04, 0x08, 0x10, 0x7F],
        b'O' => [0x3E, 0x41, 0x41, 0x41, 0x3E],
        b'P' => [0x7F, 0x09, 0x09, 0x09, 0x06],
        b'R' => [0x7F, 0x09, 0x19, 0x29, 0x46],
        b'S' => [0x46, 0x49, 0x49, 0x49, 0x31],
        b'T' => [0x01, 0x01, 0x7F, 0x01, 0x01],
        b'U' => [0x3F, 0x40, 0x40, 0x40, 0x3F],
        b'V' => [0x1F, 0x20, 0x40, 0x20, 0x1F],
        b'W' => [0x7F, 0x20, 0x18, 0x20, 0x7F],
        b'Y' => [0x07, 0x08, 0x70, 0x08, 0x07],
        _ => [0x7F, 0x41, 0x5D, 0x41, 0x7F],
    }
}
