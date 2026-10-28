use rover_core::{
    encode_command_packet, CommandPacket, FaultConfig, FaultMode, ManualDrive, Mode, Telemetry,
    PACKET_LEN,
};

pub struct StationFirmware {
    sequence: u32,
    mode: Mode,
    drive: ManualDrive,
    fault: FaultConfig,
    last_packet: Option<CommandPacket>,
}

impl StationFirmware {
    pub fn new() -> Self {
        Self {
            sequence: 0,
            mode: Mode::Manual,
            drive: ManualDrive::STOP,
            fault: FaultConfig::default(),
            last_packet: None,
        }
    }

    pub fn set_mode(&mut self, mode: Mode) {
        self.mode = mode;
    }

    pub fn set_drive(&mut self, drive: ManualDrive) {
        self.drive = drive.clamped();
    }

    pub fn set_fault(&mut self, fault: FaultConfig) {
        self.fault = fault;
    }

    pub fn build_next_packet(&mut self, tick_ms: u32) -> [u8; PACKET_LEN] {
        self.sequence = self.sequence.wrapping_add(1);
        let packet = CommandPacket {
            sequence: self.sequence,
            tick_ms,
            mode: self.mode,
            drive: self.drive,
            estop: false,
            fault: self.fault,
        };

        self.last_packet = Some(packet);
        encode_command_packet(&packet)
    }

    pub fn build_estop_packet(&mut self, tick_ms: u32) -> [u8; PACKET_LEN] {
        self.sequence = self.sequence.wrapping_add(1);
        let packet = CommandPacket::safe_stop(self.sequence, tick_ms);
        self.last_packet = Some(packet);
        encode_command_packet(&packet)
    }

    pub fn replay_packet(&self) -> Option<[u8; PACKET_LEN]> {
        self.last_packet
            .map(|packet| encode_command_packet(&packet))
    }
}

pub trait StationPeripherals {
    fn read_dashboard_command(&mut self) -> Option<(Mode, ManualDrive)>;
    fn read_fault_controls(&mut self) -> FaultConfig;
    fn estop_pressed(&mut self) -> bool;
    fn send_packet_to_rover(&mut self, packet: &[u8; PACKET_LEN]);
    fn receive_rover_telemetry(&mut self) -> Option<Telemetry>;
    fn publish_dashboard_telemetry(&mut self, telemetry: Telemetry);
    fn show_station_status(&mut self, fault: FaultConfig);
}

pub fn firmware_step<P>(app: &mut StationFirmware, peripherals: &mut P, now_ms: u32)
where
    P: StationPeripherals,
{
    if let Some((mode, drive)) = peripherals.read_dashboard_command() {
        app.set_mode(mode);
        app.set_drive(drive);
    }

    let fault = peripherals.read_fault_controls();
    app.set_fault(fault);

    let packet = if peripherals.estop_pressed() {
        app.build_estop_packet(now_ms)
    } else if fault.enabled && fault.mode == FaultMode::Replay {
        app.replay_packet()
            .unwrap_or_else(|| app.build_next_packet(now_ms))
    } else {
        app.build_next_packet(now_ms)
    };

    peripherals.send_packet_to_rover(&packet);

    if let Some(telemetry) = peripherals.receive_rover_telemetry() {
        peripherals.publish_dashboard_telemetry(telemetry);
    }

    peripherals.show_station_status(fault);
}
