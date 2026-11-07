use rover_core::{
    decode_command_packet, CommandPacket, LinkPolicy, MotorOutput, PacketError, RoverController,
    Telemetry, PACKET_LEN,
};

pub struct RoverFirmware {
    controller: RoverController,
}

impl RoverFirmware {
    pub fn new() -> Self {
        Self {
            controller: RoverController::new(LinkPolicy::default()),
        }
    }

    pub fn receive_command_bytes(&mut self, bytes: &[u8], now_ms: u32) -> MotorOutput {
        match decode_command_packet(bytes) {
            Ok(packet) => {
                self.controller.accept_packet(packet, now_ms);
            }
            Err(error) => {
                self.controller.reject_packet(error);
            }
        }

        self.controller.motors()
    }

    pub fn tick(&mut self, now_ms: u32) -> MotorOutput {
        self.controller.tick(now_ms);
        self.controller.motors()
    }

    pub fn telemetry(&self) -> Telemetry {
        self.controller.telemetry()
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
    if let Ok(true) = peripherals.receive_packet(&mut packet) {
        app.receive_command_bytes(&packet, now_ms);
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

pub fn _example_safe_stop_packet(sequence: u32, tick_ms: u32) -> CommandPacket {
    CommandPacket::safe_stop(sequence, tick_ms)
}
