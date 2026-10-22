#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[repr(u8)]
pub enum Mode {
    Manual = 0,
    Patrol = 1,
    Hold = 2,
}

impl Mode {
    pub fn from_u8(value: u8) -> Option<Self> {
        match value {
            0 => Some(Self::Manual),
            1 => Some(Self::Patrol),
            2 => Some(Self::Hold),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[repr(u8)]
pub enum RoverState {
    Boot = 0,
    Ready = 1,
    Manual = 2,
    Patrol = 3,
    UnderAttack = 4,
    SafeMode = 5,
    Recovery = 6,
}

impl RoverState {
    pub fn is_motion_allowed(self) -> bool {
        matches!(
            self,
            Self::Ready | Self::Manual | Self::Patrol | Self::Recovery
        )
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum SafetyAction {
    AcceptCommand,
    LimitMotion,
    StopMotors,
    EnterSafeMode,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Telemetry {
    pub state: RoverState,
    pub mode: Mode,
    pub threat_score: u8,
    pub front_distance_cm: u16,
    pub radar_angle_deg: i16,
    pub radar_distance_cm: u16,
    pub battery_mv: u16,
    pub last_sequence: u32,
}

impl Default for Telemetry {
    fn default() -> Self {
        Self {
            state: RoverState::Boot,
            mode: Mode::Hold,
            threat_score: 0,
            front_distance_cm: 0,
            radar_angle_deg: 0,
            radar_distance_cm: 0,
            battery_mv: 0,
            last_sequence: 0,
        }
    }
}
