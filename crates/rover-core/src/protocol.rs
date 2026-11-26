use crate::state::{LinkStatus, Mode, RoverState, StatusCode};

const MAGIC: u16 = 0x52AF;
const VERSION: u8 = 1;

pub const HEADER_LEN: usize = 13;
pub const CHECKSUM_LEN: usize = 2;
pub const CONTROL_PAYLOAD_LEN: usize = 10;
pub const TELEMETRY_PAYLOAD_LEN: usize = 18;
pub const EVENT_PAYLOAD_LEN: usize = 6;
pub const CONTROL_PACKET_LEN: usize = HEADER_LEN + CONTROL_PAYLOAD_LEN + CHECKSUM_LEN;
pub const TELEMETRY_PACKET_LEN: usize = HEADER_LEN + TELEMETRY_PAYLOAD_LEN + CHECKSUM_LEN;
pub const EVENT_PACKET_LEN: usize = HEADER_LEN + EVENT_PAYLOAD_LEN + CHECKSUM_LEN;

// The current station->rover transport carries only control packets.
pub const PACKET_LEN: usize = CONTROL_PACKET_LEN;

const MAX_DELAY_MS: u16 = 1000;
const CONTROL_FLAGS_RESERVED_MASK: u8 = 0b1100_0000;
const TELEMETRY_FLAGS_RESERVED_MASK: u8 = 0b1111_1100;
const FAULT_RESERVED_MASK: u8 = 0b0111_1000;
const FAULT_ENABLED_BIT: u8 = 0b1000_0000;
const FAULT_MODE_MASK: u8 = 0b0000_0111;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[repr(u8)]
pub enum MessageType {
    Control = 1,
    Telemetry = 2,
    Event = 3,
}

impl MessageType {
    pub fn from_u8(value: u8) -> Option<Self> {
        match value {
            1 => Some(Self::Control),
            2 => Some(Self::Telemetry),
            3 => Some(Self::Event),
            _ => None,
        }
    }

    fn payload_len(self) -> usize {
        match self {
            Self::Control => CONTROL_PAYLOAD_LEN,
            Self::Telemetry => TELEMETRY_PAYLOAD_LEN,
            Self::Event => EVENT_PAYLOAD_LEN,
        }
    }

    fn packet_len(self) -> usize {
        HEADER_LEN + self.payload_len() + CHECKSUM_LEN
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[repr(u8)]
pub enum FaultMode {
    None = 0,
    Loss = 1,
    Delay = 2,
    Spoof = 3,
    Replay = 4,
    Flood = 5,
}

impl FaultMode {
    pub fn from_u8(value: u8) -> Option<Self> {
        match value {
            0 => Some(Self::None),
            1 => Some(Self::Loss),
            2 => Some(Self::Delay),
            3 => Some(Self::Spoof),
            4 => Some(Self::Replay),
            5 => Some(Self::Flood),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[repr(u8)]
pub enum EventCode {
    ObstacleDetected = 1,
    RadarScanStarted = 2,
    RadarPathChosen = 3,
    UnderAttackEntered = 4,
    SafeModeEntered = 5,
    RecoveryStarted = 6,
    RecoveryCompleted = 7,
    EstopReceived = 8,
    ReplayRejected = 9,
    TimeoutDetected = 10,
}

impl EventCode {
    pub fn from_u8(value: u8) -> Option<Self> {
        match value {
            1 => Some(Self::ObstacleDetected),
            2 => Some(Self::RadarScanStarted),
            3 => Some(Self::RadarPathChosen),
            4 => Some(Self::UnderAttackEntered),
            5 => Some(Self::SafeModeEntered),
            6 => Some(Self::RecoveryStarted),
            7 => Some(Self::RecoveryCompleted),
            8 => Some(Self::EstopReceived),
            9 => Some(Self::ReplayRejected),
            10 => Some(Self::TimeoutDetected),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct ManualDrive {
    pub throttle: i16,
    pub steering: i16,
}

impl ManualDrive {
    pub const STOP: Self = Self {
        throttle: 0,
        steering: 0,
    };

    pub fn clamped(self) -> Self {
        Self {
            throttle: self.throttle.clamp(-1000, 1000),
            steering: self.steering.clamp(-1000, 1000),
        }
    }

    pub fn is_valid(self) -> bool {
        (-1000..=1000).contains(&self.throttle) && (-1000..=1000).contains(&self.steering)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct FaultConfig {
    pub mode: FaultMode,
    pub enabled: bool,
    pub loss_percent: u8,
    pub delay_ms: u16,
}

impl Default for FaultConfig {
    fn default() -> Self {
        Self {
            mode: FaultMode::None,
            enabled: false,
            loss_percent: 0,
            delay_ms: 0,
        }
    }
}

impl FaultConfig {
    pub fn is_valid(self) -> bool {
        self.loss_percent <= 100 && self.delay_ms <= MAX_DELAY_MS
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct ControlFlags(u8);

impl ControlFlags {
    pub const NONE: Self = Self(0);
    pub const ARM: Self = Self(1 << 0);
    pub const ESTOP: Self = Self(1 << 1);
    pub const HOLD: Self = Self(1 << 2);
    pub const MANUAL: Self = Self(1 << 3);
    pub const PATROL: Self = Self(1 << 4);
    pub const CLEAR_ATTACK: Self = Self(1 << 5);

    pub fn from_bits(bits: u8) -> Result<Self, PacketError> {
        if bits & CONTROL_FLAGS_RESERVED_MASK != 0 {
            return Err(PacketError::InvalidPayload);
        }

        Ok(Self(bits))
    }

    pub fn bits(self) -> u8 {
        self.0
    }

    pub fn contains(self, flag: Self) -> bool {
        self.0 & flag.0 != 0
    }

    pub fn with(self, flag: Self) -> Self {
        Self(self.0 | flag.0)
    }

    pub fn arm(self) -> bool {
        self.contains(Self::ARM)
    }

    pub fn estop(self) -> bool {
        self.contains(Self::ESTOP)
    }

    pub fn hold(self) -> bool {
        self.contains(Self::HOLD)
    }

    pub fn manual(self) -> bool {
        self.contains(Self::MANUAL)
    }

    pub fn patrol(self) -> bool {
        self.contains(Self::PATROL)
    }

    pub fn clear_attack(self) -> bool {
        self.contains(Self::CLEAR_ATTACK)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct TelemetryFlags(u8);

impl TelemetryFlags {
    pub const NONE: Self = Self(0);
    pub const SAFE_MODE_ACTIVE: Self = Self(1 << 0);
    pub const RECOVERY_ACTIVE: Self = Self(1 << 1);

    pub fn from_bits(bits: u8) -> Result<Self, PacketError> {
        if bits & TELEMETRY_FLAGS_RESERVED_MASK != 0 {
            return Err(PacketError::InvalidPayload);
        }

        Ok(Self(bits))
    }

    pub fn bits(self) -> u8 {
        self.0
    }

    pub fn contains(self, flag: Self) -> bool {
        self.0 & flag.0 != 0
    }

    pub fn with(self, flag: Self) -> Self {
        Self(self.0 | flag.0)
    }

    pub fn safe_mode_active(self) -> bool {
        self.contains(Self::SAFE_MODE_ACTIVE)
    }

    pub fn recovery_active(self) -> bool {
        self.contains(Self::RECOVERY_ACTIVE)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct ControlPayload {
    pub mode: Mode,
    pub flags: ControlFlags,
    pub drive: ManualDrive,
    pub fault: FaultConfig,
}

impl ControlPayload {
    pub fn hold() -> Self {
        Self {
            mode: Mode::Hold,
            flags: ControlFlags::HOLD,
            drive: ManualDrive::STOP,
            fault: FaultConfig::default(),
        }
    }

    pub fn safe_stop() -> Self {
        Self {
            mode: Mode::Hold,
            flags: ControlFlags::ESTOP.with(ControlFlags::HOLD),
            drive: ManualDrive::STOP,
            fault: FaultConfig::default(),
        }
    }

    pub fn effective_mode(self) -> Mode {
        if self.flags.estop() || self.flags.hold() {
            Mode::Hold
        } else if self.flags.manual() {
            Mode::Manual
        } else if self.flags.patrol() {
            Mode::Patrol
        } else {
            self.mode
        }
    }

    pub fn estop(self) -> bool {
        self.flags.estop()
    }

    pub fn is_valid(self) -> bool {
        self.drive.is_valid() && self.fault.is_valid()
    }
}

impl Default for ControlPayload {
    fn default() -> Self {
        Self::hold()
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct TelemetryPayload {
    pub state: RoverState,
    pub mode: Mode,
    pub link_status: LinkStatus,
    pub status_code: StatusCode,
    pub threat_score: u8,
    pub flags: TelemetryFlags,
    pub front_distance_cm: u16,
    pub radar_angle_deg: i16,
    pub radar_distance_cm: u16,
    pub battery_mv: u16,
    pub last_sequence: u32,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct EventPayload {
    pub event_code: EventCode,
    pub state: RoverState,
    pub arg0: i16,
    pub arg1: u16,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct ControlPacket {
    pub sequence: u32,
    pub tick_ms: u32,
    pub payload: ControlPayload,
}

impl ControlPacket {
    pub fn safe_stop(sequence: u32, tick_ms: u32) -> Self {
        Self {
            sequence,
            tick_ms,
            payload: ControlPayload::safe_stop(),
        }
    }
}

pub type CommandPacket = ControlPacket;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct TelemetryPacket {
    pub sequence: u32,
    pub tick_ms: u32,
    pub payload: TelemetryPayload,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct EventPacket {
    pub sequence: u32,
    pub tick_ms: u32,
    pub payload: EventPayload,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum PacketError {
    BadMagic,
    UnsupportedVersion,
    BadLength,
    BadChecksum,
    InvalidMessageType,
    InvalidMode,
    InvalidFaultMode,
    InvalidRoverState,
    InvalidLinkStatus,
    InvalidStatusCode,
    InvalidEventCode,
    InvalidPayload,
}

pub fn encode_control_packet(packet: &ControlPacket) -> [u8; CONTROL_PACKET_LEN] {
    let mut out = [0u8; CONTROL_PACKET_LEN];
    write_header(
        &mut out,
        MessageType::Control,
        CONTROL_PAYLOAD_LEN,
        packet.sequence,
        packet.tick_ms,
    );
    encode_control_payload(
        packet.payload,
        &mut out[HEADER_LEN..HEADER_LEN + CONTROL_PAYLOAD_LEN],
    );
    write_checksum(&mut out);
    out
}

pub fn decode_control_packet(bytes: &[u8]) -> Result<ControlPacket, PacketError> {
    let header = decode_header(bytes, MessageType::Control)?;
    let payload = decode_control_payload(&bytes[HEADER_LEN..HEADER_LEN + CONTROL_PAYLOAD_LEN])?;

    Ok(ControlPacket {
        sequence: header.sequence,
        tick_ms: header.tick_ms,
        payload,
    })
}

pub fn encode_command_packet(packet: &CommandPacket) -> [u8; CONTROL_PACKET_LEN] {
    encode_control_packet(packet)
}

pub fn decode_command_packet(bytes: &[u8]) -> Result<CommandPacket, PacketError> {
    decode_control_packet(bytes)
}

pub fn encode_telemetry_packet(packet: &TelemetryPacket) -> [u8; TELEMETRY_PACKET_LEN] {
    let mut out = [0u8; TELEMETRY_PACKET_LEN];
    write_header(
        &mut out,
        MessageType::Telemetry,
        TELEMETRY_PAYLOAD_LEN,
        packet.sequence,
        packet.tick_ms,
    );
    encode_telemetry_payload(
        packet.payload,
        &mut out[HEADER_LEN..HEADER_LEN + TELEMETRY_PAYLOAD_LEN],
    );
    write_checksum(&mut out);
    out
}

pub fn decode_telemetry_packet(bytes: &[u8]) -> Result<TelemetryPacket, PacketError> {
    let header = decode_header(bytes, MessageType::Telemetry)?;
    let payload = decode_telemetry_payload(&bytes[HEADER_LEN..HEADER_LEN + TELEMETRY_PAYLOAD_LEN])?;

    Ok(TelemetryPacket {
        sequence: header.sequence,
        tick_ms: header.tick_ms,
        payload,
    })
}

pub fn encode_event_packet(packet: &EventPacket) -> [u8; EVENT_PACKET_LEN] {
    let mut out = [0u8; EVENT_PACKET_LEN];
    write_header(
        &mut out,
        MessageType::Event,
        EVENT_PAYLOAD_LEN,
        packet.sequence,
        packet.tick_ms,
    );
    encode_event_payload(
        packet.payload,
        &mut out[HEADER_LEN..HEADER_LEN + EVENT_PAYLOAD_LEN],
    );
    write_checksum(&mut out);
    out
}

pub fn decode_event_packet(bytes: &[u8]) -> Result<EventPacket, PacketError> {
    let header = decode_header(bytes, MessageType::Event)?;
    let payload = decode_event_payload(&bytes[HEADER_LEN..HEADER_LEN + EVENT_PAYLOAD_LEN])?;

    Ok(EventPacket {
        sequence: header.sequence,
        tick_ms: header.tick_ms,
        payload,
    })
}

fn encode_control_payload(payload: ControlPayload, out: &mut [u8]) {
    out[0] = payload.mode as u8;
    out[1] = payload.flags.bits();
    out[2..4].copy_from_slice(&payload.drive.throttle.to_le_bytes());
    out[4..6].copy_from_slice(&payload.drive.steering.to_le_bytes());
    out[6] = fault_mode_byte(payload.fault);
    out[7] = payload.fault.loss_percent;
    out[8..10].copy_from_slice(&payload.fault.delay_ms.to_le_bytes());
}

fn decode_control_payload(bytes: &[u8]) -> Result<ControlPayload, PacketError> {
    if bytes.len() != CONTROL_PAYLOAD_LEN {
        return Err(PacketError::BadLength);
    }

    let mode = Mode::from_u8(bytes[0]).ok_or(PacketError::InvalidMode)?;
    let flags = ControlFlags::from_bits(bytes[1])?;
    let throttle = i16::from_le_bytes([bytes[2], bytes[3]]);
    let steering = i16::from_le_bytes([bytes[4], bytes[5]]);
    let fault = decode_fault(bytes[6], bytes[7], u16::from_le_bytes([bytes[8], bytes[9]]))?;
    let drive = ManualDrive { throttle, steering };

    let payload = ControlPayload {
        mode,
        flags,
        drive,
        fault,
    };

    if !payload.is_valid() {
        return Err(PacketError::InvalidPayload);
    }

    Ok(payload)
}

fn encode_telemetry_payload(payload: TelemetryPayload, out: &mut [u8]) {
    out[0] = payload.state as u8;
    out[1] = payload.mode as u8;
    out[2] = payload.link_status as u8;
    out[3] = payload.status_code as u8;
    out[4] = payload.threat_score;
    out[5] = payload.flags.bits();
    out[6..8].copy_from_slice(&payload.front_distance_cm.to_le_bytes());
    out[8..10].copy_from_slice(&payload.radar_angle_deg.to_le_bytes());
    out[10..12].copy_from_slice(&payload.radar_distance_cm.to_le_bytes());
    out[12..14].copy_from_slice(&payload.battery_mv.to_le_bytes());
    out[14..18].copy_from_slice(&payload.last_sequence.to_le_bytes());
}

fn decode_telemetry_payload(bytes: &[u8]) -> Result<TelemetryPayload, PacketError> {
    if bytes.len() != TELEMETRY_PAYLOAD_LEN {
        return Err(PacketError::BadLength);
    }

    Ok(TelemetryPayload {
        state: decode_rover_state(bytes[0])?,
        mode: Mode::from_u8(bytes[1]).ok_or(PacketError::InvalidMode)?,
        link_status: LinkStatus::from_u8(bytes[2]).ok_or(PacketError::InvalidLinkStatus)?,
        status_code: StatusCode::from_u8(bytes[3]).ok_or(PacketError::InvalidStatusCode)?,
        threat_score: bytes[4],
        flags: TelemetryFlags::from_bits(bytes[5])?,
        front_distance_cm: u16::from_le_bytes([bytes[6], bytes[7]]),
        radar_angle_deg: i16::from_le_bytes([bytes[8], bytes[9]]),
        radar_distance_cm: u16::from_le_bytes([bytes[10], bytes[11]]),
        battery_mv: u16::from_le_bytes([bytes[12], bytes[13]]),
        last_sequence: u32::from_le_bytes([bytes[14], bytes[15], bytes[16], bytes[17]]),
    })
}

fn encode_event_payload(payload: EventPayload, out: &mut [u8]) {
    out[0] = payload.event_code as u8;
    out[1] = payload.state as u8;
    out[2..4].copy_from_slice(&payload.arg0.to_le_bytes());
    out[4..6].copy_from_slice(&payload.arg1.to_le_bytes());
}

fn decode_event_payload(bytes: &[u8]) -> Result<EventPayload, PacketError> {
    if bytes.len() != EVENT_PAYLOAD_LEN {
        return Err(PacketError::BadLength);
    }

    Ok(EventPayload {
        event_code: EventCode::from_u8(bytes[0]).ok_or(PacketError::InvalidEventCode)?,
        state: decode_rover_state(bytes[1])?,
        arg0: i16::from_le_bytes([bytes[2], bytes[3]]),
        arg1: u16::from_le_bytes([bytes[4], bytes[5]]),
    })
}

fn fault_mode_byte(fault: FaultConfig) -> u8 {
    let enabled = if fault.enabled { FAULT_ENABLED_BIT } else { 0 };
    enabled | (fault.mode as u8)
}

fn decode_fault(value: u8, loss_percent: u8, delay_ms: u16) -> Result<FaultConfig, PacketError> {
    if value & FAULT_RESERVED_MASK != 0 {
        return Err(PacketError::InvalidPayload);
    }

    let enabled = value & FAULT_ENABLED_BIT != 0;
    let mode = FaultMode::from_u8(value & FAULT_MODE_MASK).ok_or(PacketError::InvalidFaultMode)?;
    let fault = FaultConfig {
        mode,
        enabled,
        loss_percent,
        delay_ms,
    };

    if !fault.is_valid() {
        return Err(PacketError::InvalidPayload);
    }

    Ok(fault)
}

fn decode_rover_state(value: u8) -> Result<RoverState, PacketError> {
    match value {
        0 => Ok(RoverState::Boot),
        1 => Ok(RoverState::Ready),
        2 => Ok(RoverState::Manual),
        3 => Ok(RoverState::Patrol),
        4 => Ok(RoverState::UnderAttack),
        5 => Ok(RoverState::SafeMode),
        6 => Ok(RoverState::Recovery),
        _ => Err(PacketError::InvalidRoverState),
    }
}

#[derive(Clone, Copy)]
struct Header {
    sequence: u32,
    tick_ms: u32,
}

fn write_header(
    out: &mut [u8],
    message_type: MessageType,
    payload_len: usize,
    sequence: u32,
    tick_ms: u32,
) {
    out[0..2].copy_from_slice(&MAGIC.to_le_bytes());
    out[2] = VERSION;
    out[3] = message_type as u8;
    out[4] = payload_len as u8;
    out[5..9].copy_from_slice(&sequence.to_le_bytes());
    out[9..13].copy_from_slice(&tick_ms.to_le_bytes());
}

fn decode_header(bytes: &[u8], expected_type: MessageType) -> Result<Header, PacketError> {
    if bytes.len() != expected_type.packet_len() {
        return Err(PacketError::BadLength);
    }

    let magic = u16::from_le_bytes([bytes[0], bytes[1]]);
    if magic != MAGIC {
        return Err(PacketError::BadMagic);
    }

    if bytes[2] != VERSION {
        return Err(PacketError::UnsupportedVersion);
    }

    let message_type = MessageType::from_u8(bytes[3]).ok_or(PacketError::InvalidMessageType)?;
    if message_type != expected_type {
        return Err(PacketError::InvalidMessageType);
    }

    if usize::from(bytes[4]) != expected_type.payload_len() {
        return Err(PacketError::BadLength);
    }

    let checksum_offset = bytes.len() - CHECKSUM_LEN;
    let expected = checksum16(&bytes[..checksum_offset]);
    let actual = u16::from_le_bytes([bytes[checksum_offset], bytes[checksum_offset + 1]]);
    if actual != expected {
        return Err(PacketError::BadChecksum);
    }

    Ok(Header {
        sequence: u32::from_le_bytes([bytes[5], bytes[6], bytes[7], bytes[8]]),
        tick_ms: u32::from_le_bytes([bytes[9], bytes[10], bytes[11], bytes[12]]),
    })
}

fn write_checksum(out: &mut [u8]) {
    let checksum_offset = out.len() - CHECKSUM_LEN;
    let checksum = checksum16(&out[..checksum_offset]);
    out[checksum_offset..checksum_offset + CHECKSUM_LEN].copy_from_slice(&checksum.to_le_bytes());
}

fn checksum16(bytes: &[u8]) -> u16 {
    bytes
        .iter()
        .fold(0xA5A5u16, |acc, byte| acc.rotate_left(3) ^ u16::from(*byte))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn control_payload() -> ControlPayload {
        ControlPayload {
            mode: Mode::Manual,
            flags: ControlFlags::ARM.with(ControlFlags::MANUAL),
            drive: ManualDrive {
                throttle: 320,
                steering: -120,
            },
            fault: FaultConfig {
                mode: FaultMode::Loss,
                enabled: true,
                loss_percent: 30,
                delay_ms: 250,
            },
        }
    }

    #[test]
    fn control_packet_round_trips() {
        let packet = ControlPacket {
            sequence: 42,
            tick_ms: 1234,
            payload: control_payload(),
        };

        let encoded = encode_control_packet(&packet);
        let decoded = decode_control_packet(&encoded).unwrap();

        assert_eq!(decoded, packet);
    }

    #[test]
    fn telemetry_packet_round_trips() {
        let packet = TelemetryPacket {
            sequence: 7,
            tick_ms: 222,
            payload: TelemetryPayload {
                state: RoverState::Patrol,
                mode: Mode::Patrol,
                link_status: LinkStatus::Healthy,
                status_code: StatusCode::Patrolling,
                threat_score: 12,
                flags: TelemetryFlags::RECOVERY_ACTIVE,
                front_distance_cm: 44,
                radar_angle_deg: -30,
                radar_distance_cm: 88,
                battery_mv: 7200,
                last_sequence: 123,
            },
        };

        let encoded = encode_telemetry_packet(&packet);
        let decoded = decode_telemetry_packet(&encoded).unwrap();

        assert_eq!(decoded, packet);
    }

    #[test]
    fn event_packet_round_trips() {
        let packet = EventPacket {
            sequence: 8,
            tick_ms: 333,
            payload: EventPayload {
                event_code: EventCode::RadarPathChosen,
                state: RoverState::Recovery,
                arg0: -60,
                arg1: 92,
            },
        };

        let encoded = encode_event_packet(&packet);
        let decoded = decode_event_packet(&encoded).unwrap();

        assert_eq!(decoded, packet);
    }

    #[test]
    fn checksum_rejects_corruption() {
        let packet = ControlPacket {
            sequence: 1,
            tick_ms: 10,
            payload: ControlPayload::safe_stop(),
        };
        let mut encoded = encode_control_packet(&packet);

        encoded[13] ^= 0x55;

        assert_eq!(
            decode_control_packet(&encoded),
            Err(PacketError::BadChecksum)
        );
    }

    #[test]
    fn rejects_wrong_message_type_for_decoder() {
        let packet = EventPacket {
            sequence: 1,
            tick_ms: 10,
            payload: EventPayload {
                event_code: EventCode::TimeoutDetected,
                state: RoverState::UnderAttack,
                arg0: 0,
                arg1: 700,
            },
        };
        let encoded = encode_event_packet(&packet);

        assert_eq!(decode_control_packet(&encoded), Err(PacketError::BadLength));
    }

    #[test]
    fn rejects_wrong_payload_len() {
        let packet = ControlPacket {
            sequence: 1,
            tick_ms: 10,
            payload: control_payload(),
        };
        let mut encoded = encode_control_packet(&packet);
        encoded[4] = TELEMETRY_PAYLOAD_LEN as u8;
        write_checksum(&mut encoded);

        assert_eq!(decode_control_packet(&encoded), Err(PacketError::BadLength));
    }

    #[test]
    fn rejects_invalid_enums_and_flags() {
        let packet = ControlPacket {
            sequence: 1,
            tick_ms: 10,
            payload: control_payload(),
        };
        let mut encoded = encode_control_packet(&packet);

        encoded[13] = 99;
        write_checksum(&mut encoded);
        assert_eq!(
            decode_control_packet(&encoded),
            Err(PacketError::InvalidMode)
        );

        let mut encoded = encode_control_packet(&packet);
        encoded[14] = CONTROL_FLAGS_RESERVED_MASK;
        write_checksum(&mut encoded);
        assert_eq!(
            decode_control_packet(&encoded),
            Err(PacketError::InvalidPayload)
        );

        let mut encoded = encode_control_packet(&packet);
        encoded[19] = 6;
        write_checksum(&mut encoded);
        assert_eq!(
            decode_control_packet(&encoded),
            Err(PacketError::InvalidFaultMode)
        );
    }

    #[test]
    fn rejects_out_of_range_manual_drive_loss_and_delay() {
        let packet = ControlPacket {
            sequence: 1,
            tick_ms: 10,
            payload: control_payload(),
        };
        let mut encoded = encode_control_packet(&packet);

        encoded[15..17].copy_from_slice(&1001i16.to_le_bytes());
        write_checksum(&mut encoded);
        assert_eq!(
            decode_control_packet(&encoded),
            Err(PacketError::InvalidPayload)
        );

        let mut encoded = encode_control_packet(&packet);
        encoded[20] = 101;
        write_checksum(&mut encoded);
        assert_eq!(
            decode_control_packet(&encoded),
            Err(PacketError::InvalidPayload)
        );

        let mut encoded = encode_control_packet(&packet);
        encoded[21..23].copy_from_slice(&1001u16.to_le_bytes());
        write_checksum(&mut encoded);
        assert_eq!(
            decode_control_packet(&encoded),
            Err(PacketError::InvalidPayload)
        );
    }

    #[test]
    fn rejects_invalid_telemetry_and_event_enums() {
        let telemetry = TelemetryPacket {
            sequence: 1,
            tick_ms: 10,
            payload: TelemetryPayload {
                state: RoverState::Ready,
                mode: Mode::Hold,
                link_status: LinkStatus::Healthy,
                status_code: StatusCode::Holding,
                threat_score: 0,
                flags: TelemetryFlags::NONE,
                front_distance_cm: 0,
                radar_angle_deg: 0,
                radar_distance_cm: 0,
                battery_mv: 0,
                last_sequence: 0,
            },
        };
        let mut encoded = encode_telemetry_packet(&telemetry);
        encoded[15] = 99;
        write_checksum(&mut encoded);
        assert_eq!(
            decode_telemetry_packet(&encoded),
            Err(PacketError::InvalidLinkStatus)
        );

        let event = EventPacket {
            sequence: 1,
            tick_ms: 10,
            payload: EventPayload {
                event_code: EventCode::TimeoutDetected,
                state: RoverState::SafeMode,
                arg0: 0,
                arg1: 0,
            },
        };
        let mut encoded = encode_event_packet(&event);
        encoded[13] = 99;
        write_checksum(&mut encoded);
        assert_eq!(
            decode_event_packet(&encoded),
            Err(PacketError::InvalidEventCode)
        );
    }

    #[test]
    fn control_priority_resolves_estop_hold_manual_patrol() {
        let mut payload = control_payload();
        payload.mode = Mode::Patrol;
        payload.flags = ControlFlags::ESTOP
            .with(ControlFlags::HOLD)
            .with(ControlFlags::MANUAL)
            .with(ControlFlags::PATROL);
        assert_eq!(payload.effective_mode(), Mode::Hold);
        assert!(payload.estop());

        payload.flags = ControlFlags::HOLD
            .with(ControlFlags::MANUAL)
            .with(ControlFlags::PATROL);
        assert_eq!(payload.effective_mode(), Mode::Hold);

        payload.flags = ControlFlags::MANUAL.with(ControlFlags::PATROL);
        assert_eq!(payload.effective_mode(), Mode::Manual);

        payload.flags = ControlFlags::PATROL;
        assert_eq!(payload.effective_mode(), Mode::Patrol);

        payload.flags = ControlFlags::NONE;
        payload.mode = Mode::Manual;
        assert_eq!(payload.effective_mode(), Mode::Manual);
    }
}
