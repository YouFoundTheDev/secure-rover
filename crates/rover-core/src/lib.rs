#![cfg_attr(not(feature = "std"), no_std)]

pub mod protocol;
pub mod resilience;
pub mod rover;
pub mod state;

pub use protocol::{
    decode_command_packet, decode_control_packet, decode_event_packet, decode_telemetry_packet,
    encode_command_packet, encode_control_packet, encode_event_packet, encode_telemetry_packet,
    CommandPacket, ControlFlags, ControlPacket, ControlPayload, EventCode, EventPacket,
    EventPayload, FaultConfig, FaultMode, ManualDrive, MessageType, PacketError, TelemetryFlags,
    TelemetryPacket, TelemetryPayload, CHECKSUM_LEN, CONTROL_PACKET_LEN, CONTROL_PAYLOAD_LEN,
    EVENT_PACKET_LEN, EVENT_PAYLOAD_LEN, HEADER_LEN, PACKET_LEN, TELEMETRY_PACKET_LEN,
    TELEMETRY_PAYLOAD_LEN,
};
pub use resilience::{LinkMonitor, LinkPolicy, LinkReport, ThreatEvent};
pub use rover::{MotorOutput, RoverController};
pub use state::{LinkStatus, Mode, RoverState, SafetyAction, StatusCode, Telemetry};
