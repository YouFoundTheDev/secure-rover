use crate::config::{
    CLEAR_THRESHOLD_CM, SCAN_ANGLES_DEG, TURN_MS_30, TURN_MS_60, TURN_MS_90,
    TURN_SIMILARITY_BAND_CM,
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum RoverState {
    Boot,
    Ready,
    Patrol,
    Scan,
    Turn,
    Safe,
}

impl RoverState {
    pub fn label(self) -> &'static str {
        match self {
            Self::Boot => "BOOT",
            Self::Ready => "READY",
            Self::Patrol => "PATROL",
            Self::Scan => "SCAN",
            Self::Turn => "TURN",
            Self::Safe => "SAFE",
        }
    }
}

#[derive(Clone, Copy, Default)]
pub struct ScanSample {
    pub angle_deg: i16,
    pub distance_cm: Option<u16>,
}

#[derive(Clone, Copy)]
pub struct DirectionDecision {
    pub target_angle_deg: i16,
    pub clearance_cm: u16,
}

pub fn empty_scan_samples() -> [ScanSample; SCAN_ANGLES_DEG.len()] {
    let mut samples = [ScanSample {
        angle_deg: 0,
        distance_cm: None,
    }; SCAN_ANGLES_DEG.len()];

    let mut i = 0;
    while i < SCAN_ANGLES_DEG.len() {
        samples[i].angle_deg = SCAN_ANGLES_DEG[i];
        i += 1;
    }

    samples
}

pub fn choose_direction(
    samples: &[ScanSample; SCAN_ANGLES_DEG.len()],
) -> Option<DirectionDecision> {
    let mut best: Option<DirectionDecision> = None;

    for sample in samples {
        let Some(clearance_cm) = sample.distance_cm else {
            continue;
        };

        if clearance_cm < CLEAR_THRESHOLD_CM {
            continue;
        }

        let candidate = DirectionDecision {
            target_angle_deg: sample.angle_deg,
            clearance_cm,
        };

        best = match best {
            None => Some(candidate),
            Some(current) => Some(pick_better_direction(current, candidate)),
        };
    }

    best
}

fn pick_better_direction(
    current: DirectionDecision,
    candidate: DirectionDecision,
) -> DirectionDecision {
    if candidate.clearance_cm > current.clearance_cm.saturating_add(TURN_SIMILARITY_BAND_CM) {
        return candidate;
    }

    if current.clearance_cm
        > candidate
            .clearance_cm
            .saturating_add(TURN_SIMILARITY_BAND_CM)
    {
        return current;
    }

    let current_abs = current.target_angle_deg.abs();
    let candidate_abs = candidate.target_angle_deg.abs();

    if candidate_abs < current_abs {
        candidate
    } else if candidate_abs > current_abs {
        current
    } else if candidate.target_angle_deg < current.target_angle_deg {
        candidate
    } else if candidate.target_angle_deg > current.target_angle_deg {
        current
    } else if candidate.clearance_cm > current.clearance_cm {
        candidate
    } else {
        current
    }
}

pub fn turn_duration_ms(angle_deg: i16) -> u64 {
    match angle_deg.abs() {
        0 => 0,
        1..=30 => TURN_MS_30,
        31..=60 => TURN_MS_60,
        _ => TURN_MS_90,
    }
}

pub fn clearance_label(distance_cm: Option<u16>) -> &'static str {
    match distance_cm {
        Some(cm) if cm >= CLEAR_THRESHOLD_CM => "CLEAR",
        Some(_) => "CLOSE",
        None => "NO ECHO",
    }
}
