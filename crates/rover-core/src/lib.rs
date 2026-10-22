#![cfg_attr(not(feature = "std"), no_std)]

pub mod protocol;
pub mod resilience;
pub mod rover;
pub mod state;

pub use protocol::{
    decode_command_packet, encode_command_packet, CommandPacket, FaultConfig, FaultMode,
    ManualDrive, PacketError, PACKET_LEN,
};
pub use resilience::{LinkMonitor, LinkPolicy, LinkReport, ThreatEvent};
pub use rover::{MotorOutput, RoverController};
pub use state::{Mode, RoverState, SafetyAction, Telemetry};
