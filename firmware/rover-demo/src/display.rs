use core::fmt::Write;

use display_interface_i2c::I2CInterface;
use embassy_rp::{
    i2c::{self, I2c},
    peripherals::I2C1,
};
use embedded_graphics::{
    mono_font::{ascii::FONT_5X8, MonoTextStyle, MonoTextStyleBuilder},
    pixelcolor::BinaryColor,
    prelude::*,
    text::{Baseline, Text},
};
use heapless::String;
use ssd1306::{mode, prelude::*, I2CDisplayInterface, Ssd1306Async};

use crate::{config::OLED_I2C_ADDRESS, state::RoverState};

pub type OledI2c = I2c<'static, I2C1, i2c::Async>;
type OledInterface = I2CInterface<OledI2c>;
pub type OledDisplay = Ssd1306Async<
    OledInterface,
    DisplaySize128x64,
    mode::BufferedGraphicsModeAsync<DisplaySize128x64>,
>;

pub struct RuntimeView<'a> {
    pub state: RoverState,
    pub front_distance_cm: Option<u16>,
    pub radar_angle_deg: i16,
    pub radar_distance_cm: Option<u16>,
    pub action: &'a str,
    pub footer: &'a str,
}

pub async fn init(i2c: OledI2c) -> OledDisplay {
    let interface = I2CDisplayInterface::new_custom_address(i2c, OLED_I2C_ADDRESS);
    let mut display = Ssd1306Async::new(interface, DisplaySize128x64, DisplayRotation::Rotate0)
        .into_buffered_graphics_mode();
    let _ = display.init().await;
    display.clear_buffer();
    let _ = display.flush().await;
    display
}

pub async fn render_boot(
    display: &mut OledDisplay,
    state: &str,
    motors_status: &str,
    sensors_status: &str,
    ui_status: &str,
    footer: &str,
) -> Result<(), ()> {
    let style = text_style();
    let mut line: String<32> = String::new();

    display.clear_buffer();
    draw_line(display, style, 0, "SECURE ROVER")?;
    draw_line(display, style, 9, "BOOT")?;

    let _ = write!(line, "STATE  {state}");
    draw_line(display, style, 18, &line)?;

    line.clear();
    let _ = write!(line, "MOTORS {motors_status}");
    draw_line(display, style, 27, &line)?;

    line.clear();
    let _ = write!(line, "SENSR  {sensors_status}");
    draw_line(display, style, 36, &line)?;

    line.clear();
    let _ = write!(line, "UI     {ui_status}");
    draw_line(display, style, 45, &line)?;

    draw_line(display, style, 54, footer)?;
    display.flush().await.map_err(|_| ())
}

pub async fn render_runtime(display: &mut OledDisplay, view: &RuntimeView<'_>) -> Result<(), ()> {
    let style = text_style();
    let mut line: String<32> = String::new();

    display.clear_buffer();
    draw_line(display, style, 0, "SECURE ROVER")?;

    let _ = write!(line, "STATE  {}", view.state.label());
    draw_line(display, style, 9, &line)?;

    line.clear();
    match view.front_distance_cm {
        Some(cm) => {
            let _ = write!(line, "FRONT  {:03} cm", cm);
        }
        None => {
            let _ = write!(line, "FRONT  --- cm");
        }
    }
    draw_line(display, style, 18, &line)?;

    line.clear();
    match view.radar_distance_cm {
        Some(cm) => {
            let _ = write!(line, "RADAR  {:+03} {:03}", view.radar_angle_deg, cm);
        }
        None => {
            let _ = write!(line, "RADAR  {:+03} ---", view.radar_angle_deg);
        }
    }
    draw_line(display, style, 27, &line)?;

    line.clear();
    let _ = write!(line, "ACTION {}", view.action);
    draw_line(display, style, 36, &line)?;

    line.clear();
    let _ = write!(line, "LABEL  {}", view.footer);
    draw_line(display, style, 45, &line)?;

    display.flush().await.map_err(|_| ())
}

fn text_style() -> MonoTextStyle<'static, BinaryColor> {
    MonoTextStyleBuilder::new()
        .font(&FONT_5X8)
        .text_color(BinaryColor::On)
        .build()
}

fn draw_line(
    display: &mut OledDisplay,
    style: MonoTextStyle<'static, BinaryColor>,
    y: i32,
    text: &str,
) -> Result<(), ()> {
    Text::with_baseline(text, Point::new(0, y), style, Baseline::Top)
        .draw(display)
        .map(|_| ())
        .map_err(|_| ())
}
