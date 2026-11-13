use embassy_rp::{
    peripherals::PIO0,
    pio_programs::ws2812::{Grb, PioWs2812},
};
use rover_core::RoverState;
use smart_leds::RGB8;

use crate::local_config::LED_COUNT;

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

    pub async fn render(&mut self, state: RoverState, action: ActionLight, frame: u32) {
        match action {
            ActionLight::Boot => self.boot_pattern(frame),
            ActionLight::Scan => self.scan_pattern(frame),
            ActionLight::Turn => self.fill(rgb(48, 12, 0)),
            ActionLight::Recovery => self.fill(rgb(0, 20, 16)),
            ActionLight::Safe => self.safe_pattern(frame),
            ActionLight::Patrol => self.patrol_pattern(frame),
            ActionLight::Ready => self.fill(rgb(0, 34, 0)),
            ActionLight::UnderAttack => self.under_attack_pattern(frame),
        }

        if matches!(state, RoverState::SafeMode) {
            self.safe_pattern(frame);
        }

        self.ws.write(&self.pixels).await;
    }

    fn boot_pattern(&mut self, frame: u32) {
        self.fill(rgb(0, 0, 3));
        let idx = (frame as usize) % LED_COUNT;
        self.pixels[idx] = rgb(0, 0, 42);
    }

    fn patrol_pattern(&mut self, frame: u32) {
        self.fill(rgb(0, 0, 5));
        let idx = (frame as usize) % LED_COUNT;
        self.pixels[idx] = rgb(0, 28, 36);
    }

    fn scan_pattern(&mut self, frame: u32) {
        self.fill(rgb(6, 4, 0));
        let idx = (frame as usize) % LED_COUNT;
        self.pixels[idx] = rgb(36, 24, 0);
        if idx > 0 {
            self.pixels[idx - 1] = rgb(16, 10, 0);
        }
    }

    fn under_attack_pattern(&mut self, frame: u32) {
        if frame & 0x1 == 0 {
            self.fill(rgb(45, 18, 0));
        } else {
            self.fill(rgb(5, 0, 0));
        }
    }

    fn safe_pattern(&mut self, frame: u32) {
        if frame & 0x1 == 0 {
            self.fill(rgb(44, 0, 0));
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

#[derive(Clone, Copy)]
pub enum ActionLight {
    Boot,
    Ready,
    Patrol,
    Scan,
    Turn,
    UnderAttack,
    Safe,
    Recovery,
}

const fn rgb(r: u8, g: u8, b: u8) -> RGB8 {
    RGB8 { r, g, b }
}
