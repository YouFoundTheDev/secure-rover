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
#[repr(u8)]
pub enum LinkStatus {
    NoSession = 0,
    Healthy = 1,
    Degraded = 2,
    Lost = 3,
}

impl LinkStatus {
    pub fn from_u8(value: u8) -> Option<Self> {
        match value {
            0 => Some(Self::NoSession),
            1 => Some(Self::Healthy),
            2 => Some(Self::Degraded),
            3 => Some(Self::Lost),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[repr(u8)]
pub enum StatusCode {
    Idle = 0,
    Holding = 1,
    ManualControl = 2,
    Patrolling = 3,
    ObstacleDetected = 4,
    RadarScanning = 5,
    TurnChosen = 6,
    UnderAttack = 7,
    SafeMode = 8,
    Recovering = 9,
}

impl StatusCode {
    pub fn from_u8(value: u8) -> Option<Self> {
        match value {
            0 => Some(Self::Idle),
            1 => Some(Self::Holding),
            2 => Some(Self::ManualControl),
            3 => Some(Self::Patrolling),
            4 => Some(Self::ObstacleDetected),
            5 => Some(Self::RadarScanning),
            6 => Some(Self::TurnChosen),
            7 => Some(Self::UnderAttack),
            8 => Some(Self::SafeMode),
            9 => Some(Self::Recovering),
            _ => None,
        }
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
    pub link_status: LinkStatus,
    pub status_code: StatusCode,
    pub threat_score: u8,
    pub safe_mode_active: bool,
    pub recovery_active: bool,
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
            link_status: LinkStatus::NoSession,
            status_code: StatusCode::Idle,
            threat_score: 0,
            safe_mode_active: false,
            recovery_active: false,
            front_distance_cm: 0,
            radar_angle_deg: 0,
            radar_distance_cm: 0,
            battery_mv: 0,
            last_sequence: 0,
        }
    }
}
