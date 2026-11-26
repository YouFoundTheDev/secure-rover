use crate::{
    protocol::{ControlPacket, ManualDrive, PacketError},
    resilience::{LinkMonitor, LinkPolicy, LinkReport},
    state::{LinkStatus, RoverState, SafetyAction, StatusCode, Telemetry},
};

const FRONT_CRITICAL_CM: u16 = 14;
const FRONT_STOP_CM: u16 = 24;
const FRONT_CLEAR_CM: u16 = 38;
const GUARDED_FORWARD_LIMIT: i16 = 260;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MotorOutput {
    pub left: i16,
    pub right: i16,
}

impl MotorOutput {
    pub const STOP: Self = Self { left: 0, right: 0 };

    pub fn from_drive(drive: ManualDrive, action: SafetyAction) -> Self {
        if matches!(
            action,
            SafetyAction::StopMotors | SafetyAction::EnterSafeMode
        ) {
            return Self::STOP;
        }

        let drive = drive.clamped();
        let mut left = drive.throttle.saturating_add(drive.steering);
        let mut right = drive.throttle.saturating_sub(drive.steering);

        left = left.clamp(-1000, 1000);
        right = right.clamp(-1000, 1000);

        if action == SafetyAction::LimitMotion {
            left /= 3;
            right /= 3;
        }

        Self { left, right }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct RoverController {
    monitor: LinkMonitor,
    telemetry: Telemetry,
    motors: MotorOutput,
    last_drive: ManualDrive,
    radar_direction: i16,
    front_distance_external: bool,
    radar_distance_external: bool,
}

impl RoverController {
    pub fn new(policy: LinkPolicy) -> Self {
        Self {
            monitor: LinkMonitor::new(policy),
            telemetry: Telemetry::default(),
            motors: MotorOutput::STOP,
            last_drive: ManualDrive::STOP,
            radar_direction: 1,
            front_distance_external: false,
            radar_distance_external: false,
        }
    }

    pub fn telemetry(&self) -> Telemetry {
        self.telemetry
    }

    pub fn motors(&self) -> MotorOutput {
        self.motors
    }

    pub fn accept_packet(&mut self, packet: ControlPacket, now_ms: u32) -> LinkReport {
        let report = self.monitor.accept_packet(packet, now_ms);
        self.last_drive = if report.action == SafetyAction::AcceptCommand {
            packet.payload.drive
        } else {
            ManualDrive::STOP
        };
        self.apply_report(report);
        report
    }

    pub fn reject_packet(&mut self, error: PacketError) -> LinkReport {
        let report = self.monitor.reject_packet(error);
        self.last_drive = ManualDrive::STOP;
        self.apply_report(report);
        report
    }

    pub fn tick(&mut self, now_ms: u32) -> LinkReport {
        let report = self.monitor.tick(now_ms);
        if matches!(
            report.action,
            SafetyAction::StopMotors | SafetyAction::EnterSafeMode
        ) {
            self.last_drive = ManualDrive::STOP;
        }
        self.apply_report(report);
        self.update_sensors(now_ms);
        report
    }

    pub fn update_battery_mv(&mut self, battery_mv: u16) {
        self.telemetry.battery_mv = battery_mv;
    }

    pub fn update_front_distance_cm(&mut self, distance_cm: u16) {
        self.telemetry.front_distance_cm = distance_cm;
        self.front_distance_external = true;
    }

    pub fn update_radar_distance_cm(&mut self, distance_cm: u16) {
        self.telemetry.radar_distance_cm = distance_cm;
        self.radar_distance_external = true;
    }

    fn apply_report(&mut self, report: LinkReport) {
        self.telemetry.state = report.state;
        self.telemetry.mode = self.monitor.mode();
        self.telemetry.link_status = link_status_for_report(report);
        self.telemetry.status_code = status_code_for_state(report.state);
        self.telemetry.threat_score = report.threat_score;
        self.telemetry.safe_mode_active = report.state == RoverState::SafeMode;
        self.telemetry.recovery_active = report.state == RoverState::Recovery;
        self.telemetry.last_sequence = self.monitor.last_sequence();
        self.motors = MotorOutput::from_drive(self.last_drive, report.action);

        if !report.state.is_motion_allowed() {
            self.motors = MotorOutput::STOP;
        }

        self.apply_local_motion_guard();
    }

    fn update_sensors(&mut self, now_ms: u32) {
        if self.telemetry.state == RoverState::Boot {
            self.telemetry.state = RoverState::Ready;
        }

        let next_angle = self
            .telemetry
            .radar_angle_deg
            .saturating_add(self.radar_direction * 5);

        if !(-75..=75).contains(&next_angle) {
            self.radar_direction *= -1;
        }

        self.telemetry.radar_angle_deg = self
            .telemetry
            .radar_angle_deg
            .saturating_add(self.radar_direction * 5)
            .clamp(-75, 75);

        if !self.front_distance_external {
            let wave = triangular_wave(now_ms / 20, 70);
            self.telemetry.front_distance_cm = 55 + wave;
        }

        if !self.radar_distance_external {
            self.telemetry.radar_distance_cm = 35 + triangular_wave(now_ms / 17 + 21, 110);
        }

        if self.telemetry.battery_mv == 0 {
            self.telemetry.battery_mv = 7400;
        } else if now_ms % 1000 < 100 {
            self.telemetry.battery_mv = self.telemetry.battery_mv.saturating_sub(1).max(6800);
        }
    }

    fn apply_local_motion_guard(&mut self) {
        let distance = self.telemetry.front_distance_cm;
        if distance == 0 {
            return;
        }

        if distance <= FRONT_STOP_CM {
            self.motors.left = self.motors.left.min(0);
            self.motors.right = self.motors.right.min(0);
        } else if distance <= FRONT_CLEAR_CM {
            self.motors.left = self.motors.left.min(GUARDED_FORWARD_LIMIT);
            self.motors.right = self.motors.right.min(GUARDED_FORWARD_LIMIT);
        }

        if distance <= FRONT_CRITICAL_CM {
            self.motors.left = self.motors.left.min(0);
            self.motors.right = self.motors.right.min(0);
        }
    }
}

fn link_status_for_report(report: LinkReport) -> LinkStatus {
    match report.action {
        SafetyAction::EnterSafeMode | SafetyAction::StopMotors => LinkStatus::Lost,
        SafetyAction::LimitMotion => LinkStatus::Degraded,
        SafetyAction::AcceptCommand => LinkStatus::Healthy,
    }
}

fn status_code_for_state(state: RoverState) -> StatusCode {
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

fn triangular_wave(tick: u32, amplitude: u16) -> u16 {
    let period = u32::from(amplitude) * 2;
    let phase = tick % period;
    let value = if phase <= u32::from(amplitude) {
        phase
    } else {
        period - phase
    };

    value as u16
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ControlFlags, ControlPayload, FaultConfig, Mode};

    #[test]
    fn motor_mix_limits_under_attack() {
        let normal = MotorOutput::from_drive(
            ManualDrive {
                throttle: 600,
                steering: 300,
            },
            SafetyAction::AcceptCommand,
        );
        let limited = MotorOutput::from_drive(
            ManualDrive {
                throttle: 600,
                steering: 300,
            },
            SafetyAction::LimitMotion,
        );

        assert_eq!(normal.left, 900);
        assert_eq!(normal.right, 300);
        assert_eq!(limited.left, 300);
        assert_eq!(limited.right, 100);
    }

    #[test]
    fn controller_stops_on_estop() {
        let mut controller = RoverController::new(LinkPolicy::default());
        let report = controller.accept_packet(ControlPacket::safe_stop(1, 10), 10);

        assert_eq!(report.state, RoverState::SafeMode);
        assert_eq!(controller.motors(), MotorOutput::STOP);
    }

    #[test]
    fn controller_updates_telemetry_from_command() {
        let mut controller = RoverController::new(LinkPolicy::default());
        let packet = ControlPacket {
            sequence: 1,
            tick_ms: 10,
            payload: ControlPayload {
                mode: Mode::Patrol,
                flags: ControlFlags::PATROL,
                drive: ManualDrive::STOP,
                fault: FaultConfig::default(),
            },
        };

        controller.accept_packet(packet, 10);

        assert_eq!(controller.telemetry().mode, Mode::Patrol);
        assert_eq!(controller.telemetry().state, RoverState::Patrol);
        assert_eq!(controller.telemetry().last_sequence, 1);
    }

    #[test]
    fn external_front_sensor_is_not_overwritten_by_simulation() {
        let mut controller = RoverController::new(LinkPolicy::default());

        controller.update_front_distance_cm(23);
        controller.tick(100);

        assert_eq!(controller.telemetry().front_distance_cm, 23);
    }

    #[test]
    fn local_guard_blocks_forward_motion_when_front_is_close() {
        let mut controller = RoverController::new(LinkPolicy::default());
        controller.update_front_distance_cm(FRONT_CRITICAL_CM);
        let packet = ControlPacket {
            sequence: 1,
            tick_ms: 10,
            payload: ControlPayload {
                mode: Mode::Manual,
                flags: ControlFlags::MANUAL,
                drive: ManualDrive {
                    throttle: 700,
                    steering: 0,
                },
                fault: FaultConfig::default(),
            },
        };

        controller.accept_packet(packet, 10);

        assert_eq!(controller.motors(), MotorOutput::STOP);
    }

    #[test]
    fn local_guard_allows_reverse_when_front_is_close() {
        let mut controller = RoverController::new(LinkPolicy::default());
        controller.update_front_distance_cm(FRONT_CRITICAL_CM);
        let packet = ControlPacket {
            sequence: 1,
            tick_ms: 10,
            payload: ControlPayload {
                mode: Mode::Manual,
                flags: ControlFlags::MANUAL,
                drive: ManualDrive {
                    throttle: -450,
                    steering: 0,
                },
                fault: FaultConfig::default(),
            },
        };

        controller.accept_packet(packet, 10);

        assert_eq!(controller.motors().left, -450);
        assert_eq!(controller.motors().right, -450);
    }
}
