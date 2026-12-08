#![no_std]
#![no_main]
#![allow(dead_code)]

mod app;
mod buzzer;
mod display;
mod drivers;
mod leds;
mod local_config;
mod local_nav;
mod rp2350_boot;
mod servo;
mod ultrasonic;
#[cfg(feature = "wifi")]
mod wifi_link;

use app::RoverFirmware;
use buzzer::Buzzer;
use defmt::info;
use display::{OledDisplay, OledI2c, RuntimeView};
use drivers::{DigitalOutput, MotorId, PwmOutput, RoverDrive, Tb6612Motor};
use embassy_executor::Spawner;
use embassy_rp::{
    bind_interrupts,
    gpio::{Input, Level, Output, Pull},
    i2c::{self, I2c},
    peripherals::{DMA_CH0, I2C1, PIO0},
    pio::Pio,
    pio_programs::ws2812::{PioWs2812, PioWs2812Program},
    pwm::{Config as PwmConfig, Pwm, SetDutyCycle},
};
use embassy_time::{Duration, Instant, Timer};
use leds::{ActionLight, LedController};
use local_config::*;
use local_nav::{
    choose_direction, clearance_label, empty_scan_samples, turn_duration_ms, DirectionDecision,
    ScanSample,
};
use rover_core::{LinkReport, Mode, MotorOutput, RoverState, SafetyAction, StatusCode};
#[cfg(feature = "wifi")]
use rover_core::LinkStatus;
#[cfg(feature = "wifi")]
use rover_core::{encode_telemetry_packet, TelemetryFlags, TelemetryPacket, TelemetryPayload};
use servo::RadarServo;
use ultrasonic::HcSr04;
use {defmt_rtt as _, panic_probe as _};

type Motor = Tb6612Motor<GpioOut, GpioOut, MotorPwm>;
type Drive = RoverDrive<GpioOut, Motor, Motor, Motor, Motor>;

bind_interrupts!(struct Irqs {
    I2C1_IRQ => i2c::InterruptHandler<I2C1>;
    PIO0_IRQ_0 => embassy_rp::pio::InterruptHandler<PIO0>;
    #[cfg(feature = "wifi")]
    PIO1_IRQ_0 => embassy_rp::pio::InterruptHandler<embassy_rp::peripherals::PIO1>;
    DMA_IRQ_0 =>
        embassy_rp::dma::InterruptHandler<DMA_CH0>,
        #[cfg(feature = "wifi")]
        embassy_rp::dma::InterruptHandler<embassy_rp::peripherals::DMA_CH1>;
});

struct GpioOut(Output<'static>);

impl DigitalOutput for GpioOut {
    fn set_high(&mut self) {
        self.0.set_high();
    }

    fn set_low(&mut self) {
        self.0.set_low();
    }
}

struct MotorPwm(Pwm<'static>);

impl PwmOutput for MotorPwm {
    fn max_duty(&self) -> u16 {
        self.0.max_duty_cycle()
    }

    fn set_duty(&mut self, duty: u16) {
        let _ = self.0.set_duty_cycle(duty);
    }
}

#[cfg(feature = "wifi")]
struct WifiDeferred {
    spawner: Spawner,
    pio1: embassy_rp::Peri<'static, embassy_rp::peripherals::PIO1>,
    pwr_pin: embassy_rp::Peri<'static, embassy_rp::peripherals::PIN_23>,
    dio_pin: embassy_rp::Peri<'static, embassy_rp::peripherals::PIN_24>,
    cs_pin: embassy_rp::Peri<'static, embassy_rp::peripherals::PIN_25>,
    clk_pin: embassy_rp::Peri<'static, embassy_rp::peripherals::PIN_29>,
    dma: embassy_rp::Peri<'static, embassy_rp::peripherals::DMA_CH1>,
}

#[embassy_executor::main]
async fn main(spawner: Spawner) {
    #[cfg(not(feature = "wifi"))]
    let _ = &spawner;

    let p = embassy_rp::init(Default::default());
    info!("Unit A rover local demo firmware boot");

    #[cfg(feature = "wifi")]
    let wifi = Some(WifiDeferred {
        spawner,
        pio1: p.PIO1,
        pwr_pin: p.PIN_23,
        dio_pin: p.PIN_24,
        cs_pin: p.PIN_25,
        clk_pin: p.PIN_29,
        dma: p.DMA_CH1,
    });
    #[cfg(not(feature = "wifi"))]
    let wifi = ();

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

    let left_front = Tb6612Motor::new_inverted(
        GpioOut(Output::new(p.PIN_12, Level::Low)),
        GpioOut(Output::new(p.PIN_13, Level::Low)),
        MotorPwm(Pwm::new_output_a(
            p.PWM_SLICE7,
            p.PIN_14,
            pwm_motor_config(),
        )),
    );
    let left_rear = Tb6612Motor::new_inverted(
        GpioOut(Output::new(p.PIN_15, Level::Low)),
        GpioOut(Output::new(p.PIN_16, Level::Low)),
        MotorPwm(Pwm::new_output_b(
            p.PWM_SLICE0,
            p.PIN_17,
            pwm_motor_config(),
        )),
    );
    let right_front = Tb6612Motor::new(
        GpioOut(Output::new(p.PIN_18, Level::Low)),
        GpioOut(Output::new(p.PIN_19, Level::Low)),
        MotorPwm(Pwm::new_output_a(
            p.PWM_SLICE2,
            p.PIN_20,
            pwm_motor_config(),
        )),
    );
    let right_rear = Tb6612Motor::new(
        GpioOut(Output::new(p.PIN_21, Level::Low)),
        GpioOut(Output::new(p.PIN_22, Level::Low)),
        MotorPwm(Pwm::new_output_a(
            p.PWM_SLICE6,
            p.PIN_28,
            pwm_motor_config(),
        )),
    );
    let mut drive = RoverDrive::new(
        GpioOut(Output::new(p.PIN_11, Level::Low)),
        left_front,
        right_front,
        left_rear,
        right_rear,
    );
    drive.disable();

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

    let mut rover = LocalRover {
        display,
        drive,
        front_sensor,
        radar_sensor,
        servo,
        leds,
        buzzer,
        command: RoverFirmware::new(),
        state: RoverState::Boot,
        last_front_distance: None,
        last_radar_angle: 0,
        last_radar_distance: None,
        chosen_turn_angle: 0,
        invalid_front_cycles: 0,
        critical_hits: 0,
        invalid_scan_cycles: 0,
        avoidance_failures: 0,
        led_frame: 0,
        last_ready_beep_ms: 0,
        last_warning_beep_ms: 0,
        last_safe_beep_ms: 0,
        patrol_scan_frame: 0,
        blocked_angle: None,
        blocked_until_ms: 0,
        left_blocked_until_ms: 0,
        right_blocked_until_ms: 0,
        commit_until_ms: 0,
        prefer_left_on_tie: true,
        telemetry_sequence: 0,
        last_telemetry_ms: 0,
        #[cfg(feature = "wifi")]
        wifi,
    };

    rover.run().await;
}

struct LocalRover {
    display: OledDisplay,
    drive: Drive,
    front_sensor: HcSr04,
    radar_sensor: HcSr04,
    servo: RadarServo,
    leds: LedController,
    buzzer: Buzzer,
    command: RoverFirmware,
    state: RoverState,
    last_front_distance: Option<u16>,
    last_radar_angle: i16,
    last_radar_distance: Option<u16>,
    chosen_turn_angle: i16,
    invalid_front_cycles: u8,
    critical_hits: u8,
    invalid_scan_cycles: u8,
    avoidance_failures: u8,
    led_frame: u32,
    last_ready_beep_ms: u32,
    last_warning_beep_ms: u32,
    last_safe_beep_ms: u32,
    patrol_scan_frame: u8,
    blocked_angle: Option<i16>,
    blocked_until_ms: u32,
    left_blocked_until_ms: u32,
    right_blocked_until_ms: u32,
    commit_until_ms: u32,
    prefer_left_on_tie: bool,
    telemetry_sequence: u32,
    last_telemetry_ms: u32,
    #[cfg(feature = "wifi")]
    wifi: Option<WifiDeferred>,
}

enum ScanOutcome {
    Decision(DirectionDecision),
    NoPath,
    Unusable,
}

impl LocalRover {
    async fn wait_with_link(&mut self, total_ms: u64) {
        let mut remaining = total_ms;
        while remaining > 0 {
            self.poll_command_link();
            self.publish_telemetry_if_due();

            let slice = remaining.min(50);
            Timer::after(Duration::from_millis(slice)).await;
            remaining -= slice;
        }
    }

    async fn run(&mut self) -> ! {
        loop {
            self.poll_command_link();
            self.publish_telemetry_if_due();

            match self.state {
                RoverState::Boot => self.boot_sequence().await,
                RoverState::Ready => self.ready_step().await,
                RoverState::Manual => self.manual_step().await,
                RoverState::Patrol => self.patrol_step().await,
                RoverState::UnderAttack => self.under_attack_step().await,
                RoverState::SafeMode => self.safe_step().await,
                RoverState::Recovery => self.recovery_step().await,
            }
        }
    }

    async fn boot_sequence(&mut self) {
        self.drive.enable();
        self.drive.stop_all();
        self.servo.center();

        for step in 0..BOOT_ANIMATION_STEPS {
            self.render_leds(ActionLight::Boot).await;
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
            self.wait_with_link(BOOT_ANIMATION_MS).await;
        }

        self.buzzer.boot_chirp().await;
        self.motor_self_test().await;
        self.servo.center();
        self.start_wifi_if_pending();
        self.state = RoverState::Ready;
    }

    fn start_wifi_if_pending(&mut self) {
        #[cfg(feature = "wifi")]
        if let Some(wifi) = self.wifi.take() {
            wifi_link::start(
                &wifi.spawner,
                wifi.pio1,
                wifi.pwr_pin,
                wifi.dio_pin,
                wifi.cs_pin,
                wifi.clk_pin,
                wifi.dma,
            );
        }
    }

    async fn motor_self_test(&mut self) {
        let steps = [
            ("LF FWD", MotorId::LeftFront),
            ("LR FWD", MotorId::LeftRear),
            ("RF FWD", MotorId::RightFront),
            ("RR FWD", MotorId::RightRear),
        ];

        for (label, motor) in steps {
            self.render_leds(ActionLight::Boot).await;
            let _ = display::render_boot(&mut self.display, "TEST", "RUN", "READY", "READY", label)
                .await;
            self.drive.run_single_forward(motor, SELF_TEST_SINGLE_DUTY);
            self.wait_with_link(SELF_TEST_SINGLE_MS).await;
            self.drive.stop_all();
            self.wait_with_link(SELF_TEST_PAUSE_MS).await;
        }

        let _ =
            display::render_boot(&mut self.display, "TEST", "ALL", "READY", "READY", "FWD").await;
        self.drive.forward_all(SELF_TEST_DRIVE_DUTY);
        self.wait_with_link(SELF_TEST_DRIVE_MS).await;
        self.drive.stop_all();
        self.wait_with_link(SELF_TEST_PAUSE_MS).await;

        let _ =
            display::render_boot(&mut self.display, "TEST", "ALL", "READY", "READY", "REV").await;
        self.drive.reverse_all(SELF_TEST_DRIVE_DUTY);
        self.wait_with_link(SELF_TEST_DRIVE_MS).await;
        self.drive.stop_all();
        self.wait_with_link(SELF_TEST_PAUSE_MS).await;
    }

    async fn ready_step(&mut self) {
        self.drive.stop_all();
        self.render_leds(ActionLight::Ready).await;
        self.render_runtime("READY", "CLEAR").await;
        self.ready_audio().await;
        self.wait_with_link(READY_PAUSE_MS).await;

        if self.command.link_active() && self.command.telemetry().mode == Mode::Hold {
            return;
        }

        self.state = RoverState::Patrol;
    }

    async fn manual_step(&mut self) {
        if self.command.link_active() {
            self.sync_command_observations();
            self.drive.apply(self.command.motors());
            self.render_runtime("MANUAL", "REMOTE").await;
            self.wait_with_link(PATROL_GUARD_STEP_MS).await;
            self.drive.stop_all();
            return;
        }

        self.drive.stop_all();
        self.render_runtime("MANUAL", "LOCAL HOLD").await;
        self.wait_with_link(250).await;
        self.state = RoverState::Ready;
    }

    async fn patrol_step(&mut self) {
        self.render_leds(ActionLight::Patrol).await;
        self.last_front_distance = self.front_sensor.read_min_of(FRONT_RETRY_COUNT).await;

        let Some(front_cm) = self.last_front_distance else {
            self.invalid_front_cycles = self.invalid_front_cycles.saturating_add(1);
            self.render_runtime("PATROL", "NO ECHO").await;
            if self.drive_forward_guarded(true).await {
                self.wait_with_link(PATROL_PAUSE_MS).await;
            } else {
                self.drive.stop_all();
                self.obstacle_audio().await;
                self.scan_and_choose().await;
            }
            return;
        };

        self.invalid_front_cycles = 0;

        if front_cm <= CRITICAL_THRESHOLD_CM {
            self.critical_hits = self.critical_hits.saturating_add(1);
            if self.critical_hits >= SAFE_CRITICAL_HITS {
                self.drive.stop_all();
                self.critical_audio().await;
                self.state = RoverState::SafeMode;
                return;
            }
        } else {
            self.critical_hits = 0;
        }

        if front_cm < STOP_THRESHOLD_CM {
            self.drive.stop_all();
            self.note_blocked_direction(0);
            self.render_runtime("SCAN", "CLOSE").await;
            self.obstacle_audio().await;
            if front_cm <= CRITICAL_THRESHOLD_CM && !self.back_off_from_front(front_cm).await {
                self.state = RoverState::SafeMode;
                return;
            }
            self.scan_and_choose().await;
            return;
        }

        let in_commit = now_ms() < self.commit_until_ms;
        if front_cm >= CAUTION_THRESHOLD_CM || in_commit {
            let cautious = front_cm < CLEAR_THRESHOLD_CM || in_commit;
            let footer = if cautious { "CAUTION" } else { "CLEAR" };
            self.render_runtime("PATROL", footer).await;

            if !in_commit && self.should_check_shoulders() {
                if let Some(avoid_angle) = self.check_shoulders().await {
                    self.chosen_turn_angle = avoid_angle;
                    self.turn_step().await;
                    return;
                }
            }

            if self.drive_forward_guarded(cautious).await {
                self.wait_with_link(PATROL_PAUSE_MS).await;
            } else {
                self.drive.stop_all();
                self.note_blocked_direction(0);
                self.obstacle_audio().await;
                if self.last_front_distance.unwrap_or(STOP_THRESHOLD_CM) <= CRITICAL_THRESHOLD_CM
                    && !self
                        .back_off_from_front(self.last_front_distance.unwrap_or(STOP_THRESHOLD_CM))
                        .await
                {
                    self.state = RoverState::SafeMode;
                    return;
                }
                self.scan_and_choose().await;
            }
            return;
        }

        self.drive.stop_all();
        self.render_runtime("SCAN", "NARROW").await;
        self.wait_with_link(PATROL_PAUSE_MS).await;
        self.scan_and_choose().await;
    }

    async fn scan_and_choose(&mut self) {
        self.drive.stop_all();
        self.last_front_distance = self.front_sensor.read_min_of(FRONT_RETRY_COUNT).await;

        if let Some(front_cm) = self.last_front_distance {
            if front_cm <= CRITICAL_THRESHOLD_CM && !self.back_off_from_front(front_cm).await {
                self.state = RoverState::SafeMode;
                return;
            }
        }

        match self.perform_scan().await {
            ScanOutcome::Decision(decision) => {
                self.invalid_scan_cycles = 0;
                self.avoidance_failures = 0;

                if decision.target_angle_deg == 0 {
                    self.servo.center();
                    self.commit_until_ms = now_ms().wrapping_add(TURN_COMMIT_MS);
                    self.state = RoverState::Patrol;
                } else {
                    self.chosen_turn_angle = decision.target_angle_deg;
                    self.turn_step().await;
                }
            }
            ScanOutcome::NoPath | ScanOutcome::Unusable => {
                self.invalid_scan_cycles = self.invalid_scan_cycles.saturating_add(1);
                self.avoidance_failures = self.avoidance_failures.saturating_add(1);

                if self.try_escape_turn().await {
                    return;
                }

                self.unstick_recovery_turn().await;
            }
        }
    }

    async fn perform_scan(&mut self) -> ScanOutcome {
        for _ in 0..SCAN_RETRY_COUNT {
            let mut samples: [ScanSample; SCAN_ANGLES_DEG.len()] = empty_scan_samples();
            let mut valid_samples = 0usize;

            for (idx, angle_deg) in SCAN_ANGLES_DEG.iter().enumerate() {
                let servo_angle = *angle_deg * SERVO_DIRECTION_SIGN;
                self.render_leds(ActionLight::Scan).await;
                self.servo.move_to_angle(servo_angle).await;
                self.wait_with_link(SCAN_SETTLE_MS).await;

                let radar_distance = self.radar_sensor.read_max_of(RADAR_RETRY_COUNT).await;
                let distance = if *angle_deg == 0 {
                    merge_center_clearance(self.last_front_distance, radar_distance)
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
                if matches!(distance, Some(cm) if cm < SIDE_CLEAR_THRESHOLD_CM) {
                    self.note_side_blocked(*angle_deg);
                }
                self.render_runtime("SCAN", clearance_label(distance)).await;
            }

            let blocked_active = now_ms() < self.blocked_until_ms;
            if let Some(choice) = choose_direction(
                &samples,
                self.blocked_angle,
                blocked_active,
                self.prefer_left_on_tie,
                self.left_blocked(),
                self.right_blocked(),
            ) {
                return ScanOutcome::Decision(choice);
            }

            if valid_samples >= 3 {
                return ScanOutcome::NoPath;
            }
        }

        ScanOutcome::Unusable
    }

    async fn turn_step(&mut self) {
        self.render_leds(ActionLight::Turn).await;
        let footer = if self.chosen_turn_angle < 0 {
            "LEFT"
        } else {
            "RIGHT"
        };
        self.render_runtime("TURN", footer).await;

        if self.turn_guarded(self.chosen_turn_angle).await {
            self.prefer_left_on_tie = self.chosen_turn_angle >= 0;
            self.note_blocked_direction(-self.chosen_turn_angle);
            self.commit_until_ms = now_ms().wrapping_add(TURN_COMMIT_MS);
            self.servo.center();
            self.last_radar_angle = 0;
            self.state = RoverState::Recovery;
        } else {
            self.avoidance_failures = self.avoidance_failures.saturating_add(1);
            self.note_side_blocked(self.chosen_turn_angle);
            if self.avoidance_failures >= AVOIDANCE_FAIL_SAFE_LIMIT {
                self.state = RoverState::SafeMode;
            } else {
                self.state = RoverState::Patrol;
            }
        }
    }

    async fn try_escape_turn(&mut self) -> bool {
        if self.avoidance_failures > AVOIDANCE_FAIL_SAFE_LIMIT {
            return false;
        }

        let Some(escape_angle) = self.next_escape_angle(false) else {
            return false;
        };

        self.chosen_turn_angle = escape_angle;
        self.render_leds(ActionLight::Turn).await;
        self.render_runtime(
            "TURN",
            if escape_angle < 0 {
                "LEFT ESC"
            } else {
                "RIGHT ESC"
            },
        )
        .await;

        if self.turn_guarded(escape_angle).await {
            self.note_blocked_direction(-escape_angle);
            self.commit_until_ms = now_ms().wrapping_add(TURN_COMMIT_MS);
            self.servo.center();
            self.last_radar_angle = 0;
            self.state = RoverState::Recovery;
            true
        } else {
            self.note_side_blocked(escape_angle);
            false
        }
    }

    async fn unstick_recovery_turn(&mut self) {
        self.render_runtime("UNSTICK", "REVERSE").await;
        self.drive.reverse_all(BACKOFF_DUTY);
        self.wait_with_link(UNSTICK_REVERSE_MS).await;
        self.drive.stop_all();

        let escape_angle = self
            .next_escape_angle(true)
            .unwrap_or(UNSTICK_TURN_ANGLE_DEG);
        self.chosen_turn_angle = escape_angle;
        self.render_leds(ActionLight::Turn).await;
        self.render_runtime(
            "UNSTICK",
            if escape_angle < 0 {
                "FORCE LEFT"
            } else {
                "FORCE RIGHT"
            },
        )
        .await;

        if self.turn_guarded(escape_angle).await {
            self.note_blocked_direction(-escape_angle);
            self.commit_until_ms = now_ms().wrapping_add(TURN_COMMIT_MS);
            self.servo.center();
            self.state = RoverState::Recovery;
        } else {
            self.render_runtime("SAFE", "STUCK").await;
            self.state = RoverState::SafeMode;
        }
    }

    fn should_check_shoulders(&mut self) -> bool {
        self.patrol_scan_frame = self.patrol_scan_frame.wrapping_add(1);
        self.patrol_scan_frame % SHOULDER_CHECK_PERIOD == 0
    }

    async fn check_shoulders(&mut self) -> Option<i16> {
        self.drive.stop_all();

        self.servo
            .move_to_angle(-SHOULDER_CHECK_ANGLE_DEG * SERVO_DIRECTION_SIGN)
            .await;
        self.wait_with_link(SCAN_SETTLE_MS).await;
        let left = self.radar_sensor.read_max_of(RADAR_RETRY_COUNT).await;

        self.servo
            .move_to_angle(SHOULDER_CHECK_ANGLE_DEG * SERVO_DIRECTION_SIGN)
            .await;
        self.wait_with_link(SCAN_SETTLE_MS).await;
        let right = self.radar_sensor.read_max_of(RADAR_RETRY_COUNT).await;

        self.servo.center();
        self.last_radar_angle = 0;
        self.last_radar_distance = merge_center_clearance(left, right);

        let left_close = matches!(left, Some(cm) if cm < SIDE_CLEAR_THRESHOLD_CM);
        let right_close = matches!(right, Some(cm) if cm < SIDE_CLEAR_THRESHOLD_CM);

        if right_close && !left_close {
            self.note_side_blocked(45);
            self.render_runtime("SIDE", "RIGHT CLOSE").await;
            return Some(-45);
        }

        if left_close && !right_close {
            self.note_side_blocked(-45);
            self.render_runtime("SIDE", "LEFT CLOSE").await;
            return Some(45);
        }

        let right_warn = matches!(right, Some(cm) if cm < SIDE_WARN_THRESHOLD_CM);
        let left_warn = matches!(left, Some(cm) if cm < SIDE_WARN_THRESHOLD_CM);

        if right_warn && !left_warn {
            self.note_side_blocked(35);
            self.render_runtime("SIDE", "NUDGE LEFT").await;
            return Some(-35);
        }

        if left_warn && !right_warn {
            self.note_side_blocked(-35);
            self.render_runtime("SIDE", "NUDGE RIGHT").await;
            return Some(35);
        }

        None
    }

    async fn under_attack_step(&mut self) {
        self.drive.stop_all();
        self.render_leds(ActionLight::UnderAttack).await;
        self.render_runtime("ALERT", "UNDER ATTACK").await;
        self.buzzer.under_attack_alert().await;
        self.wait_with_link(450).await;

        if self.command.link_active() {
            self.poll_command_link();
            match self.command.telemetry().state {
                RoverState::SafeMode => self.state = RoverState::SafeMode,
                RoverState::UnderAttack => self.state = RoverState::UnderAttack,
                RoverState::Recovery => self.state = RoverState::Recovery,
                RoverState::Manual => self.state = RoverState::Manual,
                RoverState::Patrol => self.state = RoverState::Patrol,
                _ => self.state = RoverState::Recovery,
            }
            return;
        }

        self.state = RoverState::Recovery;
    }

    async fn safe_step(&mut self) {
        self.drive.stop_all();
        self.servo.center();
        self.render_runtime("SAFE", "STOP").await;
        self.safe_audio().await;

        let ticks = SAFE_RETRY_DELAY_MS / 100;
        for _ in 0..ticks {
            self.render_leds(ActionLight::Safe).await;
            self.wait_with_link(100).await;
        }

        if self.command.link_active() && self.command.telemetry().state == RoverState::SafeMode {
            return;
        }

        let front = self.front_sensor.read_min_of(FRONT_RETRY_COUNT).await;
        self.last_front_distance = front;

        if matches!(front, Some(cm) if cm > CLEAR_THRESHOLD_CM) {
            self.state = RoverState::Recovery;
        } else if let Some(cm) = front {
            if cm < STOP_THRESHOLD_CM {
                let _ = self.back_off_from_front(cm).await;
            }
        } else {
            self.state = RoverState::Recovery;
        }
    }

    async fn recovery_step(&mut self) {
        self.drive.stop_all();
        self.render_leds(ActionLight::Recovery).await;
        self.render_runtime("RECOVERY", "ACK").await;
        self.buzzer.recovery_ack().await;
        self.invalid_front_cycles = 0;
        self.critical_hits = 0;
        self.invalid_scan_cycles = 0;
        self.avoidance_failures = 0;
        self.state = RoverState::Ready;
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
            self.drive.reverse_all(BACKOFF_DUTY);
            self.wait_with_link(BACKOFF_STEP_MS).await;
            self.drive.stop_all();
            elapsed_ms += BACKOFF_STEP_MS;

            self.wait_with_link(PATROL_MEASURE_SETTLE_MS).await;
            latest = self.front_sensor.read_min_of(1).await;
            self.last_front_distance = latest;

            if latest.is_none() {
                return true;
            }
        }

        latest.map_or(true, |cm| cm > STOP_THRESHOLD_CM)
    }

    async fn drive_forward_guarded(&mut self, committed: bool) -> bool {
        let mut remaining_ms = PATROL_PULSE_MS;
        let drive_duty = if committed {
            PATROL_COMMIT_DUTY
        } else {
            PATROL_DUTY
        };

        while remaining_ms > 0 {
            let before = self.front_sensor.read_min_of(1).await;
            self.last_front_distance = before;
            let can_drive = front_allows_drive(before, committed);

            if !can_drive {
                self.drive.stop_all();
                return false;
            }

            let step_ms = remaining_ms.min(PATROL_GUARD_STEP_MS);
            self.drive.forward_all(drive_duty);
            self.wait_with_link(step_ms).await;
            self.drive.stop_all();
            remaining_ms -= step_ms;

            self.wait_with_link(PATROL_MEASURE_SETTLE_MS).await;
            let front = self.front_sensor.read_min_of(1).await;
            self.last_front_distance = front;
            if matches!(front, Some(cm) if cm < STOP_THRESHOLD_CM) {
                return false;
            }
        }

        self.drive.stop_all();
        true
    }

    async fn turn_guarded(&mut self, angle: i16) -> bool {
        let mut remaining_ms = turn_duration_ms(angle);
        let mut elapsed_ms = 0;
        let physical_angle = angle * TURN_DIRECTION_SIGN;

        while remaining_ms > 0 {
            let step_ms = remaining_ms.min(TURN_GUARD_STEP_MS);

            if physical_angle < 0 {
                self.drive.apply(MotorOutput {
                    left: -TURN_INNER_DUTY,
                    right: TURN_DUTY,
                });
            } else {
                self.drive.apply(MotorOutput {
                    left: TURN_DUTY,
                    right: -TURN_INNER_DUTY,
                });
            }

            self.wait_with_link(step_ms).await;
            self.drive.stop_all();
            remaining_ms -= step_ms;
            elapsed_ms += step_ms;

            self.wait_with_link(PATROL_MEASURE_SETTLE_MS).await;
            let front = self.front_sensor.read_min_of(1).await;
            self.last_front_distance = front;

            if elapsed_ms >= TURN_SENSOR_GRACE_MS
                && matches!(front, Some(cm) if cm <= CRITICAL_THRESHOLD_CM / 2)
            {
                let _ = self
                    .back_off_from_front(front.unwrap_or(CRITICAL_THRESHOLD_CM))
                    .await;
                return false;
            }
        }

        self.wait_with_link(TURN_SETTLE_MS).await;
        true
    }

    async fn render_leds(&mut self, action: ActionLight) {
        self.leds.render(self.state, action, self.led_frame).await;
        self.led_frame = self.led_frame.wrapping_add(1);
    }

    async fn ready_audio(&mut self) {
        let now = now_ms();
        if cooldown_elapsed(now, self.last_ready_beep_ms, AUDIO_READY_COOLDOWN_MS) {
            self.last_ready_beep_ms = now;
            self.buzzer.ready_beep().await;
        }
    }

    async fn obstacle_audio(&mut self) {
        let now = now_ms();
        if cooldown_elapsed(now, self.last_warning_beep_ms, AUDIO_WARNING_COOLDOWN_MS) {
            self.last_warning_beep_ms = now;
            self.buzzer.obstacle_warning().await;
        }
    }

    async fn safe_audio(&mut self) {
        let now = now_ms();
        if cooldown_elapsed(now, self.last_safe_beep_ms, AUDIO_SAFE_COOLDOWN_MS) {
            self.last_safe_beep_ms = now;
            self.buzzer.safe_mode_tick().await;
        }
    }

    async fn critical_audio(&mut self) {
        self.last_warning_beep_ms = now_ms();
        self.buzzer.critical_fault().await;
    }

    async fn render_runtime(&mut self, action: &'static str, footer: &'static str) {
        self.sync_command_observations();

        let view = RuntimeView {
            state: self.state,
            front_distance_cm: self.last_front_distance,
            radar_angle_deg: self.last_radar_angle,
            radar_distance_cm: self.last_radar_distance,
            wifi_ready: wifi_link_ready(),
            link_active: self.command.link_active(),
            threat_score: self.command.threat_score(),
            last_sequence: self.command.last_sequence(),
            action,
            footer,
        };
        let _ = display::render_runtime(&mut self.display, &view).await;
    }

    #[allow(dead_code)]
    async fn handle_command_bytes(&mut self, bytes: &[u8]) {
        if let Some(report) = self.command.receive_command_bytes(bytes, now_ms()) {
            self.apply_command_report(report);
        }
    }

    fn poll_command_link(&mut self) {
        #[cfg(feature = "wifi")]
        while let Some(packet) = wifi_link::try_recv_control_packet() {
            if let Some(report) = self.command.receive_command_bytes(&packet, now_ms()) {
                self.apply_command_report(report);
            }
        }

        self.sync_command_observations();

        if let Some(report) = self.command.tick_link(now_ms()) {
            self.apply_command_report(report);
        }
    }

    fn sync_command_observations(&mut self) {
        if let Some(front_cm) = self.last_front_distance {
            self.command.update_front_ultrasonic(front_cm);
        }

        if let Some(radar_cm) = self.last_radar_distance {
            self.command.update_radar_ultrasonic(radar_cm);
        }
    }

    fn apply_command_report(&mut self, report: LinkReport) {
        if !self.command.link_active() {
            return;
        }

        match report.action {
            SafetyAction::EnterSafeMode => {
                self.drive.stop_all();
                self.state = RoverState::SafeMode;
            }
            SafetyAction::StopMotors => {
                self.drive.stop_all();
                self.state = match report.state {
                    RoverState::SafeMode => RoverState::SafeMode,
                    RoverState::UnderAttack => RoverState::UnderAttack,
                    RoverState::Recovery => RoverState::Recovery,
                    _ => RoverState::Ready,
                };
            }
            SafetyAction::LimitMotion => {
                self.drive.stop_all();
                self.state = match report.state {
                    RoverState::SafeMode => RoverState::SafeMode,
                    RoverState::Recovery => RoverState::Recovery,
                    _ => RoverState::UnderAttack,
                };
            }
            SafetyAction::AcceptCommand => {
                if report.state == RoverState::Recovery {
                    self.state = RoverState::Recovery;
                    return;
                }

                self.state = match self.command.telemetry().mode {
                    Mode::Manual => RoverState::Manual,
                    Mode::Patrol => {
                        if matches!(self.state, RoverState::Boot | RoverState::SafeMode) {
                            self.state
                        } else {
                            RoverState::Patrol
                        }
                    }
                    Mode::Hold => RoverState::Ready,
                };
            }
        }
    }

    #[cfg(feature = "wifi")]
    fn publish_telemetry_if_due(&mut self) {
        let now = now_ms();
        if self.last_telemetry_ms != 0
            && now.wrapping_sub(self.last_telemetry_ms) < WIFI_TELEMETRY_PERIOD_MS
        {
            return;
        }

        self.last_telemetry_ms = now;
        self.telemetry_sequence = self.telemetry_sequence.wrapping_add(1);

        let payload = self.telemetry_payload();
        let packet = TelemetryPacket {
            sequence: self.telemetry_sequence,
            tick_ms: now,
            payload,
        };
        wifi_link::queue_telemetry_packet(encode_telemetry_packet(&packet));
    }

    #[cfg(not(feature = "wifi"))]
    fn publish_telemetry_if_due(&mut self) {}

    #[cfg(feature = "wifi")]
    fn telemetry_payload(&self) -> TelemetryPayload {
        let command_telemetry = self.command.telemetry();
        let link_status = if self.command.link_active() {
            command_telemetry.link_status
        } else if wifi_link_ready() {
            LinkStatus::NoSession
        } else {
            LinkStatus::NoSession
        };

        let mut flags = TelemetryFlags::NONE;
        if self.state == RoverState::SafeMode {
            flags = flags.with(TelemetryFlags::SAFE_MODE_ACTIVE);
        }
        if self.state == RoverState::Recovery {
            flags = flags.with(TelemetryFlags::RECOVERY_ACTIVE);
        }

        TelemetryPayload {
            state: self.state,
            mode: if self.command.link_active() {
                command_telemetry.mode
            } else {
                local_mode_for_state(self.state)
            },
            link_status,
            status_code: status_for_state(self.state),
            threat_score: self.command.threat_score(),
            flags,
            front_distance_cm: self.last_front_distance.unwrap_or(0),
            radar_angle_deg: self.last_radar_angle,
            radar_distance_cm: self.last_radar_distance.unwrap_or(0),
            battery_mv: 7400,
            last_sequence: self.command.last_sequence(),
        }
    }

    fn note_blocked_direction(&mut self, angle: i16) {
        self.blocked_angle = Some(angle.clamp(-90, 90));
        self.blocked_until_ms = now_ms().wrapping_add(BLOCKED_DIRECTION_COOLDOWN_MS);
    }

    fn note_side_blocked(&mut self, angle: i16) {
        let until = now_ms().wrapping_add(BLOCKED_DIRECTION_COOLDOWN_MS);
        if angle < 0 {
            self.left_blocked_until_ms = until;
        } else if angle > 0 {
            self.right_blocked_until_ms = until;
        }
    }

    fn left_blocked(&self) -> bool {
        now_ms() < self.left_blocked_until_ms
    }

    fn right_blocked(&self) -> bool {
        now_ms() < self.right_blocked_until_ms
    }

    fn next_escape_angle(&self, ignore_blocked_if_needed: bool) -> Option<i16> {
        let left = ESCAPE_TURN_ANGLE_DEG;
        let right = -ESCAPE_TURN_ANGLE_DEG;
        let prefer_left = self.avoidance_failures % 2 == 1;
        let left_blocked = self.left_blocked();
        let right_blocked = self.right_blocked();

        if ignore_blocked_if_needed && left_blocked && right_blocked {
            return if self.left_blocked_until_ms <= self.right_blocked_until_ms {
                Some(left)
            } else {
                Some(right)
            };
        }

        if prefer_left {
            if !left_blocked {
                Some(left)
            } else if !right_blocked {
                Some(right)
            } else {
                None
            }
        } else if !right_blocked {
            Some(right)
        } else if !left_blocked {
            Some(left)
        } else {
            None
        }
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

fn front_allows_drive(front: Option<u16>, committed: bool) -> bool {
    match front {
        Some(cm) if committed => cm > STOP_THRESHOLD_CM,
        Some(cm) => cm >= CAUTION_THRESHOLD_CM,
        None => true,
    }
}

fn cooldown_elapsed(now: u32, last: u32, cooldown_ms: u32) -> bool {
    last == 0 || now.wrapping_sub(last) >= cooldown_ms
}

fn local_mode_for_state(state: RoverState) -> Mode {
    match state {
        RoverState::Manual => Mode::Manual,
        RoverState::Patrol => Mode::Patrol,
        _ => Mode::Hold,
    }
}

fn status_for_state(state: RoverState) -> StatusCode {
    match state {
        RoverState::Boot => StatusCode::Idle,
        RoverState::Ready => StatusCode::Holding,
        RoverState::Manual => StatusCode::ManualControl,
        RoverState::Patrol => StatusCode::Patrolling,
        RoverState::UnderAttack => StatusCode::UnderAttack,
        RoverState::SafeMode => StatusCode::SafeMode,
        RoverState::Recovery => StatusCode::Recovering,
    }
}

#[cfg(feature = "wifi")]
fn wifi_link_ready() -> bool {
    wifi_link::is_ready()
}

#[cfg(not(feature = "wifi"))]
fn wifi_link_ready() -> bool {
    false
}

fn pwm_motor_config() -> PwmConfig {
    let mut config = PwmConfig::default();
    config.top = 1000;
    config.divider = 125u8.into();
    config
}

fn now_ms() -> u32 {
    Instant::now().as_millis().min(u64::from(u32::MAX)) as u32
}
