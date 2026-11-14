use crate::local_config::{
    CLEAR_THRESHOLD_CM, SCAN_ANGLES_DEG, SIDE_EXIT_BONUS_REQUIRED_CM, TURN_MS_30, TURN_MS_60,
    TURN_MS_90, TURN_SIMILARITY_BAND_CM,
};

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
    blocked_angle: Option<i16>,
    blocked_is_active: bool,
    prefer_left_on_tie: bool,
    left_blocked: bool,
    right_blocked: bool,
) -> Option<DirectionDecision> {
    if let Some(center) = center_decision(samples) {
        return Some(center);
    }

    let mut best: Option<DirectionDecision> = None;
    let mut fallback: Option<DirectionDecision> = None;

    for sample in samples {
        let Some(clearance_cm) = sample.distance_cm else {
            continue;
        };

        if clearance_cm < CLEAR_THRESHOLD_CM {
            continue;
        }

        if (sample.angle_deg < 0 && left_blocked) || (sample.angle_deg > 0 && right_blocked) {
            continue;
        }

        let candidate = DirectionDecision {
            target_angle_deg: sample.angle_deg,
            clearance_cm,
        };

        if blocked_is_active && is_similar_direction(blocked_angle, sample.angle_deg) {
            fallback = Some(match fallback {
                None => candidate,
                Some(current) => pick_better_direction(current, candidate, prefer_left_on_tie),
            });
            continue;
        }

        best = Some(match best {
            None => candidate,
            Some(current) => pick_better_direction(current, candidate, prefer_left_on_tie),
        });
    }

    best.or(fallback)
}

fn is_similar_direction(blocked_angle: Option<i16>, candidate: i16) -> bool {
    let Some(blocked) = blocked_angle else {
        return false;
    };

    (blocked - candidate).abs() <= 35
}

fn pick_better_direction(
    current: DirectionDecision,
    candidate: DirectionDecision,
    prefer_left_on_tie: bool,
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
    } else if candidate.target_angle_deg.signum() != current.target_angle_deg.signum() {
        if prefer_left_on_tie {
            if candidate.target_angle_deg < current.target_angle_deg {
                candidate
            } else {
                current
            }
        } else if candidate.target_angle_deg > current.target_angle_deg {
            candidate
        } else {
            current
        }
    } else if candidate.clearance_cm > current.clearance_cm {
        candidate
    } else {
        current
    }
}

fn center_decision(samples: &[ScanSample; SCAN_ANGLES_DEG.len()]) -> Option<DirectionDecision> {
    let center = samples
        .iter()
        .find(|sample| sample.angle_deg == 0)
        .and_then(|sample| sample.distance_cm)?;

    if center < CLEAR_THRESHOLD_CM {
        return None;
    }

    let best_side = samples
        .iter()
        .filter(|sample| sample.angle_deg != 0)
        .filter_map(|sample| sample.distance_cm)
        .max()
        .unwrap_or(0);

    if best_side > center.saturating_add(SIDE_EXIT_BONUS_REQUIRED_CM) {
        None
    } else {
        Some(DirectionDecision {
            target_angle_deg: 0,
            clearance_cm: center,
        })
    }
}

pub fn turn_duration_ms(angle_deg: i16) -> u64 {
    match angle_deg.abs() {
        0 => 0,
        1..=40 => TURN_MS_30,
        41..=75 => TURN_MS_60,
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
