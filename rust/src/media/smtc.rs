//! SMTC 媒体会话读取与轮询线程：250ms 播放中 / 500ms 暂停 / 1000ms 空闲。

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use windows::Media::Control::{
    GlobalSystemMediaTransportControlsSession, GlobalSystemMediaTransportControlsSessionManager,
    GlobalSystemMediaTransportControlsSessionPlaybackStatus,
};
use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_MULTITHREADED};

use super::cover::{self, DEFAULT_MAX_EDGE_PIXELS};
use super::netease_pos::NeteasePositionService;
use super::position::{
    LocalClockStandInGuard, LocalClockStandInVerdict, MemoryChannelVerdict, MemoryChannelWatchdog,
    MemoryLockSanityPolicy, MemoryLockSanityVerdict, PositionArbitrationPolicy,
    PositionDecisionReason, PositionObservation, PositionSource,
};
use super::{build_track_key, source, CoverImage, MediaSnapshot};
use crate::log;

const POLL_INTERVAL_PLAYING: Duration = Duration::from_millis(250);
const POLL_INTERVAL_PAUSED: Duration = Duration::from_millis(500);
const POLL_INTERVAL_IDLE: Duration = Duration::from_millis(1000);

const POSITION_CHANGE_EPSILON: f64 = 0.2;
const STALLED_POLL_THRESHOLD: u32 = 8;
const MAX_COVER_ATTEMPTS: u32 = 4;

/// 1601-01-01 到 1970-01-01 的 100ns tick 差。
const WINRT_UNIX_EPOCH_TICKS: i64 = 116_444_736_000_000_000;

struct LocalClockState {
    track_key: String,
    first_track_seen: bool,
    running: bool,
    started_at: Option<Instant>,
    accumulated_secs: f64,
    baseline_secs: f64,
    offset_secs: f64,
    last_reported: Option<f64>,
    stalled_polls: u32,
    last_source: PositionSource,
    arbitration: PositionArbitrationPolicy,
    memory_watchdog: MemoryChannelWatchdog,
    memory_sanity: MemoryLockSanityPolicy,
    stand_in_guard: LocalClockStandInGuard,
    last_from_signature: bool,
    using_memory_position: bool,
    last_real_position: Option<f64>,
    frozen_position: Option<f64>,
    last_resolve_at: Option<Instant>,
}

impl LocalClockState {
    fn new() -> Self {
        Self {
            track_key: String::new(),
            first_track_seen: false,
            running: false,
            started_at: None,
            accumulated_secs: 0.0,
            baseline_secs: 0.0,
            offset_secs: 0.0,
            last_reported: None,
            stalled_polls: 0,
            last_source: PositionSource::None,
            arbitration: PositionArbitrationPolicy::new(),
            memory_watchdog: MemoryChannelWatchdog::new(),
            memory_sanity: MemoryLockSanityPolicy::new(),
            stand_in_guard: LocalClockStandInGuard::new(),
            last_from_signature: false,
            using_memory_position: false,
            last_real_position: None,
            frozen_position: None,
            last_resolve_at: None,
        }
    }

    fn elapsed_secs(&self) -> f64 {
        let live = if self.running {
            self.started_at
                .map_or(0.0, |s| s.elapsed().as_secs_f64())
        } else {
            0.0
        };
        self.accumulated_secs + live
    }

    fn set_running(&mut self, playing: bool) {
        if playing == self.running {
            return;
        }
        if playing {
            self.started_at = Some(Instant::now());
            self.running = true;
        } else {
            if let Some(s) = self.started_at.take() {
                self.accumulated_secs += s.elapsed().as_secs_f64();
            }
            self.running = false;
        }
    }

    fn reset_for_track(&mut self, track_key: String) {
        self.track_key = track_key;
        self.running = false;
        self.started_at = None;
        self.accumulated_secs = 0.0;
        self.baseline_secs = 0.0;
        self.offset_secs = 0.0;
        self.last_reported = None;
        self.stalled_polls = 0;
        self.memory_watchdog.reset();
        self.stand_in_guard.reset();
        self.last_real_position = None;
        self.frozen_position = None;
    }

    fn reset_to_start(&mut self) {
        self.baseline_secs = 0.0;
        self.offset_secs = 0.0;
        self.accumulated_secs = 0.0;
        self.started_at = if self.running { Some(Instant::now()) } else { None };
        self.arbitration.reset();
        self.memory_watchdog.reset();
        self.memory_sanity.reset();
        self.stand_in_guard.reset();
        self.last_real_position = None;
        self.frozen_position = None;
    }

    fn nudge(&mut self, delta: f64) {
        self.offset_secs = (self.offset_secs + delta).max(-3600.0);
    }
}

struct CoverCacheState {
    track_key: String,
    attempts: u32,
    cover: Option<Arc<CoverImage>>,
    cover_raw: Vec<u8>,
    previous_raw: Vec<u8>,
}

impl CoverCacheState {
    fn new() -> Self {
        Self {
            track_key: String::new(),
            attempts: 0,
            cover: None,
            cover_raw: Vec::new(),
            previous_raw: Vec::new(),
        }
    }
}

struct LastPublished {
    title: String,
    artist: String,
    source_id: String,
    is_connected: bool,
    is_playing: bool,
    position: Option<f64>,
    cover_ptr: usize,
    can_skip_next: bool,
    can_skip_previous: bool,
    can_play_pause: bool,
}

impl LastPublished {
    fn new() -> Self {
        Self {
            title: String::new(),
            artist: String::new(),
            source_id: String::new(),
            is_connected: false,
            is_playing: false,
            position: None,
            cover_ptr: 0,
            can_skip_next: false,
            can_skip_previous: false,
            can_play_pause: false,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TransportCommand {
    SkipPrevious,
    TogglePlayPause,
    SkipNext,
}

impl TransportCommand {
    fn label(self) -> &'static str {
        match self {
            TransportCommand::SkipPrevious => "上一首",
            TransportCommand::TogglePlayPause => "播放/暂停",
            TransportCommand::SkipNext => "下一首",
        }
    }
}

pub struct SmtcReader {
    stop_flag: Arc<AtomicBool>,
    clock: Arc<Mutex<LocalClockState>>,
    netease_pos: Arc<NeteasePositionService>,
    cmd_queue: Arc<(Mutex<VecDeque<TransportCommand>>, Condvar)>,
    handle: Option<JoinHandle<()>>,
}

impl SmtcReader {
    pub fn start<F>(on_snapshot: F) -> Self
    where
        F: Fn(MediaSnapshot) + Send + 'static,
    {
        let stop_flag = Arc::new(AtomicBool::new(false));
        let stop_clone = Arc::clone(&stop_flag);
        let clock = Arc::new(Mutex::new(LocalClockState::new()));
        let clock_clone = Arc::clone(&clock);
        let netease_pos = Arc::new(NeteasePositionService::new());
        let np_clone = Arc::clone(&netease_pos);
        let cmd_queue = Arc::new((Mutex::new(VecDeque::new()), Condvar::new()));
        let cmd_clone = Arc::clone(&cmd_queue);

        let handle = thread::Builder::new()
            .name("smtc-poll".to_string())
            .spawn(move || {
                poll_thread(stop_clone, clock_clone, np_clone, cmd_clone, on_snapshot);
            })
            .ok();

        Self {
            stop_flag,
            clock,
            netease_pos,
            cmd_queue,
            handle,
        }
    }

    pub fn netease_position(&self) -> &Arc<NeteasePositionService> {
        &self.netease_pos
    }

    pub fn send_transport(&self, command: TransportCommand) {
        let (lock, cvar) = &*self.cmd_queue;
        if let Ok(mut q) = lock.lock() {
            q.push_back(command);
            cvar.notify_one();
        }
    }

    pub fn reset_local_clock(&self) {
        if let Ok(mut clock) = self.clock.lock() {
            clock.reset_to_start();
            log::info(log::category::MEDIA, "本地计时已复位到当前歌曲开头。");
        }
    }

    pub fn nudge_local_clock(&self, seconds: f64) {
        if let Ok(mut clock) = self.clock.lock() {
            clock.nudge(seconds);
            log::info(
                log::category::MEDIA,
                format!(
                    "本地计时已{} {:.1} 秒。",
                    if seconds > 0.0 { "快进" } else { "快退" },
                    seconds.abs()
                ),
            );
        }
    }

    pub fn stop(&mut self) {
        self.stop_flag.store(true, Ordering::SeqCst);
        self.cmd_queue.1.notify_all();
        self.netease_pos.stop();
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

impl Drop for SmtcReader {
    fn drop(&mut self) {
        self.stop();
    }
}

fn poll_thread<F>(
    stop: Arc<AtomicBool>,
    clock: Arc<Mutex<LocalClockState>>,
    netease_pos: Arc<NeteasePositionService>,
    cmd_queue: Arc<(Mutex<VecDeque<TransportCommand>>, Condvar)>,
    on_snapshot: F,
) where
    F: Fn(MediaSnapshot) + Send + 'static,
{
    let com_hr = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
    let com_initialized = com_hr.is_ok();

    let manager = match GlobalSystemMediaTransportControlsSessionManager::RequestAsync()
        .ok()
        .and_then(|op| op.get().ok())
    {
        Some(mgr) => mgr,
        None => {
            log::error(log::category::MEDIA, "无法获取系统媒体会话管理器。");
            if com_initialized {
                unsafe { CoUninitialize() };
            }
            return;
        }
    };

    let mut cover_cache = CoverCacheState::new();
    let mut last_pub = LastPublished::new();

    while !stop.load(Ordering::Relaxed) {
        drain_transport_commands(&manager, &cmd_queue);
        if stop.load(Ordering::Relaxed) {
            break;
        }

        let snapshot = read_once(&manager, &clock, &netease_pos, &mut cover_cache);
        if stop.load(Ordering::Relaxed) {
            break;
        }

        if has_published_change(&snapshot, &last_pub) {
            last_pub.title = snapshot.title.clone();
            last_pub.artist = snapshot.artist.clone();
            last_pub.source_id = snapshot.source_id.clone();
            last_pub.is_connected = snapshot.is_connected;
            last_pub.is_playing = snapshot.is_playing;
            last_pub.position = Some(snapshot.position);
            last_pub.cover_ptr = snapshot
                .cover
                .as_ref()
                .map_or(0, |c| Arc::as_ptr(c) as usize);
            last_pub.can_skip_next = snapshot.can_skip_next;
            last_pub.can_skip_previous = snapshot.can_skip_previous;
            last_pub.can_play_pause = snapshot.can_play_pause;
            on_snapshot(snapshot.clone());
        }

        let delay = if !snapshot.is_connected {
            POLL_INTERVAL_IDLE
        } else if snapshot.is_playing {
            POLL_INTERVAL_PLAYING
        } else {
            POLL_INTERVAL_PAUSED
        };

        let (lock, cvar) = &*cmd_queue;
        if let Ok(guard) = lock.lock() {
            if guard.is_empty() && !stop.load(Ordering::Relaxed) {
                let _ = cvar.wait_timeout(guard, delay);
            }
        }
    }

    if com_initialized {
        unsafe { CoUninitialize() };
    }
}

fn drain_transport_commands(
    manager: &GlobalSystemMediaTransportControlsSessionManager,
    cmd_queue: &Arc<(Mutex<VecDeque<TransportCommand>>, Condvar)>,
) {
    loop {
        let cmd = {
            let Ok(mut q) = cmd_queue.0.lock() else {
                return;
            };
            q.pop_front()
        };
        let Some(cmd) = cmd else {
            return;
        };

        let Some(session) = select_session(manager) else {
            log::warn(
                log::category::TRANSPORT,
                format!("没有可用的媒体会话，无法执行「{}」。", cmd.label()),
            );
            continue;
        };

        let source_id = session
            .SourceAppUserModelId()
            .map(|s| s.to_string_lossy())
            .unwrap_or_default();
        let accepted = match cmd {
            TransportCommand::SkipPrevious => session
                .TrySkipPreviousAsync()
                .ok()
                .and_then(|op| op.get().ok())
                .unwrap_or(false),
            TransportCommand::TogglePlayPause => session
                .TryTogglePlayPauseAsync()
                .ok()
                .and_then(|op| op.get().ok())
                .unwrap_or(false),
            TransportCommand::SkipNext => session
                .TrySkipNextAsync()
                .ok()
                .and_then(|op| op.get().ok())
                .unwrap_or(false),
        };

        if accepted {
            log::info(
                log::category::TRANSPORT,
                format!(
                    "已执行「{}」（{}）。",
                    cmd.label(),
                    source::get_display_name(&source_id)
                ),
            );
        } else {
            log::info(
                log::category::TRANSPORT,
                format!(
                    "播放器未接受「{}」操作（该播放器可能不支持切歌）。",
                    cmd.label()
                ),
            );
        }
    }
}

fn has_published_change(next: &MediaSnapshot, prev: &LastPublished) -> bool {
    let pos_moved = match prev.position {
        None => true,
        Some(p) => (next.position - p).abs() >= POSITION_CHANGE_EPSILON,
    };
    let next_cover_ptr = next.cover.as_ref().map_or(0, |c| Arc::as_ptr(c) as usize);

    next.title != prev.title
        || next.artist != prev.artist
        || next.source_id != prev.source_id
        || next.is_connected != prev.is_connected
        || next.is_playing != prev.is_playing
        || pos_moved
        || next_cover_ptr != prev.cover_ptr
        || next.can_skip_next != prev.can_skip_next
        || next.can_skip_previous != prev.can_skip_previous
        || next.can_play_pause != prev.can_play_pause
}

fn read_once(
    manager: &GlobalSystemMediaTransportControlsSessionManager,
    clock_lock: &Arc<Mutex<LocalClockState>>,
    netease_pos: &NeteasePositionService,
    cover_cache: &mut CoverCacheState,
) -> MediaSnapshot {
    let Some(session) = select_session(manager) else {
        return MediaSnapshot::disconnected();
    };

    let Ok(op) = session.TryGetMediaPropertiesAsync() else {
        return MediaSnapshot::disconnected();
    };
    let Ok(properties) = op.get() else {
        return MediaSnapshot::disconnected();
    };

    let Ok(playback) = session.GetPlaybackInfo() else {
        return MediaSnapshot::disconnected();
    };
    let Ok(timeline) = session.GetTimelineProperties() else {
        return MediaSnapshot::disconnected();
    };

    let is_playing = playback
        .PlaybackStatus()
        .map(|s| s == GlobalSystemMediaTransportControlsSessionPlaybackStatus::Playing)
        .unwrap_or(false);

    let source_id = session
        .SourceAppUserModelId()
        .map(|s| s.to_string_lossy())
        .unwrap_or_default();
    let title = properties
        .Title()
        .map(|s| s.to_string_lossy())
        .unwrap_or_default();
    let artist = properties
        .Artist()
        .map(|s| s.to_string_lossy())
        .unwrap_or_default();
    let album = properties
        .AlbumTitle()
        .map(|s| s.to_string_lossy())
        .unwrap_or_default();

    let start_sec = timeline.StartTime().map(|t| t.Duration as f64 / 1e7).unwrap_or(0.0);
    let end_sec = timeline.EndTime().map(|t| t.Duration as f64 / 1e7).unwrap_or(0.0);
    let pos_sec = timeline.Position().map(|t| t.Duration as f64 / 1e7).unwrap_or(0.0);

    let reported_duration = (end_sec - start_sec).max(0.0);
    let reported_position = (pos_sec - start_sec).clamp(
        0.0,
        if reported_duration > 0.0 {
            reported_duration
        } else {
            f64::MAX
        },
    );

    let reported_updated_at = timeline
        .LastUpdatedTime()
        .ok()
        .and_then(|dt| winrt_datetime_to_system_time(dt.UniversalTime));

    let track_key = build_track_key(&source_id, &title, &artist);
    let (position, duration, timeline_updated_at) = resolve_position(
        clock_lock,
        netease_pos,
        &source_id,
        &track_key,
        is_playing,
        reported_position,
        reported_duration,
        reported_updated_at,
    );

    let thumbnail = properties.Thumbnail().ok();
    let cover = resolve_cover_art(cover_cache, &track_key, thumbnail.as_ref());

    let playback_rate = playback
        .PlaybackRate()
        .ok()
        .and_then(|r| r.Value().ok())
        .filter(|&r| r > 0.0 && r.is_finite())
        .unwrap_or(1.0);

    let controls = playback.Controls().ok();
    let can_skip_next = controls
        .as_ref()
        .and_then(|c| c.IsNextEnabled().ok())
        .unwrap_or(false);
    let can_skip_previous = controls
        .as_ref()
        .and_then(|c| c.IsPreviousEnabled().ok())
        .unwrap_or(false);
    let can_play_pause = controls
        .as_ref()
        .and_then(|c| c.IsPlayPauseToggleEnabled().ok())
        .unwrap_or(false);

    MediaSnapshot {
        is_connected: true,
        is_playing,
        title,
        artist,
        album,
        source_name: source::get_display_name(&source_id),
        source_id,
        position,
        duration,
        playback_rate,
        timeline_updated_at,
        lyrics: None,
        lyrics_lookup_completed: false,
        cover,
        can_skip_next,
        can_skip_previous,
        can_play_pause,
    }
}

#[allow(clippy::too_many_arguments)]
fn resolve_position(
    clock_lock: &Arc<Mutex<LocalClockState>>,
    netease_pos: &NeteasePositionService,
    source_id: &str,
    track_key: &str,
    is_playing: bool,
    reported_position: f64,
    reported_duration: f64,
    reported_updated_at: Option<SystemTime>,
) -> (f64, f64, Option<SystemTime>) {
    let Ok(mut state) = clock_lock.lock() else {
        return (reported_position, reported_duration, reported_updated_at);
    };

    let track_changed = state.track_key != track_key;
    let first_track = !state.first_track_seen;
    if track_changed {
        state.first_track_seen = true;
        state.reset_for_track(track_key.to_string());
    }

    let now = Instant::now();
    let elapsed_secs = state
        .last_resolve_at
        .map_or(0.0, |prev| now.duration_since(prev).as_secs_f64())
        .clamp(0.0, 1.0);
    state.last_resolve_at = Some(now);

    let reported_advanced = state
        .last_reported
        .is_none_or(|prev| (reported_position - prev).abs() >= 0.01);

    if let Some(prev) = state.last_reported {
        if (reported_position - prev).abs() > 3.0 {
            log::info(
                log::category::MEDIA,
                format!(
                    "播放器上报的位置跳变: {:.1} 秒 → {:.1} 秒（原始值，采纳结果见后续日志）。",
                    prev, reported_position
                ),
            );
        }
    }

    state.last_reported = Some(reported_position);
    state.stalled_polls = if is_playing && !reported_advanced && reported_position > 0.0 {
        state.stalled_polls + 1
    } else {
        0
    };

    state.set_running(is_playing);
    let local_clock_pos =
        (state.elapsed_secs() + state.baseline_secs + state.offset_secs).max(0.0);

    let mem_sample = netease_pos.try_get_position(source_id);
    let mut has_memory = mem_sample.is_some();
    let (mut memory_position, memory_sampled_at) =
        mem_sample.unwrap_or((0.0, SystemTime::now()));
    let from_signature = has_memory && netease_pos.is_signature_channel();

    if from_signature != state.last_from_signature {
        state.last_from_signature = from_signature;
        state.memory_sanity.reset();
        state.memory_watchdog.reset();
    }

    if !from_signature {
        let sanity = state.memory_sanity.observe(
            track_changed && !first_track,
            has_memory,
            memory_position,
            local_clock_pos,
            is_playing,
            elapsed_secs,
        );
        if sanity != MemoryLockSanityVerdict::Ok {
            let reason = match sanity {
                MemoryLockSanityVerdict::RejectLockAgreement => format!(
                    "新锁定的位置与本地计时相差 {:.1} 秒（内存 {:.1} / 计时 {:.1}）",
                    (memory_position - local_clock_pos).abs(),
                    memory_position,
                    local_clock_pos
                ),
                MemoryLockSanityVerdict::RejectTrackReset => {
                    format!("换歌后位置未归零（{memory_position:.1} 秒）")
                }
                MemoryLockSanityVerdict::Ok => String::new(),
            };
            log::info(
                log::category::MEDIA,
                format!("网易云内存锁定未通过健全性检查：{reason}，本拍不采用，已请求重新扫描。"),
            );
            netease_pos.invalidate_channel(&reason, true);
            has_memory = false;
            memory_position = 0.0;
        }
    }

    let obs = PositionObservation {
        player_reports: reported_position > 0.0 && state.stalled_polls < STALLED_POLL_THRESHOLD,
        player_position: reported_position,
        has_memory,
        memory_position,
        local_clock_position: local_clock_pos,
        is_playing,
    };

    let decision = state.arbitration.decide(track_key, obs);
    let source_changed = decision.source != state.last_source;
    state.last_source = decision.source;

    match decision.reason {
        PositionDecisionReason::DiffersFromMemory if source_changed => {
            log::info(
                log::category::MEDIA,
                format!(
                    "播放器上报的位置与内存通道相差 {:.1} 秒（上报 {:.1} / 内存 {:.1}），采用内存值。",
                    (reported_position - memory_position).abs(),
                    reported_position,
                    memory_position
                ),
            );
        }
        PositionDecisionReason::BackwardCollapsePending if source_changed => {
            log::info(
                log::category::MEDIA,
                format!(
                    "播放器上报的位置塌回开头（{:.1} 秒），先不采纳；连续 {} 拍都报这个值才当作真实跳转。",
                    reported_position,
                    PositionArbitrationPolicy::BACKWARD_CONFIRMATION_POLLS
                ),
            );
        }
        PositionDecisionReason::BackwardCollapseConfirmed => {
            log::info(
                log::category::MEDIA,
                format!(
                    "播放器连续 {} 拍都报 {:.1} 秒，按真实跳转采纳。",
                    PositionArbitrationPolicy::BACKWARD_CONFIRMATION_POLLS,
                    reported_position
                ),
            );
        }
        PositionDecisionReason::BackwardSeek => {
            log::info(
                log::category::MEDIA,
                format!(
                    "播放器上报的位置向后跳到 {:.1} 秒（不是塌回开头的形状），按真实跳转采纳。",
                    reported_position
                ),
            );
        }
        PositionDecisionReason::ForwardSeek => {
            log::info(
                log::category::MEDIA,
                format!("播放器上报的位置向前跳到 {:.1} 秒，按真实跳转采纳。", reported_position),
            );
        }
        PositionDecisionReason::LocalClockFallback if source_changed => {
            log::info(
                log::category::MEDIA,
                format!("播放器不上报时间轴，改用本地计时：{:.1} 秒。", decision.position),
            );
        }
        _ => {}
    }

    if matches!(decision.source, PositionSource::Player | PositionSource::Memory) {
        state.last_real_position = Some(decision.position);
        if state.frozen_position.is_some() {
            state.frozen_position = None;
            state.stand_in_guard.reset();
            state.memory_watchdog.reset();
            log::info(
                log::category::MEDIA,
                format!("真实位置通道已恢复，解除本地计时冻结（{:.1} 秒）。", decision.position),
            );
        }
    }

    if state.stand_in_guard.observe(
        decision.source == PositionSource::LocalClock,
        is_playing,
        elapsed_secs,
    ) == LocalClockStandInVerdict::Freeze
        && state.frozen_position.is_none()
    {
        let pinned = state.last_real_position.unwrap_or(local_clock_pos);
        state.frozen_position = Some(pinned);
        log::info(
            log::category::MEDIA,
            format!(
                "本地计时已连续顶替 {:.0} 秒仍无真实通道，冻结播放位置（{:.1} 秒），等待通道恢复。",
                LocalClockStandInGuard::MAXIMUM_STAND_IN_SECONDS,
                pinned
            ),
        );
    }

    if matches!(decision.source, PositionSource::Player | PositionSource::Memory)
        && (decision.position - local_clock_pos).abs()
            > PositionArbitrationPolicy::DISCONTINUITY_SECONDS
    {
        state.baseline_secs = decision.position - state.elapsed_secs();
        state.offset_secs = 0.0;
    }

    // 必须在钉基线之后再喂看门狗
    let pinned_clock_pos =
        (state.elapsed_secs() + state.baseline_secs + state.offset_secs).max(0.0);
    if !from_signature
        && state.frozen_position.is_none()
        && state.memory_watchdog.observe(
            track_key,
            has_memory,
            memory_position,
            pinned_clock_pos,
            is_playing,
            elapsed_secs,
        ) == MemoryChannelVerdict::Invalidate
    {
        netease_pos.invalidate_channel("锁定后与本地计时的推进速度持续不符", true);
    }

    let sig_track = if from_signature {
        netease_pos.try_get_track_info()
    } else {
        None
    };
    let sig_dur = sig_track.map_or(0.0, |(d, _)| d);
    let sig_playing = sig_track.is_some_and(|(_, p)| p);
    let effective_duration = if sig_dur > 0.0 { sig_dur } else { reported_duration };

    if decision.source == PositionSource::Memory {
        if !state.using_memory_position {
            state.using_memory_position = true;
            log::info(
                log::category::MEDIA,
                if from_signature {
                    format!(
                        "已改用网易云播放器的位置字段（特征码通道）：{:.1} 秒，时长 {:.1} 秒，播放状态 {}。",
                        decision.position,
                        effective_duration,
                        if sig_playing { "播放中" } else { "未播放" }
                    )
                } else {
                    format!("已改用网易云进程内存中的播放位置：{:.1} 秒。", decision.position)
                },
            );
        }
        return (decision.position, effective_duration, Some(memory_sampled_at));
    }

    if state.using_memory_position {
        state.using_memory_position = false;
        log::info(log::category::MEDIA, "网易云内存位置暂时读不到，已退回本地计时。");
    }

    match decision.source {
        PositionSource::Player => {
            let reference = reported_updated_at.unwrap_or_else(SystemTime::now);
            (decision.position, effective_duration, Some(reference))
        }
        _ => {
            let stand_in_dur = if sig_dur > 0.0 {
                sig_dur
            } else if reported_duration > 0.0 && reported_position > 0.0 {
                reported_duration
            } else {
                0.0
            };
            if let Some(frozen) = state.frozen_position {
                (frozen, stand_in_dur, Some(SystemTime::now()))
            } else {
                (decision.position, stand_in_dur, Some(SystemTime::now()))
            }
        }
    }
}

fn resolve_cover_art(
    cache: &mut CoverCacheState,
    track_key: &str,
    thumbnail: Option<&windows::Storage::Streams::IRandomAccessStreamReference>,
) -> Option<Arc<CoverImage>> {
    if cache.track_key != track_key {
        cache.track_key = track_key.to_string();
        cache.cover = None;
        cache.cover_raw.clear();
        cache.attempts = 0;
    }

    if cache.cover.is_some() || cache.attempts >= MAX_COVER_ATTEMPTS {
        return cache.cover.clone();
    }

    let thumb = thumbnail?;
    cache.attempts += 1;

    let raw = cover::read_thumbnail_bytes(thumb)?;
    let same_as_prev = !cache.previous_raw.is_empty() && raw == cache.previous_raw;
    if same_as_prev && cache.attempts < MAX_COVER_ATTEMPTS {
        log::info(
            log::category::COVER,
            format!(
                "第 {} 次读到的封面与上一首相同，判定为播放器尚未换图，稍后重试。",
                cache.attempts
            ),
        );
        return None;
    }

    let decoded = cover::decode_cover_bytes(&raw, DEFAULT_MAX_EDGE_PIXELS)?;
    let kb = raw.len() / 1024;
    log::info(
        log::category::COVER,
        if same_as_prev {
            format!(
                "封面与上一首相同（同专辑曲目），已按第 {} 次重试的上限接受: {}×{}（原图 {} KB）",
                cache.attempts, decoded.width, decoded.height, kb
            )
        } else {
            format!("已读取封面: {}×{}（原图 {} KB）", decoded.width, decoded.height, kb)
        },
    );

    let arc = Arc::new(decoded);
    cache.cover = Some(Arc::clone(&arc));
    cache.cover_raw = raw.clone();
    cache.previous_raw = raw;
    Some(arc)
}

fn select_session(
    manager: &GlobalSystemMediaTransportControlsSessionManager,
) -> Option<GlobalSystemMediaTransportControlsSession> {
    let current = manager.GetCurrentSession().ok();
    if let Some(ref session) = current {
        if session_is_playing(session) {
            return current;
        }
    }

    if let Ok(sessions) = manager.GetSessions() {
        let count = sessions.Size().unwrap_or(0);
        for idx in 0..count {
            if let Ok(session) = sessions.GetAt(idx) {
                if session_is_playing(&session) {
                    return Some(session);
                }
            }
        }
    }

    current
}

fn session_is_playing(session: &GlobalSystemMediaTransportControlsSession) -> bool {
    session
        .GetPlaybackInfo()
        .ok()
        .and_then(|p| p.PlaybackStatus().ok())
        .is_some_and(|s| s == GlobalSystemMediaTransportControlsSessionPlaybackStatus::Playing)
}

fn winrt_datetime_to_system_time(universal_time: i64) -> Option<SystemTime> {
    if universal_time <= WINRT_UNIX_EPOCH_TICKS {
        return None;
    }
    let ticks_since_unix = (universal_time - WINRT_UNIX_EPOCH_TICKS) as u64;
    Some(UNIX_EPOCH + Duration::from_nanos(ticks_since_unix.saturating_mul(100)))
}
