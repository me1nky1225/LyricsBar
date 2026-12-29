//! 播放位置仲裁策略（`PositionArbitrationPolicy`），对应 C# 版 §7.3。
//! M2 接通播放器上报与本地计时兜底；M5 将在此处接入网易云特征码/内存通道及两个看门狗。

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PositionSource {
    None,
    Player,
    Memory,
    LocalClock,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PositionDecisionReason {
    ReportedAligned,
    DiffersFromMemory,
    MemoryOnly,
    BackwardCollapsePending,
    BackwardCollapseConfirmed,
    BackwardSeek,
    ForwardSeek,
    LocalClockFallback,
}

#[derive(Clone, Copy, Debug)]
pub struct PositionObservation {
    pub player_reports: bool,
    pub player_position: f64,
    pub has_memory: bool,
    pub memory_position: f64,
    pub local_clock_position: f64,
    pub is_playing: bool,
}

#[derive(Clone, Copy, Debug)]
pub struct PositionDecision {
    pub position: f64,
    pub source: PositionSource,
    pub reason: PositionDecisionReason,
}

pub struct PositionArbitrationPolicy {
    track_key: String,
    last_adopted: Option<f64>,
    pending_collapse: Option<(f64, u32)>,
}

impl PositionArbitrationPolicy {
    pub const AGREEMENT_TOLERANCE_SECONDS: f64 = 3.0;
    pub const DISCONTINUITY_SECONDS: f64 = 3.0;
    pub const COLLAPSE_CEILING_SECONDS: f64 = 5.0;
    pub const BACKWARD_CONFIRMATION_POLLS: u32 = 3;
    pub const CONFIRMATION_TOLERANCE_SECONDS: f64 = 1.5;

    pub fn new() -> Self {
        Self {
            track_key: String::new(),
            last_adopted: None,
            pending_collapse: None,
        }
    }

    pub fn reset(&mut self) {
        self.last_adopted = None;
        self.pending_collapse = None;
    }

    pub fn decide(&mut self, track_key: &str, obs: PositionObservation) -> PositionDecision {
        if self.track_key != track_key {
            self.track_key = track_key.to_string();
            self.reset();
        }

        if obs.has_memory {
            self.pending_collapse = None;
            if !obs.player_reports {
                self.last_adopted = Some(obs.memory_position);
                return PositionDecision {
                    position: obs.memory_position,
                    source: PositionSource::Memory,
                    reason: PositionDecisionReason::MemoryOnly,
                };
            }
            if (obs.player_position - obs.memory_position).abs() <= Self::AGREEMENT_TOLERANCE_SECONDS
            {
                self.last_adopted = Some(obs.player_position);
                return PositionDecision {
                    position: obs.player_position,
                    source: PositionSource::Player,
                    reason: PositionDecisionReason::ReportedAligned,
                };
            }
            self.last_adopted = Some(obs.memory_position);
            return PositionDecision {
                position: obs.memory_position,
                source: PositionSource::Memory,
                reason: PositionDecisionReason::DiffersFromMemory,
            };
        }

        if !obs.player_reports {
            self.pending_collapse = None;
            self.last_adopted = Some(obs.local_clock_position);
            return PositionDecision {
                position: obs.local_clock_position,
                source: PositionSource::LocalClock,
                reason: PositionDecisionReason::LocalClockFallback,
            };
        }

        let Some(last) = self.last_adopted else {
            self.last_adopted = Some(obs.player_position);
            return PositionDecision {
                position: obs.player_position,
                source: PositionSource::Player,
                reason: PositionDecisionReason::ReportedAligned,
            };
        };

        let delta = obs.player_position - last;
        if !obs.is_playing || delta >= -Self::DISCONTINUITY_SECONDS {
            self.pending_collapse = None;
            let reason = if delta > Self::DISCONTINUITY_SECONDS {
                PositionDecisionReason::ForwardSeek
            } else {
                PositionDecisionReason::ReportedAligned
            };
            self.last_adopted = Some(obs.player_position);
            return PositionDecision {
                position: obs.player_position,
                source: PositionSource::Player,
                reason,
            };
        }

        // 向后跳且旧 > 5s 而新 ≤ 5s：疑似网易云塌回开头的脏值，连续 3 拍确认才放行。
        if last > Self::COLLAPSE_CEILING_SECONDS
            && obs.player_position <= Self::COLLAPSE_CEILING_SECONDS
        {
            let count = match self.pending_collapse {
                Some((anchor, c))
                    if (obs.player_position - anchor).abs()
                        <= Self::CONFIRMATION_TOLERANCE_SECONDS =>
                {
                    c + 1
                }
                _ => 1,
            };

            if count >= Self::BACKWARD_CONFIRMATION_POLLS {
                self.pending_collapse = None;
                self.last_adopted = Some(obs.player_position);
                return PositionDecision {
                    position: obs.player_position,
                    source: PositionSource::Player,
                    reason: PositionDecisionReason::BackwardCollapseConfirmed,
                };
            }

            self.pending_collapse = Some((obs.player_position, count));
            return PositionDecision {
                position: obs.local_clock_position,
                source: PositionSource::LocalClock,
                reason: PositionDecisionReason::BackwardCollapsePending,
            };
        }

        self.pending_collapse = None;
        self.last_adopted = Some(obs.player_position);
        PositionDecision {
            position: obs.player_position,
            source: PositionSource::Player,
            reason: PositionDecisionReason::BackwardSeek,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MemoryChannelVerdict {
    Ok,
    Invalidate,
}

/// 内存通道推进速度看门狗：在 10 秒窗口内对比内存推进与本地计时推进，差超过 5 秒即判作废。
pub struct MemoryChannelWatchdog {
    track_key: String,
    window_open: bool,
    window_elapsed: f64,
    memory_at_start: f64,
    clock_at_start: f64,
}

impl MemoryChannelWatchdog {
    pub const WINDOW_SECONDS: f64 = 10.0;
    pub const RATE_TOLERANCE_SECONDS: f64 = 5.0;

    pub fn new() -> Self {
        Self {
            track_key: String::new(),
            window_open: false,
            window_elapsed: 0.0,
            memory_at_start: 0.0,
            clock_at_start: 0.0,
        }
    }

    pub fn reset(&mut self) {
        self.track_key.clear();
        self.window_open = false;
        self.window_elapsed = 0.0;
        self.memory_at_start = 0.0;
        self.clock_at_start = 0.0;
    }

    pub fn observe(
        &mut self,
        track_key: &str,
        has_memory: bool,
        memory_position: f64,
        local_clock_position: f64,
        is_playing: bool,
        elapsed_seconds: f64,
    ) -> MemoryChannelVerdict {
        let usable =
            is_playing && has_memory && memory_position.is_finite() && local_clock_position.is_finite();
        if !usable {
            self.track_key = track_key.to_string();
            self.window_open = false;
            self.window_elapsed = 0.0;
            return MemoryChannelVerdict::Ok;
        }

        if !self.window_open || self.track_key != track_key {
            self.track_key = track_key.to_string();
            self.window_open = true;
            self.window_elapsed = 0.0;
            self.memory_at_start = memory_position;
            self.clock_at_start = local_clock_position;
            return MemoryChannelVerdict::Ok;
        }

        self.window_elapsed += elapsed_seconds.max(0.0);
        if self.window_elapsed < Self::WINDOW_SECONDS {
            return MemoryChannelVerdict::Ok;
        }

        let memory_advance = memory_position - self.memory_at_start;
        let clock_advance = local_clock_position - self.clock_at_start;
        self.window_open = false;
        self.window_elapsed = 0.0;

        if (memory_advance - clock_advance).abs() > Self::RATE_TOLERANCE_SECONDS {
            MemoryChannelVerdict::Invalidate
        } else {
            MemoryChannelVerdict::Ok
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MemoryLockSanityVerdict {
    Ok,
    RejectLockAgreement,
    RejectTrackReset,
}

/// 内存锁定的健全性策略：拦截"全局计时器"锁（新锁相差 > 900s，或换歌后 3s 宽限仍 > 20s）。
pub struct MemoryLockSanityPolicy {
    channel_was_available: bool,
    track_reset_armed: bool,
    track_reset_elapsed: f64,
}

impl MemoryLockSanityPolicy {
    pub const LOCK_AGREEMENT_SECONDS: f64 = 900.0;
    pub const TRACK_RESET_CEILING_SECONDS: f64 = 20.0;
    pub const TRACK_RESET_GRACE_SECONDS: f64 = 3.0;
    pub const TRACK_RESET_MAX_WAIT_SECONDS: f64 = 10.0;

    pub fn new() -> Self {
        Self {
            channel_was_available: false,
            track_reset_armed: false,
            track_reset_elapsed: 0.0,
        }
    }

    pub fn reset(&mut self) {
        self.channel_was_available = false;
        self.track_reset_armed = false;
        self.track_reset_elapsed = 0.0;
    }

    pub fn observe(
        &mut self,
        arm_track_reset: bool,
        has_memory: bool,
        memory_position: f64,
        local_clock_position: f64,
        is_playing: bool,
        elapsed_seconds: f64,
    ) -> MemoryLockSanityVerdict {
        if arm_track_reset {
            self.track_reset_armed = true;
            self.track_reset_elapsed = 0.0;
        }

        let became_available = has_memory && !self.channel_was_available;
        self.channel_was_available = has_memory;

        if became_available
            && memory_position.is_finite()
            && local_clock_position.is_finite()
            && (memory_position - local_clock_position).abs() > Self::LOCK_AGREEMENT_SECONDS
        {
            return MemoryLockSanityVerdict::RejectLockAgreement;
        }

        if !self.track_reset_armed {
            return MemoryLockSanityVerdict::Ok;
        }

        self.track_reset_elapsed += elapsed_seconds.max(0.0);

        if has_memory
            && memory_position.is_finite()
            && memory_position <= Self::TRACK_RESET_CEILING_SECONDS
        {
            self.track_reset_armed = false;
            return MemoryLockSanityVerdict::Ok;
        }

        if !is_playing || self.track_reset_elapsed < Self::TRACK_RESET_GRACE_SECONDS {
            return MemoryLockSanityVerdict::Ok;
        }

        if has_memory
            && memory_position.is_finite()
            && memory_position > Self::TRACK_RESET_CEILING_SECONDS
        {
            self.track_reset_armed = false;
            return MemoryLockSanityVerdict::RejectTrackReset;
        }

        if self.track_reset_elapsed >= Self::TRACK_RESET_MAX_WAIT_SECONDS {
            self.track_reset_armed = false;
        }

        MemoryLockSanityVerdict::Ok
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LocalClockStandInVerdict {
    Continue,
    Freeze,
}

/// 本地计时连续顶替超过 30 秒则冻结在最近一次真实位置，避免无边界漂移。
pub struct LocalClockStandInGuard {
    stand_in_seconds: f64,
}

impl LocalClockStandInGuard {
    pub const MAXIMUM_STAND_IN_SECONDS: f64 = 30.0;

    pub fn new() -> Self {
        Self {
            stand_in_seconds: 0.0,
        }
    }

    pub fn reset(&mut self) {
        self.stand_in_seconds = 0.0;
    }

    pub fn observe(
        &mut self,
        is_standing_in: bool,
        is_playing: bool,
        elapsed_seconds: f64,
    ) -> LocalClockStandInVerdict {
        if !is_standing_in || !is_playing {
            self.stand_in_seconds = 0.0;
            return LocalClockStandInVerdict::Continue;
        }

        self.stand_in_seconds += elapsed_seconds.max(0.0);
        if self.stand_in_seconds >= Self::MAXIMUM_STAND_IN_SECONDS {
            LocalClockStandInVerdict::Freeze
        } else {
            LocalClockStandInVerdict::Continue
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn memory_channel_watchdog_detects_rate_drift_over_window() {
        let mut wd = MemoryChannelWatchdog::new();
        assert_eq!(wd.observe("t1", true, 10.0, 10.0, true, 0.5), MemoryChannelVerdict::Ok);
        // Frozen memory at 10.0 while clock advances 10s -> diff 10 > 5 -> Invalidate
        assert_eq!(wd.observe("t1", true, 10.0, 20.0, true, 10.0), MemoryChannelVerdict::Invalidate);
    }

    #[test]
    fn memory_lock_sanity_rejects_global_timer_on_agreement_and_reset() {
        let mut sp = MemoryLockSanityPolicy::new();
        // Fresh lock 4800s vs local clock 5s -> RejectLockAgreement
        assert_eq!(
            sp.observe(false, true, 4800.0, 5.0, true, 0.25),
            MemoryLockSanityVerdict::RejectLockAgreement
        );

        let mut sp2 = MemoryLockSanityPolicy::new();
        assert_eq!(sp2.observe(true, true, 120.0, 120.0, true, 0.25), MemoryLockSanityVerdict::Ok);
        assert_eq!(sp2.observe(false, true, 123.5, 3.5, true, 3.5), MemoryLockSanityVerdict::RejectTrackReset);
    }

    #[test]
    fn stand_in_guard_freezes_after_30_seconds() {
        let mut guard = LocalClockStandInGuard::new();
        assert_eq!(guard.observe(true, true, 29.0), LocalClockStandInVerdict::Continue);
        assert_eq!(guard.observe(true, true, 1.0), LocalClockStandInVerdict::Freeze);
        assert_eq!(guard.observe(false, true, 0.5), LocalClockStandInVerdict::Continue);
    }

    #[test]
    fn arbitration_ignores_single_collapse_and_prefers_memory() {
        let mut arb = PositionArbitrationPolicy::new();
        let d1 = arb.decide(
            "t1",
            PositionObservation {
                player_reports: true,
                player_position: 100.0,
                has_memory: false,
                memory_position: 0.0,
                local_clock_position: 5.0,
                is_playing: true,
            },
        );
        assert_eq!(d1.source, PositionSource::Player);

        // Collapse to 0.5s -> pending -> local clock
        let d2 = arb.decide(
            "t1",
            PositionObservation {
                player_reports: true,
                player_position: 0.5,
                has_memory: false,
                memory_position: 0.0,
                local_clock_position: 100.5,
                is_playing: true,
            },
        );
        assert_eq!(d2.source, PositionSource::LocalClock);
        assert_eq!(d2.reason, PositionDecisionReason::BackwardCollapsePending);

        // Differs from memory -> picks memory
        let d3 = arb.decide(
            "t1",
            PositionObservation {
                player_reports: true,
                player_position: 1.0,
                has_memory: true,
                memory_position: 101.0,
                local_clock_position: 101.0,
                is_playing: true,
            },
        );
        assert_eq!(d3.source, PositionSource::Memory);
    }
}
