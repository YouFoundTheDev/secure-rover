use crate::state::Mode;

const MAGIC: u16 = 0x52AF;
const VERSION: u8 = 1;
const MAX_PAYLOAD_LEN: usize = 17;

pub const PACKET_LEN: usize = 23;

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

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct CommandPacket {
    pub sequence: u32,
    pub tick_ms: u32,
    pub mode: Mode,
    pub drive: ManualDrive,
    pub estop: bool,
    pub fault: FaultConfig,
}

impl CommandPacket {
    pub fn safe_stop(sequence: u32, tick_ms: u32) -> Self {
        Self {
            sequence,
            tick_ms,
            mode: Mode::Hold,
            drive: ManualDrive::STOP,
            estop: true,
            fault: FaultConfig::default(),
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum PacketError {
    BadMagic,
    UnsupportedVersion,
    BadLength,
    BadChecksum,
    InvalidMode,
    InvalidFaultMode,
    InvalidPayload,
}

pub fn encode_command_packet(packet: &CommandPacket) -> [u8; PACKET_LEN] {
    let mut out = [0u8; PACKET_LEN];

    out[0..2].copy_from_slice(&MAGIC.to_le_bytes());
    out[2] = VERSION;
    out[3] = MAX_PAYLOAD_LEN as u8;
    out[4..8].copy_from_slice(&packet.sequence.to_le_bytes());
    out[8..12].copy_from_slice(&packet.tick_ms.to_le_bytes());
    out[12] = packet.mode as u8;

    let drive = packet.drive.clamped();
    out[13..15].copy_from_slice(&drive.throttle.to_le_bytes());
    out[15..17].copy_from_slice(&drive.steering.to_le_bytes());
    out[17] = if packet.estop { 0x01 } else { 0x00 };
    out[18] = fault_flags(packet.fault);
    out[19..21].copy_from_slice(&packet.fault.delay_ms.to_le_bytes());

    let checksum = checksum16(&out[..PACKET_LEN - 2]);
    out[21..23].copy_from_slice(&checksum.to_le_bytes());
    out
}

pub fn decode_command_packet(bytes: &[u8]) -> Result<CommandPacket, PacketError> {
    if bytes.len() != PACKET_LEN {
        return Err(PacketError::BadLength);
    }

    let magic = u16::from_le_bytes([bytes[0], bytes[1]]);
    if magic != MAGIC {
        return Err(PacketError::BadMagic);
    }

    if bytes[2] != VERSION {
        return Err(PacketError::UnsupportedVersion);
    }

    if bytes[3] as usize != MAX_PAYLOAD_LEN {
        return Err(PacketError::BadLength);
    }

    let expected = checksum16(&bytes[..PACKET_LEN - 2]);
    let actual = u16::from_le_bytes([bytes[21], bytes[22]]);
    if actual != expected {
        return Err(PacketError::BadChecksum);
    }

    let mode = Mode::from_u8(bytes[12]).ok_or(PacketError::InvalidMode)?;
    let throttle = i16::from_le_bytes([bytes[13], bytes[14]]);
    let steering = i16::from_le_bytes([bytes[15], bytes[16]]);

    if !(-1000..=1000).contains(&throttle) || !(-1000..=1000).contains(&steering) {
        return Err(PacketError::InvalidPayload);
    }

    let flags = bytes[17];
    if flags & !0x01 != 0 {
        return Err(PacketError::InvalidPayload);
    }

    let fault = decode_fault_flags(bytes[18], u16::from_le_bytes([bytes[19], bytes[20]]))?;

    Ok(CommandPacket {
        sequence: u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]),
        tick_ms: u32::from_le_bytes([bytes[8], bytes[9], bytes[10], bytes[11]]),
        mode,
        drive: ManualDrive { throttle, steering },
        estop: flags & 0x01 != 0,
        fault,
    })
}

fn fault_flags(fault: FaultConfig) -> u8 {
    let enabled = if fault.enabled { 0x80 } else { 0x00 };
    let loss_bucket = (fault.loss_percent.min(100) / 10) & 0x0F;
    enabled | ((fault.mode as u8) << 4) | loss_bucket
}

fn decode_fault_flags(value: u8, delay_ms: u16) -> Result<FaultConfig, PacketError> {
    let enabled = value & 0x80 != 0;
    let mode = FaultMode::from_u8((value >> 4) & 0x07).ok_or(PacketError::InvalidFaultMode)?;
    let loss_percent = (value & 0x0F).min(10) * 10;

    Ok(FaultConfig {
        mode,
        enabled,
        loss_percent,
        delay_ms,
    })
}

fn checksum16(bytes: &[u8]) -> u16 {
    bytes
        .iter()
        .fold(0xA5A5u16, |acc, byte| acc.rotate_left(3) ^ u16::from(*byte))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_packet_round_trips() {
        let packet = CommandPacket {
            sequence: 42,
            tick_ms: 1234,
            mode: Mode::Manual,
            drive: ManualDrive {
                throttle: 320,
                steering: -120,
            },
            estop: false,
            fault: FaultConfig {
                mode: FaultMode::Loss,
                enabled: true,
                loss_percent: 30,
                delay_ms: 250,
            },
        };

        let encoded = encode_command_packet(&packet);
        let decoded = decode_command_packet(&encoded).unwrap();

        assert_eq!(decoded.sequence, packet.sequence);
        assert_eq!(decoded.tick_ms, packet.tick_ms);
        assert_eq!(decoded.mode, packet.mode);
        assert_eq!(decoded.drive, packet.drive);
        assert_eq!(decoded.estop, packet.estop);
        assert_eq!(decoded.fault.mode, packet.fault.mode);
        assert_eq!(decoded.fault.enabled, packet.fault.enabled);
        assert_eq!(decoded.fault.loss_percent, 30);
        assert_eq!(decoded.fault.delay_ms, 250);
    }

    #[test]
    fn checksum_rejects_corruption() {
        let packet = CommandPacket::safe_stop(1, 10);
        let mut encoded = encode_command_packet(&packet);

        encoded[13] ^= 0x55;

        assert_eq!(
            decode_command_packet(&encoded),
            Err(PacketError::BadChecksum)
        );
    }
}
