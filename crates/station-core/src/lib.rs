#![cfg_attr(not(feature = "std"), no_std)]

use heapless::Vec;
use rover_core::{
    encode_control_packet, ControlFlags, ControlPacket, ControlPayload, FaultConfig, FaultMode,
    LinkStatus, ManualDrive, Mode, Telemetry, TelemetryPayload, PACKET_LEN,
};

pub const CONTROL_PERIOD_MS: u32 = 80;
pub const MAX_TX_BURST: usize = 6;
pub const TELEMETRY_STALE_MS: u32 = 900;
pub const DASHBOARD_COMMAND_PORT: u16 = 5020;
pub const DASHBOARD_REPORT_PORT: u16 = 5021;
pub const DASHBOARD_COMMAND_MAX_LEN: usize = 48;
pub const STATION_REPORT_MAX_LEN: usize = 96;
pub const REMOTE_AUTHORITY_TIMEOUT_MS: u32 = 2_500;

#[derive(Clone, Copy, Debug, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum AuthoritySource {
    Local,
    Remote,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum TransportStatus {
    Waiting,
    Ready,
    Error,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum DashboardLinkStatus {
    TransportWaiting,
    TransportError,
    NoRover,
    Stale,
    NoSession,
    Healthy,
    Degraded,
    Lost,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct DashboardCommandState {
    pub mode: Mode,
    pub armed: bool,
    pub estop: bool,
    pub drive: ManualDrive,
    pub attack: FaultMode,
    pub loss_percent: u8,
    pub delay_ms: u16,
    pub reset_count: u16,
}

impl Default for DashboardCommandState {
    fn default() -> Self {
        Self {
            mode: Mode::Hold,
            armed: false,
            estop: false,
            drive: ManualDrive::STOP,
            attack: FaultMode::None,
            loss_percent: 0,
            delay_ms: 0,
            reset_count: 0,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct StationReport {
    pub snapshot: StationSnapshot,
    pub authority: AuthoritySource,
    pub wifi_ready: bool,
    pub wifi_error: bool,
    pub wifi_stage: u8,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct StationSnapshot {
    pub mode: Mode,
    pub attack: FaultMode,
    pub armed: bool,
    pub estop: bool,
    pub drive: ManualDrive,
    pub loss_percent: u8,
    pub delay_percent: u8,
    pub delay_ms: u16,
    pub reset_count: u16,
    pub transport_status: TransportStatus,
    pub last_telemetry_ms: u32,
    pub telemetry_seen: bool,
    pub rover: Telemetry,
}

impl Default for StationSnapshot {
    fn default() -> Self {
        Self {
            mode: Mode::Hold,
            attack: FaultMode::None,
            armed: false,
            estop: false,
            drive: ManualDrive::STOP,
            loss_percent: 0,
            delay_percent: 0,
            delay_ms: 0,
            reset_count: 0,
            transport_status: TransportStatus::Waiting,
            last_telemetry_ms: 0,
            telemetry_seen: false,
            rover: Telemetry::default(),
        }
    }
}

pub fn encode_dashboard_command(
    command: &DashboardCommandState,
) -> Result<heapless::Vec<u8, DASHBOARD_COMMAND_MAX_LEN>, postcard::Error> {
    let mut buf = [0u8; DASHBOARD_COMMAND_MAX_LEN];
    let encoded = postcard::to_slice(command, &mut buf)?;
    Vec::from_slice(encoded).map_err(|_| postcard::Error::SerializeBufferFull)
}

pub fn decode_dashboard_command(bytes: &[u8]) -> Result<DashboardCommandState, postcard::Error> {
    postcard::from_bytes(bytes)
}

pub fn encode_station_report(
    report: &StationReport,
) -> Result<heapless::Vec<u8, STATION_REPORT_MAX_LEN>, postcard::Error> {
    let mut buf = [0u8; STATION_REPORT_MAX_LEN];
    let encoded = postcard::to_slice(report, &mut buf)?;
    Vec::from_slice(encoded).map_err(|_| postcard::Error::SerializeBufferFull)
}

pub fn decode_station_report(bytes: &[u8]) -> Result<StationReport, postcard::Error> {
    postcard::from_bytes(bytes)
}

impl StationSnapshot {
    pub fn fault_config(self) -> FaultConfig {
        FaultConfig {
            mode: self.attack,
            enabled: self.armed && !self.estop && self.attack != FaultMode::None,
            loss_percent: self.loss_percent,
            delay_ms: self.delay_ms,
        }
    }

    pub fn dashboard_link_status(self, now_ms: u32) -> DashboardLinkStatus {
        match self.transport_status {
            TransportStatus::Error => DashboardLinkStatus::TransportError,
            TransportStatus::Waiting => DashboardLinkStatus::TransportWaiting,
            TransportStatus::Ready => {
                if !self.telemetry_seen {
                    DashboardLinkStatus::NoRover
                } else if now_ms.wrapping_sub(self.last_telemetry_ms) > TELEMETRY_STALE_MS {
                    DashboardLinkStatus::Stale
                } else {
                    match self.rover.link_status {
                        LinkStatus::NoSession => DashboardLinkStatus::NoSession,
                        LinkStatus::Healthy => DashboardLinkStatus::Healthy,
                        LinkStatus::Degraded => DashboardLinkStatus::Degraded,
                        LinkStatus::Lost => DashboardLinkStatus::Lost,
                    }
                }
            }
        }
    }
}

pub struct StationRuntime {
    snapshot: StationSnapshot,
    sequence: u32,
    tx_frame: u32,
    delayed_packet: Option<([u8; PACKET_LEN], u32)>,
    last_packet: Option<ControlPacket>,
}

impl Default for StationRuntime {
    fn default() -> Self {
        Self::new()
    }
}

impl StationRuntime {
    pub fn new() -> Self {
        Self {
            snapshot: StationSnapshot::default(),
            sequence: 0,
            tx_frame: 0,
            delayed_packet: None,
            last_packet: None,
        }
    }

    pub fn snapshot(&self) -> StationSnapshot {
        self.snapshot
    }

    pub fn set_mode(&mut self, mode: Mode) {
        self.snapshot.mode = mode;
    }

    pub fn cycle_mode(&mut self) {
        self.snapshot.mode = match self.snapshot.mode {
            Mode::Hold => Mode::Manual,
            Mode::Manual => Mode::Patrol,
            Mode::Patrol => Mode::Hold,
        };
    }

    pub fn set_drive(&mut self, drive: ManualDrive) {
        self.snapshot.drive = drive.clamped();
    }

    pub fn clear_drive(&mut self) {
        self.snapshot.drive = ManualDrive::STOP;
    }

    pub fn set_armed(&mut self, armed: bool) {
        self.snapshot.armed = armed;
    }

    pub fn toggle_armed(&mut self) {
        self.snapshot.armed = !self.snapshot.armed;
    }

    pub fn set_estop(&mut self, estop: bool) {
        self.snapshot.estop = estop;
        if estop {
            self.snapshot.armed = false;
            self.snapshot.mode = Mode::Hold;
            self.snapshot.attack = FaultMode::None;
            self.snapshot.drive = ManualDrive::STOP;
        }
    }

    pub fn clear_estop(&mut self) {
        self.snapshot.estop = false;
    }

    pub fn set_attack_mode(&mut self, mode: FaultMode) {
        self.snapshot.attack = mode;
    }

    pub fn clear_attack(&mut self) {
        self.snapshot.attack = FaultMode::None;
    }

    pub fn set_loss_percent(&mut self, loss_percent: u8) {
        self.snapshot.loss_percent = loss_percent.min(100);
    }

    pub fn set_delay_percent(&mut self, delay_percent: u8) {
        self.snapshot.delay_percent = delay_percent.min(100);
        self.snapshot.delay_ms = u16::from(self.snapshot.delay_percent) * 10;
    }

    pub fn set_delay_ms(&mut self, delay_ms: u16) {
        self.snapshot.delay_ms = delay_ms.min(1000);
        self.snapshot.delay_percent = ((u32::from(self.snapshot.delay_ms) * 100) / 1000) as u8;
    }

    pub fn set_transport_status(&mut self, ready: bool, error: bool) {
        self.snapshot.transport_status = if error {
            TransportStatus::Error
        } else if ready {
            TransportStatus::Ready
        } else {
            TransportStatus::Waiting
        };
    }

    pub fn accept_telemetry_payload(&mut self, payload: TelemetryPayload, now_ms: u32) {
        self.snapshot.last_telemetry_ms = now_ms;
        self.snapshot.telemetry_seen = true;
        self.snapshot.rover = Telemetry {
            state: payload.state,
            mode: payload.mode,
            link_status: payload.link_status,
            status_code: payload.status_code,
            threat_score: payload.threat_score,
            safe_mode_active: payload.flags.safe_mode_active(),
            recovery_active: payload.flags.recovery_active(),
            front_distance_cm: payload.front_distance_cm,
            radar_angle_deg: payload.radar_angle_deg,
            radar_distance_cm: payload.radar_distance_cm,
            battery_mv: payload.battery_mv,
            last_sequence: payload.last_sequence,
        };
    }

    pub fn soft_reset(&mut self) {
        let preserved = StationSnapshot {
            loss_percent: self.snapshot.loss_percent,
            delay_percent: self.snapshot.delay_percent,
            delay_ms: self.snapshot.delay_ms,
            reset_count: self.snapshot.reset_count.wrapping_add(1),
            transport_status: self.snapshot.transport_status,
            last_telemetry_ms: self.snapshot.last_telemetry_ms,
            telemetry_seen: self.snapshot.telemetry_seen,
            rover: self.snapshot.rover,
            ..StationSnapshot::default()
        };

        self.snapshot = preserved;
        self.delayed_packet = None;
        self.last_packet = None;
    }

    pub fn build_outbound_packets(&mut self, now_ms: u32) -> Vec<[u8; PACKET_LEN], MAX_TX_BURST> {
        let mut out = Vec::new();

        if let Some((packet, due_ms)) = self.delayed_packet {
            if now_ms.wrapping_sub(due_ms) < u32::MAX / 2 {
                let _ = out.push(packet);
                self.delayed_packet = None;
            }
        }

        let fault = self.snapshot.fault_config();
        let base_packet = if self.snapshot.estop {
            self.build_estop_packet(now_ms)
        } else if fault.enabled && fault.mode == FaultMode::Replay {
            self.replay_packet()
                .unwrap_or_else(|| self.build_next_packet(now_ms))
        } else {
            self.build_next_packet(now_ms)
        };

        self.tx_frame = self.tx_frame.wrapping_add(1);

        if fault.enabled && fault.mode == FaultMode::Loss && should_drop_loss(self.tx_frame, fault.loss_percent) {
            return out;
        }

        if fault.enabled && fault.mode == FaultMode::Delay && fault.delay_ms > 0 {
            self.delayed_packet = Some((base_packet, now_ms.wrapping_add(u32::from(fault.delay_ms))));
            return out;
        }

        let mut packet = base_packet;
        if fault.enabled && fault.mode == FaultMode::Spoof {
            packet[14] ^= 0x5A;
        }

        if fault.enabled && fault.mode == FaultMode::Flood {
            for _ in 0..4 {
                let _ = out.push(packet);
            }
        } else {
            let _ = out.push(packet);
        }

        out
    }

    pub fn build_next_packet(&mut self, tick_ms: u32) -> [u8; PACKET_LEN] {
        self.sequence = self.sequence.wrapping_add(1);
        let packet = ControlPacket {
            sequence: self.sequence,
            tick_ms,
            payload: self.control_payload(false),
        };

        self.last_packet = Some(packet);
        encode_control_packet(&packet)
    }

    pub fn build_estop_packet(&mut self, tick_ms: u32) -> [u8; PACKET_LEN] {
        self.sequence = self.sequence.wrapping_add(1);
        let packet = ControlPacket::safe_stop(self.sequence, tick_ms);
        self.last_packet = Some(packet);
        encode_control_packet(&packet)
    }

    pub fn replay_packet(&self) -> Option<[u8; PACKET_LEN]> {
        self.last_packet.map(|packet| encode_control_packet(&packet))
    }

    fn control_payload(&self, estop: bool) -> ControlPayload {
        let mut flags = ControlFlags::NONE;

        if self.snapshot.armed {
            flags = flags.with(ControlFlags::ARM);
        }

        flags = match self.snapshot.mode {
            Mode::Hold => flags.with(ControlFlags::HOLD),
            Mode::Manual => flags.with(ControlFlags::MANUAL),
            Mode::Patrol => flags.with(ControlFlags::PATROL),
        };

        if estop || self.snapshot.estop {
            flags = flags.with(ControlFlags::ESTOP).with(ControlFlags::HOLD);
        }

        ControlPayload {
            mode: self.snapshot.mode,
            flags,
            drive: if self.snapshot.armed && !self.snapshot.estop {
                self.snapshot.drive
            } else {
                ManualDrive::STOP
            },
            fault: self.snapshot.fault_config(),
        }
    }
}

fn should_drop_loss(frame: u32, loss_percent: u8) -> bool {
    loss_percent > 0 && (frame % 100) < u32::from(loss_percent)
}
