use rover_core::{
    decode_control_packet, ControlPacket, LinkPolicy, LinkReport, MotorOutput, PacketError,
    RoverController, Telemetry, PACKET_LEN,
};

pub struct RoverFirmware {
    controller: RoverController,
    link_active: bool,
    pre_session_rejects: u16,
    last_report: Option<LinkReport>,
}

impl RoverFirmware {
    pub fn new() -> Self {
        Self {
            controller: RoverController::new(LinkPolicy::default()),
            link_active: false,
            pre_session_rejects: 0,
            last_report: None,
        }
    }

    pub fn receive_command_bytes(&mut self, bytes: &[u8], now_ms: u32) -> Option<LinkReport> {
        let packet = match decode_control_packet(bytes) {
            Ok(packet) => packet,
            Err(error) => return self.reject_command(error),
        };

        Some(self.receive_command_packet(packet, now_ms))
    }

    pub fn receive_command_packet(&mut self, packet: ControlPacket, now_ms: u32) -> LinkReport {
        self.link_active = true;
        let report = self.controller.accept_packet(packet, now_ms);
        self.last_report = Some(report);
        report
    }

    pub fn reject_command(&mut self, error: PacketError) -> Option<LinkReport> {
        if !self.link_active {
            self.pre_session_rejects = self.pre_session_rejects.saturating_add(1);
            return None;
        }

        let report = self.controller.reject_packet(error);
        self.last_report = Some(report);
        Some(report)
    }

    pub fn tick_link(&mut self, now_ms: u32) -> Option<LinkReport> {
        if !self.link_active {
            return None;
        }

        let report = self.controller.tick(now_ms);
        self.last_report = Some(report);
        Some(report)
    }

    pub fn tick(&mut self, now_ms: u32) -> MotorOutput {
        let _ = self.tick_link(now_ms);
        self.motors()
    }

    pub fn telemetry(&self) -> Telemetry {
        self.controller.telemetry()
    }

    pub fn motors(&self) -> MotorOutput {
        self.controller.motors()
    }

    pub fn link_active(&self) -> bool {
        self.link_active
    }

    pub fn threat_score(&self) -> u8 {
        self.telemetry().threat_score
    }

    pub fn last_sequence(&self) -> u32 {
        self.telemetry().last_sequence
    }

    pub fn pre_session_rejects(&self) -> u16 {
        self.pre_session_rejects
    }

    pub fn last_report(&self) -> Option<LinkReport> {
        self.last_report
    }

    pub fn update_front_ultrasonic(&mut self, distance_cm: u16) {
        self.controller.update_front_distance_cm(distance_cm);
    }

    pub fn update_radar_ultrasonic(&mut self, distance_cm: u16) {
        self.controller.update_radar_distance_cm(distance_cm);
    }

    pub fn update_battery(&mut self, battery_mv: u16) {
        self.controller.update_battery_mv(battery_mv);
    }
}

pub trait RoverPeripherals {
    fn set_motor_output(&mut self, output: MotorOutput);
    fn set_servo_angle_deg(&mut self, angle: i16);
    fn show_telemetry(&mut self, telemetry: Telemetry);
    fn set_alert_outputs(&mut self, telemetry: Telemetry);
    fn read_front_distance_cm(&mut self) -> Option<u16>;
    fn read_radar_distance_cm(&mut self) -> Option<u16>;
    fn read_battery_mv(&mut self) -> Option<u16>;
    fn receive_packet(&mut self, buffer: &mut [u8; PACKET_LEN]) -> Result<bool, PacketError>;
    fn send_telemetry(&mut self, telemetry: Telemetry);
}

pub fn firmware_step<P>(app: &mut RoverFirmware, peripherals: &mut P, now_ms: u32)
where
    P: RoverPeripherals,
{
    let mut packet = [0u8; PACKET_LEN];
    match peripherals.receive_packet(&mut packet) {
        Ok(true) => {
            let _ = app.receive_command_bytes(&packet, now_ms);
        }
        Err(error) => {
            let _ = app.reject_command(error);
        }
        Ok(false) => {}
    }

    if let Some(distance) = peripherals.read_front_distance_cm() {
        app.update_front_ultrasonic(distance);
    }

    if let Some(distance) = peripherals.read_radar_distance_cm() {
        app.update_radar_ultrasonic(distance);
    }

    if let Some(battery_mv) = peripherals.read_battery_mv() {
        app.update_battery(battery_mv);
    }

    let motors = app.tick(now_ms);
    let telemetry = app.telemetry();

    peripherals.set_motor_output(motors);
    peripherals.set_servo_angle_deg(telemetry.radar_angle_deg);
    peripherals.show_telemetry(telemetry);
    peripherals.set_alert_outputs(telemetry);
    peripherals.send_telemetry(telemetry);
}

pub fn _example_safe_stop_packet(sequence: u32, tick_ms: u32) -> ControlPacket {
    ControlPacket::safe_stop(sequence, tick_ms)
}
