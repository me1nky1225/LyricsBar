//! 媒体域模型与来源格式化：SMTC 快照、封面位图、播放来源名称。

use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

pub mod activate;
pub mod cover;
pub mod netease_pos;
pub mod netease_sig;
pub mod position;
pub mod proc_mem;
pub mod queue;
pub mod smtc;
pub mod source;

/// 解码并按需缩小（最长边 ≤ 128px）后的封面像素，预乘 BGRA，可直接交给 Direct2D `CreateBitmap`。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CoverImage {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
    /// 原始封面字节（用于判断切歌后播放器是否还没换图，以及 `--diagnose` 报告尺寸）。
    pub raw_len: usize,
}

/// 媒体会话快照，与 C# 版 `MediaSnapshot` 一一对应。
#[derive(Clone, Debug)]
pub struct MediaSnapshot {
    pub is_connected: bool,
    pub is_playing: bool,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub source_id: String,
    pub source_name: String,
    pub position: f64,
    pub duration: f64,
    pub playback_rate: f64,
    /// `None` 表示不可用（如 WinRT 占位时刻 1601-01-01），不参与外推。
    pub timeline_updated_at: Option<SystemTime>,
    pub lyrics: Option<Arc<crate::lyrics::LyricsResult>>,
    pub lyrics_lookup_completed: bool,
    pub cover: Option<Arc<CoverImage>>,
    pub can_skip_next: bool,
    pub can_skip_previous: bool,
    pub can_play_pause: bool,
}

impl MediaSnapshot {
    pub fn disconnected() -> Self {
        Self {
            is_connected: false,
            is_playing: false,
            title: String::new(),
            artist: String::new(),
            album: String::new(),
            source_id: String::new(),
            source_name: String::new(),
            position: 0.0,
            duration: 0.0,
            playback_rate: 1.0,
            timeline_updated_at: None,
            lyrics: None,
            lyrics_lookup_completed: false,
            cover: None,
            can_skip_next: false,
            can_skip_previous: false,
            can_play_pause: false,
        }
    }

    /// 曲目身份：`SourceId \u001F Title \u001F Artist`（各段 Trim + 大写），与 C# `BuildTrackKey` 一致。
    pub fn track_key(&self) -> String {
        build_track_key(&self.source_id, &self.title, &self.artist)
    }

    /// 歌词缓存键：包含曲目身份、归一化专辑与取整时长（秒），避免同歌名不同版本串词。
    pub fn lyrics_cache_key(&self) -> String {
        let dur_bucket = if self.duration.is_finite() && self.duration > 0.0 {
            self.duration.round() as i64
        } else {
            0
        };
        format!(
            "{}\u{001F}{}\u{001F}{dur_bucket}",
            self.track_key(),
            self.album.trim().to_uppercase()
        )
    }

    /// 外推当前播放位置（秒），与 C# 版 `TaskbarExperiencePolicy.GetPosition` 一致。
    pub fn extrapolated_position(&self, now: SystemTime) -> f64 {
        let mut position = self.position;
        if self.is_playing {
            if let Some(updated_at) = self.timeline_updated_at {
                if updated_at > UNIX_EPOCH {
                    let elapsed = now
                        .duration_since(updated_at)
                        .unwrap_or(Duration::ZERO)
                        .as_secs_f64();
                    let rate = if self.playback_rate > 0.0 && self.playback_rate.is_finite() {
                        self.playback_rate
                    } else {
                        1.0
                    };
                    position += elapsed * rate;
                }
            }
        }

        if self.duration > 0.0 && self.duration.is_finite() {
            position.clamp(0.0, self.duration)
        } else {
            position.max(0.0)
        }
    }
}

pub fn build_track_key(source_id: &str, title: &str, artist: &str) -> String {
    format!(
        "{}\u{001F}{}\u{001F}{}",
        source_id.trim().to_ascii_uppercase(),
        title.trim().to_ascii_uppercase(),
        artist.trim().to_ascii_uppercase()
    )
}
