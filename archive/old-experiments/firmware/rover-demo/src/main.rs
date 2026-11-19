#![no_std]
#![no_main]

mod buzzer;
mod config;
mod display;
mod leds;
mod motors;
mod rp2350_boot;
mod servo;
mod state;
mod ultrasonic;

use buzzer::Buzzer;
use config::*;
use defmt::info;
use display::{OledDisplay, OledI2c, RuntimeView};
use embassy_executor::Spawner;
use embassy_rp::{
    bind_interrupts,
    gpio::{Input, Level, Output, Pull},
    i2c::{self, I2c},
    peripherals::{DMA_CH0, I2C1, PIO0},
    pio::Pio,
    pio_programs::ws2812::{PioWs2812, PioWs2812Program},
    pwm::Pwm,
};
use embassy_time::{Duration, Timer};
use leds::LedController;
use motors::{MotorBank, MotorChannel, MotorId};
use servo::RadarServo;
use state::{
    choose_direction, clearance_label, empty_scan_samples, turn_duration_ms, RoverState, ScanSample,
};
use ultrasonic::HcSr04;
use {defmt_rtt as _, panic_probe as _};

bind_interrupts!(struct Irqs {
    I2C1_IRQ => i2c::InterruptHandler<I2C1>;
    PIO0_IRQ_0 => embassy_rp::pio::InterruptHandler<PIO0>;
    DMA_IRQ_0 => embassy_rp::dma::InterruptHandler<DMA_CH0>;
});

#[embassy_executor::main]
async fn main(_spawner: Spawner) {
    let p = embassy_rp::init(Default::default());
    info!("rover-demo boot");

    // Electrical assumptions for this local demo:
    // - TB6612 VM is on a 5 V motor rail, while logic inputs are 3.3 V from the Pico.
    // - Both TB6612 boards share STBY on GP11.
    // - Front and radar HC-SR04 ECHO signals are already divided down to safe 3.3 V GPIO levels.
    // - Servo and WS2812 are externally powered, with a common ground back to the Pico.

    let i2c: OledI2c = I2c::new_async(p.I2C1, p.PIN_3, p.PIN_2, Irqs, Default::default());
    let display = display::init(i2c).await;

    let front_sensor = HcSr04::new(
        "front",
        Output::new(p.PIN_4, Level::Low),
        Input::new(p.PIN_5, Pull::Down),
    );
    let radar_sensor = HcSr04::new(
        "radar",
        Output::new(p.PIN_6, Level::Low),
        Input::new(p.PIN_7, Pull::Down),
    );

    let servo = RadarServo::new(Pwm::new_output_a(
        p.PWM_SLICE4,
        p.PIN_8,
        servo::servo_pwm_config(),
    ));
    let buzzer = Buzzer::new(Output::new(p.PIN_10, Level::Low));

    let left_front = MotorChannel::new(
        Output::new(p.PIN_12, Level::Low),
        Output::new(p.PIN_13, Level::Low),
        Pwm::new_output_a(p.PWM_SLICE7, p.PIN_14, motors::pwm_motor_config()),
        MD1_A_INVERTED,
    );
    let left_rear = MotorChannel::new(
        Output::new(p.PIN_15, Level::Low),
        Output::new(p.PIN_16, Level::Low),
        Pwm::new_output_b(p.PWM_SLICE0, p.PIN_17, motors::pwm_motor_config()),
        MD1_B_INVERTED,
    );
    let right_front = MotorChannel::new(
        Output::new(p.PIN_18, Level::Low),
        Output::new(p.PIN_19, Level::Low),
        Pwm::new_output_a(p.PWM_SLICE2, p.PIN_20, motors::pwm_motor_config()),
        MD2_A_INVERTED,
    );
    let right_rear = MotorChannel::new(
        Output::new(p.PIN_21, Level::Low),
        Output::new(p.PIN_22, Level::Low),
        Pwm::new_output_a(p.PWM_SLICE6, p.PIN_28, motors::pwm_motor_config()),
        MD2_B_INVERTED,
    );
    let motors = MotorBank::new(
        Output::new(p.PIN_11, Level::Low),
        left_front,
        left_rear,
        right_front,
        right_rear,
    );

    let mut pio = Pio::new(p.PIO0, Irqs);
    let led_program = PioWs2812Program::new(&mut pio.common);
    let led_driver: PioWs2812<'static, PIO0, 0, LED_COUNT, embassy_rp::pio_programs::ws2812::Grb> =
        PioWs2812::new(
            &mut pio.common,
            pio.sm0,
            p.DMA_CH0,
            Irqs,
            p.PIN_9,
            &led_program,
        );
    let leds = LedController::new(led_driver);

    let mut rover = RoverDemo {
        display,
        motors,
        front_sensor,
        radar_sensor,
        servo,
        leds,
        buzzer,
        state: RoverState::Boot,
        last_front_distance: None,
        last_radar_angle: 0,
        last_radar_distance: None,
        chosen_turn_angle: 0,
        invalid_front_cycles: 0,
        critical_hits: 0,
        invalid_scan_cycles: 0,
        led_frame: 0,
    };

    rover.run().await;
}

struct RoverDemo {
    display: OledDisplay,
    motors: MotorBank,
    front_sensor: HcSr04,
    radar_sensor: HcSr04,
    servo: RadarServo,
    leds: LedController,
    buzzer: Buzzer,
    state: RoverState,
    last_front_distance: Option<u16>,
    last_radar_angle: i16,
    last_radar_distance: Option<u16>,
    chosen_turn_angle: i16,
    invalid_front_cycles: u8,
    critical_hits: u8,
    invalid_scan_cycles: u8,
    led_frame: u32,
}

enum ScanOutcome {
    Decision(state::DirectionDecision),
    NoPath,
    Unusable,
}

impl RoverDemo {
    async fn run(&mut self) -> ! {
        loop {
            match self.state {
                RoverState::Boot => self.boot_sequence().await,
                RoverState::Ready => self.ready_state().await,
                RoverState::Patrol => self.patrol_step().await,
                RoverState::Scan => self.scan_step().await,
                RoverState::Turn => self.turn_step().await,
                RoverState::Safe => self.safe_step().await,
            }
        }
    }

    async fn boot_sequence(&mut self) {
        self.motors.enable();
        self.motors.stop_all();
        self.servo.center();

        for step in 0..BOOT_ANIMATION_STEPS {
            self.leds
                .render_state(RoverState::Boot, self.led_frame)
                .await;
            self.led_frame = self.led_frame.wrapping_add(1);

            let (motors_status, sensors_status, ui_status, footer) = match step {
                0..=2 => ("INIT", "INIT", "INIT", "POWER"),
                3..=5 => ("READY", "INIT", "INIT", "MOTORS"),
                6..=7 => ("READY", "READY", "INIT", "SENSORS"),
                _ => ("READY", "READY", "READY", "READY"),
            };

            let _ = display::render_boot(
                &mut self.display,
                "BOOT",
                motors_status,
                sensors_status,
                ui_status,
                footer,
            )
            .await;

            Timer::after(Duration::from_millis(BOOT_ANIMATION_MS)).await;
        }

        self.buzzer.beep_short().await;
        self.motor_self_test().await;
        self.servo.center();
        Timer::after(Duration::from_millis(200)).await;

        let _ = display::render_boot(
            &mut self.display,
            "READY",
            "READY",
            "READY",
            "READY",
            "READY",
        )
        .await;
        self.state = RoverState::Ready;
    }

    async fn motor_self_test(&mut self) {
        let steps = [
            ("LF FWD", MotorId::LeftFront),
            ("LR FWD", MotorId::LeftRear),
            ("RF FWD", MotorId::RightFront),
            ("RR FWD", MotorId::RightRear),
        ];

        for (label, motor) in steps {
            self.leds
                .render_state(RoverState::Boot, self.led_frame)
                .await;
            self.led_frame = self.led_frame.wrapping_add(1);
            let _ = display::render_boot(&mut self.display, "TEST", "RUN", "READY", "READY", label)
                .await;
            self.motors.run_single_forward(motor, SELF_TEST_SINGLE_DUTY);
            Timer::after(Duration::from_millis(SELF_TEST_SINGLE_MS)).await;
            self.motors.stop_all();
            Timer::after(Duration::from_millis(SELF_TEST_PAUSE_MS)).await;
        }

        let _ =
            display::render_boot(&mut self.display, "TEST", "ALL", "READY", "READY", "FWD").await;
        self.motors.forward_all(SELF_TEST_DRIVE_DUTY);
        Timer::after(Duration::from_millis(SELF_TEST_DRIVE_MS)).await;
        self.motors.stop_all();
        Timer::after(Duration::from_millis(SELF_TEST_PAUSE_MS)).await;

        let _ =
            display::render_boot(&mut self.display, "TEST", "ALL", "READY", "READY", "REV").await;
        self.motors.reverse_all(SELF_TEST_DRIVE_DUTY);
        Timer::after(Duration::from_millis(SELF_TEST_DRIVE_MS)).await;
        self.motors.stop_all();
        Timer::after(Duration::from_millis(SELF_TEST_PAUSE_MS)).await;
    }

    async fn ready_state(&mut self) {
        self.leds
            .render_state(RoverState::Ready, self.led_frame)
            .await;
        self.led_frame = self.led_frame.wrapping_add(1);
        self.render_runtime("READY", "CLEAR").await;
        Timer::after(Duration::from_millis(READY_PAUSE_MS)).await;
        self.state = RoverState::Patrol;
    }

    async fn patrol_step(&mut self) {
        self.leds
            .render_state(RoverState::Patrol, self.led_frame)
            .await;
        self.led_frame = self.led_frame.wrapping_add(1);

        self.last_front_distance = self.front_sensor.read_min_of(FRONT_RETRY_COUNT).await;

        let Some(front_cm) = self.last_front_distance else {
            self.invalid_front_cycles = self.invalid_front_cycles.saturating_add(1);
            self.motors.stop_all();
            self.render_runtime("PATROL", "NO ECHO").await;
            if self.invalid_front_cycles >= 3 {
                self.state = RoverState::Safe;
            } else {
                Timer::after(Duration::from_millis(PATROL_PAUSE_MS)).await;
            }
            return;
        };

        self.invalid_front_cycles = 0;

        if front_cm <= CRITICAL_THRESHOLD_CM {
            self.critical_hits = self.critical_hits.saturating_add(1);
            if self.critical_hits >= SAFE_CRITICAL_HITS {
                self.motors.stop_all();
                self.state = RoverState::Safe;
                return;
            }
        } else {
            self.critical_hits = 0;
        }

        if front_cm < STOP_THRESHOLD_CM {
            self.motors.stop_all();
            self.render_runtime("SCAN", "CLOSE").await;
            self.buzzer.beep_warning().await;
            if self.back_off_from_front(front_cm).await {
                self.state = RoverState::Scan;
            } else {
                self.state = RoverState::Safe;
            }
            return;
        }

        if front_cm > CLEAR_THRESHOLD_CM {
            self.render_runtime("PATROL", "CLEAR").await;
            if self.drive_forward_guarded().await {
                Timer::after(Duration::from_millis(PATROL_PAUSE_MS)).await;
            } else {
                self.render_runtime("SCAN", "CLOSE").await;
                self.buzzer.beep_warning().await;
                if self
                    .back_off_from_front(self.last_front_distance.unwrap_or(STOP_THRESHOLD_CM))
                    .await
                {
                    self.state = RoverState::Scan;
                } else {
                    self.state = RoverState::Safe;
                }
            }
            return;
        }

        self.motors.stop_all();
        self.render_runtime("SCAN", "CLOSE").await;
        Timer::after(Duration::from_millis(PATROL_PAUSE_MS)).await;
        self.state = RoverState::Scan;
    }

    async fn scan_step(&mut self) {
        self.motors.stop_all();

        self.last_front_distance = self.front_sensor.read_min_of(FRONT_RETRY_COUNT).await;

        if let Some(front_cm) = self.last_front_distance {
            if front_cm < STOP_THRESHOLD_CM {
                if !self.back_off_from_front(front_cm).await {
                    self.state = RoverState::Safe;
                    return;
                }
                self.last_front_distance = self.front_sensor.read_min_of(FRONT_RETRY_COUNT).await;
            }
        }

        match self.perform_scan(self.last_front_distance).await {
            ScanOutcome::Decision(decision) => {
                self.invalid_scan_cycles = 0;

                if decision.target_angle_deg == 0 {
                    self.state = RoverState::Patrol;
                } else {
                    self.chosen_turn_angle = decision.target_angle_deg;
                    self.state = RoverState::Turn;
                }
            }
            ScanOutcome::NoPath => {
                self.invalid_scan_cycles = self.invalid_scan_cycles.saturating_add(1);
                self.render_runtime("SCAN", "NO PATH").await;
                if self.invalid_scan_cycles < SAFE_INVALID_SCAN_LIMIT {
                    let front_cm = self.last_front_distance.unwrap_or(STOP_THRESHOLD_CM);
                    if self.back_off_from_front(front_cm).await {
                        self.state = RoverState::Scan;
                    } else {
                        self.state = RoverState::Safe;
                    }
                } else {
                    self.state = RoverState::Safe;
                }
            }
            ScanOutcome::Unusable => {
                self.invalid_scan_cycles = self.invalid_scan_cycles.saturating_add(1);
                if self.invalid_scan_cycles >= SAFE_INVALID_SCAN_LIMIT {
                    self.state = RoverState::Safe;
                } else {
                    self.render_runtime("SCAN", "RETRY").await;
                    Timer::after(Duration::from_millis(TURN_SETTLE_MS)).await;
                    self.state = RoverState::Scan;
                }
            }
        }
    }

    async fn perform_scan(&mut self, front_override: Option<u16>) -> ScanOutcome {
        for attempt in 0..SCAN_RETRY_COUNT {
            let mut samples: [ScanSample; SCAN_ANGLES_DEG.len()] = empty_scan_samples();
            let mut valid_samples = 0usize;

            for (idx, angle_deg) in SCAN_ANGLES_DEG.iter().enumerate() {
                self.leds
                    .render_state(RoverState::Scan, self.led_frame)
                    .await;
                self.led_frame = self.led_frame.wrapping_add(1);

                self.servo.move_to_angle(*angle_deg).await;
                Timer::after(Duration::from_millis(SCAN_SETTLE_MS)).await;

                let radar_distance = self.radar_sensor.read_min_of(RADAR_RETRY_COUNT).await;
                let distance = if *angle_deg == 0 {
                    merge_center_clearance(front_override, radar_distance)
                } else {
                    radar_distance
                };
                if distance.is_some() {
                    valid_samples += 1;
                }
                self.last_radar_angle = *angle_deg;
                self.last_radar_distance = distance;
                samples[idx].angle_deg = *angle_deg;
                samples[idx].distance_cm = distance;

                let footer = clearance_label(distance);
                self.render_runtime("SCAN", footer).await;
            }

            if let Some(choice) = choose_direction(&samples) {
                return ScanOutcome::Decision(choice);
            }

            if valid_samples >= 3 {
                return ScanOutcome::NoPath;
            }

            let footer = if attempt + 1 < SCAN_RETRY_COUNT {
                "RETRY"
            } else {
                "NO PATH"
            };
            self.render_runtime("SCAN", footer).await;
            Timer::after(Duration::from_millis(TURN_SETTLE_MS)).await;
        }

        ScanOutcome::Unusable
    }

    async fn turn_step(&mut self) {
        self.leds
            .render_state(RoverState::Turn, self.led_frame)
            .await;
        self.led_frame = self.led_frame.wrapping_add(1);
        self.render_runtime("TURN", "TURN").await;

        self.last_front_distance = self.front_sensor.read_min_of(FRONT_RETRY_COUNT).await;
        if let Some(front_cm) = self.last_front_distance {
            if front_cm < STOP_THRESHOLD_CM {
                if !self.back_off_from_front(front_cm).await {
                    self.state = RoverState::Safe;
                    return;
                }
            }
        }

        if self.turn_guarded(self.chosen_turn_angle).await {
            self.servo.center();
            self.last_radar_angle = 0;
            self.state = RoverState::Patrol;
        } else {
            self.state = RoverState::Scan;
        }
    }

    async fn safe_step(&mut self) {
        self.motors.stop_all();
        self.servo.center();
        self.render_runtime("SAFE", "STOP").await;
        self.buzzer.beep_safe_mode_tick().await;

        let ticks = SAFE_RETRY_DELAY_MS / 100;
        for _ in 0..ticks {
            self.leds
                .render_state(RoverState::Safe, self.led_frame)
                .await;
            self.led_frame = self.led_frame.wrapping_add(1);
            Timer::after(Duration::from_millis(100)).await;
        }

        let front = self.front_sensor.read_min_of(FRONT_RETRY_COUNT).await;
        self.last_front_distance = front;

        if matches!(front, Some(cm) if cm > CLEAR_THRESHOLD_CM) {
            self.invalid_front_cycles = 0;
            self.critical_hits = 0;
            self.invalid_scan_cycles = 0;
            self.last_radar_angle = 0;
            self.last_radar_distance = None;
            self.state = RoverState::Ready;
        } else if let Some(cm) = front {
            if self.back_off_from_front(cm).await {
                self.invalid_front_cycles = 0;
                self.critical_hits = 0;
                self.state = RoverState::Scan;
            }
        }
    }

    async fn render_runtime(&mut self, action: &'static str, footer: &'static str) {
        let view = RuntimeView {
            state: self.state,
            front_distance_cm: self.last_front_distance,
            radar_angle_deg: self.last_radar_angle,
            radar_distance_cm: self.last_radar_distance,
            action,
            footer,
        };
        let _ = display::render_runtime(&mut self.display, &view).await;
    }

    async fn back_off_from_front(&mut self, front_cm: u16) -> bool {
        let max_ms = if front_cm <= CRITICAL_THRESHOLD_CM {
            CRITICAL_BACKOFF_MAX_MS
        } else {
            BACKOFF_MAX_MS
        };
        let mut elapsed_ms = 0;
        let mut latest = Some(front_cm);

        while elapsed_ms < max_ms {
            if matches!(latest, Some(cm) if cm >= BACKOFF_TARGET_CM) {
                return true;
            }

            self.render_runtime("BACK", "REVERSE").await;
            self.motors.reverse_all(BACKOFF_DUTY);
            Timer::after(Duration::from_millis(BACKOFF_STEP_MS)).await;
            self.motors.stop_all();
            elapsed_ms += BACKOFF_STEP_MS;

            Timer::after(Duration::from_millis(PATROL_MEASURE_SETTLE_MS)).await;
            latest = self.front_sensor.read_min_of(1).await;
            self.last_front_distance = latest;

            if latest.is_none() {
                break;
            }
        }

        matches!(latest, Some(cm) if cm > STOP_THRESHOLD_CM)
    }

    async fn drive_forward_guarded(&mut self) -> bool {
        let mut remaining_ms = PATROL_PULSE_MS;

        while remaining_ms > 0 {
            let before = self.front_sensor.read_min_of(1).await;
            self.last_front_distance = before;
            if !matches!(before, Some(cm) if cm > CLEAR_THRESHOLD_CM) {
                self.motors.stop_all();
                return false;
            }

            let step_ms = remaining_ms.min(PATROL_GUARD_STEP_MS);
            self.motors.forward_all(PATROL_DUTY);
            Timer::after(Duration::from_millis(step_ms)).await;
            self.motors.stop_all();
            remaining_ms -= step_ms;

            Timer::after(Duration::from_millis(PATROL_MEASURE_SETTLE_MS)).await;
            let front = self.front_sensor.read_min_of(1).await;
            self.last_front_distance = front;
            if matches!(front, Some(cm) if cm < STOP_THRESHOLD_CM) {
                return false;
            }
        }

        self.motors.stop_all();
        true
    }

    async fn turn_guarded(&mut self, angle: i16) -> bool {
        let mut remaining_ms = turn_duration_ms(angle);

        while remaining_ms > 0 {
            let step_ms = remaining_ms.min(TURN_GUARD_STEP_MS);

            if angle < 0 {
                self.motors.turn_left_in_place(TURN_DUTY);
            } else {
                self.motors.turn_right_in_place(TURN_DUTY);
            }

            Timer::after(Duration::from_millis(step_ms)).await;
            self.motors.stop_all();
            remaining_ms -= step_ms;

            Timer::after(Duration::from_millis(PATROL_MEASURE_SETTLE_MS)).await;
            let front = self.front_sensor.read_min_of(1).await;
            self.last_front_distance = front;

            if let Some(cm) = front {
                if cm < STOP_THRESHOLD_CM {
                    let _ = self.back_off_from_front(cm).await;
                    return false;
                }
            }
        }

        Timer::after(Duration::from_millis(TURN_SETTLE_MS)).await;
        true
    }
}

fn merge_center_clearance(front_distance: Option<u16>, radar_distance: Option<u16>) -> Option<u16> {
    match (front_distance, radar_distance) {
        (Some(front), Some(radar)) => Some(front.min(radar)),
        (Some(front), None) => Some(front),
        (None, Some(radar)) => Some(radar),
        (None, None) => None,
    }
}
