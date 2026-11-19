use embassy_rp::{
    peripherals::PIO0,
    pio_programs::ws2812::{Grb, PioWs2812},
};
use smart_leds::RGB8;

use crate::{config::LED_COUNT, state::RoverState};

pub struct LedController {
    ws: PioWs2812<'static, PIO0, 0, LED_COUNT, Grb>,
    pixels: [RGB8; LED_COUNT],
}

impl LedController {
    pub fn new(ws: PioWs2812<'static, PIO0, 0, LED_COUNT, Grb>) -> Self {
        Self {
            ws,
            pixels: [rgb(0, 0, 0); LED_COUNT],
        }
    }

    pub async fn render_state(&mut self, state: RoverState, frame: u32) {
        match state {
            RoverState::Boot => self.boot_pattern(frame),
            RoverState::Ready => self.fill(rgb(0, 32, 0)),
            RoverState::Patrol => self.patrol_pattern(frame),
            RoverState::Scan => self.scan_pattern(frame),
            RoverState::Turn => self.fill(rgb(40, 10, 0)),
            RoverState::Safe => self.safe_pattern(frame),
        }
        self.ws.write(&self.pixels).await;
    }

    fn boot_pattern(&mut self, frame: u32) {
        self.fill(rgb(0, 0, 2));
        let idx = (frame as usize) % LED_COUNT;
        self.pixels[idx] = rgb(0, 0, 36);
    }

    fn patrol_pattern(&mut self, frame: u32) {
        self.fill(rgb(0, 0, 4));
        let idx = (frame as usize) % LED_COUNT;
        self.pixels[idx] = rgb(0, 24, 32);
    }

    fn scan_pattern(&mut self, frame: u32) {
        self.fill(rgb(6, 4, 0));
        let idx = (frame as usize) % LED_COUNT;
        self.pixels[idx] = rgb(32, 20, 0);
        if idx > 0 {
            self.pixels[idx - 1] = rgb(14, 10, 0);
        }
    }

    fn safe_pattern(&mut self, frame: u32) {
        if frame & 0x1 == 0 {
            self.fill(rgb(40, 0, 0));
        } else {
            self.fill(rgb(0, 0, 0));
        }
    }

    fn fill(&mut self, color: RGB8) {
        for pixel in &mut self.pixels {
            *pixel = color;
        }
    }
}

const fn rgb(r: u8, g: u8, b: u8) -> RGB8 {
    RGB8 { r, g, b }
}
