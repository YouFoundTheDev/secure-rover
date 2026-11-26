use crate::{
    protocol::{ControlPacket, PacketError},
    state::{Mode, RoverState, SafetyAction},
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct LinkPolicy {
    pub command_timeout_ms: u32,
    pub max_sequence_gap: u32,
    pub max_command_rate_hz: u16,
    pub max_future_tick_skew_ms: u32,
    pub max_stale_tick_ms: u32,
    pub warning_score: u8,
    pub safe_score: u8,
    pub recovery_score: u8,
}

impl Default for LinkPolicy {
    fn default() -> Self {
        Self {
            command_timeout_ms: 2_500,
            max_sequence_gap: 64,
            max_command_rate_hz: 30,
            max_future_tick_skew_ms: 250,
            max_stale_tick_ms: 5_000,
            warning_score: 30,
            safe_score: 70,
            recovery_score: 10,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ThreatEvent {
    PacketError(PacketError),
    Replay,
    SequenceGap,
    CommandFlood,
    TickSkew,
    Timeout,
    EmergencyStop,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct LinkReport {
    pub state: RoverState,
    pub action: SafetyAction,
    pub threat_score: u8,
    pub event: Option<ThreatEvent>,
}

#[derive(Clone, Copy, Debug)]
pub struct LinkMonitor {
    policy: LinkPolicy,
    state: RoverState,
    mode: Mode,
    last_sequence: Option<u32>,
    last_rx_ms: Option<u32>,
    last_packet_tick_ms: Option<u32>,
    threat_score: u8,
    stable_packets: u8,
}

impl LinkMonitor {
    pub fn new(policy: LinkPolicy) -> Self {
        Self {
            policy,
            state: RoverState::Boot,
            mode: Mode::Hold,
            last_sequence: None,
            last_rx_ms: None,
            last_packet_tick_ms: None,
            threat_score: 0,
            stable_packets: 0,
        }
    }

    pub fn state(&self) -> RoverState {
        self.state
    }

    pub fn mode(&self) -> Mode {
        self.mode
    }

    pub fn threat_score(&self) -> u8 {
        self.threat_score
    }

    pub fn last_sequence(&self) -> u32 {
        self.last_sequence.unwrap_or(0)
    }

    pub fn mark_ready(&mut self) {
        if self.state == RoverState::Boot {
            self.state = RoverState::Ready;
        }
    }

    pub fn accept_packet(&mut self, packet: ControlPacket, now_ms: u32) -> LinkReport {
        self.mark_ready();

        let payload = packet.payload;
        let mode = payload.effective_mode();

        if payload.estop() {
            self.raise(100);
            self.state = RoverState::SafeMode;
            return self.report(
                SafetyAction::EnterSafeMode,
                Some(ThreatEvent::EmergencyStop),
            );
        }

        if let Some(last_packet_tick_ms) = self.last_packet_tick_ms {
            if packet.tick_ms <= last_packet_tick_ms {
                self.raise(20);
                self.state_from_score();
                return self.report(SafetyAction::StopMotors, Some(ThreatEvent::TickSkew));
            }
        }

        if let Some(last_sequence) = self.last_sequence {
            if packet.sequence <= last_sequence {
                self.raise(25);
                self.state_from_score();
                return self.report(SafetyAction::StopMotors, Some(ThreatEvent::Replay));
            }

            if packet.sequence - last_sequence > self.policy.max_sequence_gap {
                self.raise(15);
                self.state_from_score();
                self.last_sequence = Some(packet.sequence);
                return self.report(SafetyAction::LimitMotion, Some(ThreatEvent::SequenceGap));
            }
        }

        if let Some(last_rx) = self.last_rx_ms {
            let dt = now_ms.saturating_sub(last_rx);
            if dt > 0 {
                let rate_hz = 1000 / dt;
                if rate_hz > u32::from(self.policy.max_command_rate_hz) {
                    self.raise(20);
                    self.state_from_score();
                    return self.report(SafetyAction::LimitMotion, Some(ThreatEvent::CommandFlood));
                }
            }
        }

        self.last_sequence = Some(packet.sequence);
        self.last_rx_ms = Some(now_ms);
        self.last_packet_tick_ms = Some(packet.tick_ms);
        self.mode = mode;
        self.stable_packets = self.stable_packets.saturating_add(1);

        if self.stable_packets >= 3 {
            self.decay(4);
        }

        self.state_from_command(mode);
        self.report(SafetyAction::AcceptCommand, None)
    }

    pub fn reject_packet(&mut self, error: PacketError) -> LinkReport {
        self.mark_ready();
        self.raise(12);
        self.state_from_score();
        self.report(
            SafetyAction::LimitMotion,
            Some(ThreatEvent::PacketError(error)),
        )
    }

    pub fn tick(&mut self, now_ms: u32) -> LinkReport {
        self.mark_ready();

        if let Some(last_rx) = self.last_rx_ms {
            if now_ms.saturating_sub(last_rx) > self.policy.command_timeout_ms {
                self.raise(18);
                self.last_rx_ms = Some(now_ms);
                self.state_from_score();
                return self.report(SafetyAction::StopMotors, Some(ThreatEvent::Timeout));
            }
        }

        self.decay(1);
        self.state_from_score();
        self.report(current_action(self.state), None)
    }

    fn state_from_command(&mut self, mode: Mode) {
        if self.threat_score >= self.policy.safe_score {
            self.state = RoverState::SafeMode;
            return;
        }

        if self.threat_score >= self.policy.warning_score {
            self.state = RoverState::UnderAttack;
            return;
        }

        if matches!(self.state, RoverState::SafeMode | RoverState::UnderAttack)
            && self.threat_score <= self.policy.recovery_score
        {
            self.state = RoverState::Recovery;
            return;
        }

        self.state = match mode {
            Mode::Manual => RoverState::Manual,
            Mode::Patrol => RoverState::Patrol,
            Mode::Hold => RoverState::Ready,
        };
    }

    fn state_from_score(&mut self) {
        if self.threat_score >= self.policy.safe_score {
            self.state = RoverState::SafeMode;
        } else if self.threat_score >= self.policy.warning_score {
            self.state = RoverState::UnderAttack;
        } else if matches!(self.state, RoverState::SafeMode | RoverState::UnderAttack)
            && self.threat_score <= self.policy.recovery_score
        {
            self.state = RoverState::Recovery;
        } else if self.state == RoverState::Recovery {
            self.state_from_command(self.mode);
        }
    }

    fn raise(&mut self, amount: u8) {
        self.stable_packets = 0;
        self.threat_score = self.threat_score.saturating_add(amount).min(100);
    }

    fn decay(&mut self, amount: u8) {
        self.threat_score = self.threat_score.saturating_sub(amount);
    }

    fn report(&self, action: SafetyAction, event: Option<ThreatEvent>) -> LinkReport {
        LinkReport {
            state: self.state,
            action,
            threat_score: self.threat_score,
            event,
        }
    }
}

fn current_action(state: RoverState) -> SafetyAction {
    match state {
        RoverState::SafeMode => SafetyAction::EnterSafeMode,
        RoverState::UnderAttack => SafetyAction::LimitMotion,
        _ => SafetyAction::AcceptCommand,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::{ControlFlags, ControlPacket, ControlPayload, FaultConfig, ManualDrive};

    fn packet(sequence: u32, tick_ms: u32) -> ControlPacket {
        ControlPacket {
            sequence,
            tick_ms,
            payload: ControlPayload {
                mode: Mode::Manual,
                flags: ControlFlags::MANUAL,
                drive: ManualDrive {
                    throttle: 100,
                    steering: 0,
                },
                fault: FaultConfig::default(),
            },
        }
    }

    #[test]
    fn accepts_monotonic_sequences() {
        let mut monitor = LinkMonitor::new(LinkPolicy::default());

        let first = monitor.accept_packet(packet(1, 100), 100);
        let second = monitor.accept_packet(packet(2, 150), 150);

        assert_eq!(first.action, SafetyAction::AcceptCommand);
        assert_eq!(second.action, SafetyAction::AcceptCommand);
        assert_eq!(monitor.state(), RoverState::Manual);
    }

    #[test]
    fn rejects_non_monotonic_packet_tick() {
        let mut monitor = LinkMonitor::new(LinkPolicy::default());

        monitor.accept_packet(packet(1, 5_000), 100);
        let report = monitor.accept_packet(packet(2, 4_900), 150);

        assert_eq!(report.action, SafetyAction::StopMotors);
        assert_eq!(report.event, Some(ThreatEvent::TickSkew));
    }

    #[test]
    fn replay_increases_threat_score() {
        let mut monitor = LinkMonitor::new(LinkPolicy::default());

        monitor.accept_packet(packet(10, 100), 100);
        let report = monitor.accept_packet(packet(10, 140), 140);

        assert_eq!(report.event, Some(ThreatEvent::Replay));
        assert!(report.threat_score > 0);
    }

    #[test]
    fn estop_enters_safe_mode() {
        let mut monitor = LinkMonitor::new(LinkPolicy::default());

        let report = monitor.accept_packet(ControlPacket::safe_stop(1, 10), 10);

        assert_eq!(report.state, RoverState::SafeMode);
        assert_eq!(report.action, SafetyAction::EnterSafeMode);
    }

    #[test]
    fn sequence_gap_limits_motion() {
        let mut monitor = LinkMonitor::new(LinkPolicy::default());

        monitor.accept_packet(packet(1, 100), 100);
        let report = monitor.accept_packet(packet(80, 160), 160);

        assert_eq!(report.event, Some(ThreatEvent::SequenceGap));
        assert_eq!(report.action, SafetyAction::LimitMotion);
        assert!(report.threat_score > 0);
    }

    #[test]
    fn command_flood_limits_motion() {
        let mut monitor = LinkMonitor::new(LinkPolicy::default());

        monitor.accept_packet(packet(1, 100), 100);
        let report = monitor.accept_packet(packet(2, 105), 105);

        assert_eq!(report.event, Some(ThreatEvent::CommandFlood));
        assert_eq!(report.action, SafetyAction::LimitMotion);
    }

    #[test]
    fn malformed_packet_increases_threat_score() {
        let mut monitor = LinkMonitor::new(LinkPolicy::default());

        let report = monitor.reject_packet(PacketError::BadChecksum);

        assert_eq!(
            report.event,
            Some(ThreatEvent::PacketError(PacketError::BadChecksum))
        );
        assert!(report.threat_score > 0);
    }

    #[test]
    fn tick_before_any_packet_does_not_timeout() {
        let mut monitor = LinkMonitor::new(LinkPolicy::default());

        let report = monitor.tick(10_000);

        assert_eq!(report.event, None);
        assert_eq!(report.state, RoverState::Ready);
        assert_eq!(report.threat_score, 0);
    }

    #[test]
    fn timeout_after_active_packet_stops_motors() {
        let mut monitor = LinkMonitor::new(LinkPolicy::default());

        monitor.accept_packet(packet(1, 100), 100);
        let report = monitor.tick(2_700);

        assert_eq!(report.event, Some(ThreatEvent::Timeout));
        assert_eq!(report.action, SafetyAction::StopMotors);
        assert!(report.threat_score > 0);
    }

    #[test]
    fn low_threat_safe_mode_moves_through_recovery() {
        let mut monitor = LinkMonitor::new(LinkPolicy::default());
        monitor.state = RoverState::SafeMode;
        monitor.mode = Mode::Patrol;
        monitor.threat_score = monitor.policy.recovery_score;

        let report = monitor.tick(100);

        assert_eq!(report.state, RoverState::Recovery);
        assert_eq!(report.action, SafetyAction::AcceptCommand);
    }
}
