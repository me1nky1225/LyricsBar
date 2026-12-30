//! 呈现投影、选行迟滞、逐字擦亮进度、第二行顺序与帧定时器启停策略。

use std::time::SystemTime;

use crate::config::settings::{AppSettings, LyricsSecondaryLineMode, LyricsSecondaryLineSettings};
use crate::media::MediaSnapshot;
use crate::render::Frame;

use super::{LyricLine, LyricWord, LyricsSyncType};

const LINE_SCAN_SECONDS_PER_CHARACTER: f64 = 0.22;
const MINIMUM_LINE_SCAN_SECONDS: f64 = 0.9;
pub const BACKWARD_SEEK_TOLERANCE_SECONDS: f64 = 0.6;

/// 选行迟滞器：行号不回退、行内擦亮位置只增不减；真回拖 > 0.6s 立即让路。
pub struct LyricLineCursor {
    track_id: String,
    line_count: isize,
    index: i32,
    line_start: f64,
    scan_seconds: f64,
}

impl LyricLineCursor {
    pub fn new() -> Self {
        Self {
            track_id: String::new(),
            line_count: -1,
            index: -1,
            line_start: 0.0,
            scan_seconds: 0.0,
        }
    }

    pub fn reset(&mut self) {
        self.track_id.clear();
        self.line_count = -1;
        self.index = -1;
        self.line_start = 0.0;
        self.scan_seconds = 0.0;
    }

    pub fn resolve(&mut self, track_id: &str, lines: &[LyricLine], position_seconds: f64) -> (i32, f64) {
        if self.line_count != lines.len() as isize || self.track_id != track_id {
            self.reset();
            self.track_id = track_id.to_string();
            self.line_count = lines.len() as isize;
        }

        let raw = find_line_index(lines, position_seconds);
        if raw != self.index {
            let rewind = raw < self.index;
            let seek_back =
                rewind && position_seconds < self.line_start - BACKWARD_SEEK_TOLERANCE_SECONDS;
            if !rewind || seek_back {
                self.index = raw;
                self.line_start = if raw >= 0 && (raw as usize) < lines.len() {
                    lines[raw as usize].start
                } else {
                    0.0
                };
                self.scan_seconds = position_seconds;
            } else if position_seconds > self.scan_seconds {
                self.scan_seconds = position_seconds;
            }
        } else if position_seconds > self.scan_seconds {
            self.scan_seconds = position_seconds;
        }

        (self.index, self.scan_seconds)
    }
}

pub fn find_line_index(lines: &[LyricLine], position_seconds: f64) -> i32 {
    let mut index = -1i32;
    for (i, line) in lines.iter().enumerate() {
        if line.start <= position_seconds {
            index = i as i32;
        } else {
            break;
        }
    }
    index
}

/// 计算当前行的逐字/合成擦亮进度（0..1）；`None` 表示不擦亮。
pub fn resolve_highlight_progress(line: &LyricLine, position_seconds: f64) -> Option<f64> {
    if !position_seconds.is_finite() {
        return None;
    }

    let usable: Vec<&LyricWord> = line
        .words
        .iter()
        .filter(|w| !w.text.is_empty() && w.end > w.start)
        .collect();
    if !usable.is_empty() {
        return resolve_word_progress(&usable, position_seconds);
    }

    if !line.start.is_finite() {
        return None;
    }
    let estimate =
        (line.text.chars().count() as f64 * LINE_SCAN_SECONDS_PER_CHARACTER).max(MINIMUM_LINE_SCAN_SECONDS);
    let span = if line.end.is_finite() && line.end > line.start {
        line.end - line.start
    } else {
        estimate
    };
    let effective = span.min(estimate);
    Some(((position_seconds - line.start) / effective).clamp(0.0, 1.0))
}

fn resolve_word_progress(words: &[&LyricWord], position_seconds: f64) -> Option<f64> {
    let total_chars: f64 = words.iter().map(|w| w.text.chars().count() as f64).sum();
    if total_chars <= 0.0 {
        return None;
    }

    if position_seconds <= words[0].start {
        return Some(0.0);
    }
    if position_seconds >= words[words.len() - 1].end {
        return Some(1.0);
    }

    let mut sung_chars = 0.0f64;
    for w in words {
        let len = w.text.chars().count() as f64;
        if position_seconds >= w.end {
            sung_chars += len;
            continue;
        }
        if position_seconds > w.start {
            sung_chars += len * (position_seconds - w.start) / (w.end - w.start);
        }
        break;
    }

    Some((sung_chars / total_chars).clamp(0.0, 1.0))
}

/// 曲目信息块的两行文本：曲名与歌手相同则丢弃歌手。
pub fn resolve_track_info_lines(snapshot: &MediaSnapshot) -> (String, String) {
    let title = snapshot.title.trim().to_string();
    let mut artist = snapshot.artist.trim().to_string();
    if !title.is_empty() && !artist.is_empty() && title.eq_ignore_ascii_case(&artist) {
        artist.clear();
    }
    (title, artist)
}

/// 进度条刻度时长（秒）：播放器上报优先，否则用末行结束时间。
pub fn resolve_duration(snapshot: &MediaSnapshot) -> f64 {
    if snapshot.duration.is_finite() && snapshot.duration > 0.0 {
        return snapshot.duration;
    }
    let Some(lyrics) = &snapshot.lyrics else {
        return 0.0;
    };
    let Some(last) = lyrics.document.lines.last() else {
        return 0.0;
    };
    if last.end.is_finite() && last.end > 0.0 {
        last.end
    } else {
        0.0
    }
}

/// 把媒体快照投影为渲染帧。
pub fn project(
    snapshot: &MediaSnapshot,
    settings: &AppSettings,
    now: SystemTime,
    cursor: Option<&mut LyricLineCursor>,
) -> Frame {
    if !settings.LyricsEnabled || !snapshot.is_connected {
        return Frame::hidden();
    }

    let track_id = snapshot.track_key();
    let lines = snapshot
        .lyrics
        .as_ref()
        .map(|r| r.document.lines.as_slice())
        .unwrap_or(&[]);

    if lines.is_empty() {
        if settings.LyricsShowTrackInfoWhenNoLyrics
            && snapshot.lyrics_lookup_completed
            && !settings.LyricsTrackInfoBlockEnabled
        {
            return build_track_info_frame(snapshot, settings, &track_id);
        }
        return Frame {
            is_visible: true,
            track_id,
            current_line_index: -1,
            current: String::new(),
            next: String::new(),
            current_translation: String::new(),
            next_translation: String::new(),
            translation_mode: false,
            line_progress: 0.0,
            word_scan_progress: None,
            is_playing: snapshot.is_playing,
        };
    }

    let sync_type = snapshot
        .lyrics
        .as_ref()
        .map_or(LyricsSyncType::Unknown, |r| r.document.sync_type);

    if sync_type == LyricsSyncType::Unsynced {
        let current_line = &lines[0];
        let next_line = lines.get(1);
        let (secondary_text, current_translation, next_translation, translation_mode) =
            resolve_secondary(settings, current_line, next_line, lines.get(2));
        return Frame {
            is_visible: true,
            track_id,
            current_line_index: 0,
            current: current_line.text.clone(),
            next: secondary_text,
            current_translation,
            next_translation,
            translation_mode,
            line_progress: 0.0,
            word_scan_progress: None,
            is_playing: snapshot.is_playing,
        };
    }

    let position = snapshot.extrapolated_position(now);
    let (raw_index, scan_seconds) = match cursor {
        Some(c) => c.resolve(&track_id, lines, position),
        None => (find_line_index(lines, position), position),
    };
    let index = if raw_index < 0 { 0usize } else { raw_index as usize };
    let index = index.min(lines.len() - 1);

    let current_line = &lines[index];
    let next_line = lines.get(index + 1);
    let following_line = lines.get(index + 2);

    let (secondary_text, current_translation, next_translation, translation_mode) =
        resolve_secondary(settings, current_line, next_line, following_line);

    let line_progress = if current_line.start.is_finite()
        && current_line.end.is_finite()
        && current_line.end > current_line.start
    {
        ((scan_seconds - current_line.start) / (current_line.end - current_line.start)).clamp(0.0, 1.0)
    } else {
        0.0
    };

    let word_scan_progress = if settings.LyricsSyllableHighlightEnabled {
        resolve_highlight_progress(current_line, scan_seconds)
    } else {
        None
    };

    let cur_conv = super::convert::convert(&current_line.text, settings.LyricsChineseConversion);
    let next_conv = super::convert::convert(&secondary_text, settings.LyricsChineseConversion);
    let cur_trans_conv = super::convert::convert(&current_translation, settings.LyricsChineseConversion);
    let next_trans_conv = super::convert::convert(&next_translation, settings.LyricsChineseConversion);

    Frame {
        is_visible: true,
        track_id,
        current_line_index: index as i32,
        current: cur_conv,
        next: next_conv,
        current_translation: cur_trans_conv,
        next_translation: next_trans_conv,
        translation_mode,
        line_progress,
        word_scan_progress,
        is_playing: snapshot.is_playing,
    }
}

fn build_track_info_frame(
    snapshot: &MediaSnapshot,
    settings: &AppSettings,
    track_id: &str,
) -> Frame {
    let title = snapshot.title.trim().to_string();
    if title.is_empty() {
        return Frame::hidden();
    }
    let artist = if settings.TwoLineLyricsEnabled {
        snapshot.artist.trim().to_string()
    } else {
        String::new()
    };
    Frame {
        is_visible: true,
        track_id: track_id.to_string(),
        current_line_index: 0,
        current: title,
        next: artist,
        current_translation: String::new(),
        next_translation: String::new(),
        translation_mode: false,
        line_progress: 0.0,
        word_scan_progress: None,
        is_playing: snapshot.is_playing,
    }
}

fn resolve_secondary(
    settings: &AppSettings,
    current: &LyricLine,
    next: Option<&LyricLine>,
    following: Option<&LyricLine>,
) -> (String, String, String, bool) {
    if !settings.TwoLineLyricsEnabled {
        return (String::new(), String::new(), String::new(), false);
    }

    let cur_sel = pick_secondary(
        &settings.LyricsSecondaryLine,
        next.map(|l| l.text.as_str()),
        current.translation.as_deref(),
        current.romanization.as_deref(),
    );
    let next_sel = next.and_then(|nl| {
        pick_secondary(
            &settings.LyricsSecondaryLine,
            following.map(|l| l.text.as_str()),
            nl.translation.as_deref(),
            nl.romanization.as_deref(),
        )
    });

    let translation_mode = matches!(
        cur_sel,
        Some((mode, _)) if mode != LyricsSecondaryLineMode::NextLine
    );
    let secondary_text = match cur_sel {
        Some((LyricsSecondaryLineMode::NextLine, ref t)) => t.clone(),
        _ => String::new(),
    };
    let current_translation = if translation_mode {
        cur_sel.map(|(_, t)| t).unwrap_or_default()
    } else {
        String::new()
    };
    let next_translation = match next_sel {
        Some((mode, t)) if mode != LyricsSecondaryLineMode::NextLine => t,
        _ => String::new(),
    };

    (
        secondary_text,
        current_translation,
        next_translation,
        translation_mode,
    )
}

pub fn pick_secondary(
    cfg: &LyricsSecondaryLineSettings,
    next_line: Option<&str>,
    translation: Option<&str>,
    romanization: Option<&str>,
) -> Option<(LyricsSecondaryLineMode, String)> {
    const DEFAULT_ORDER: [LyricsSecondaryLineMode; 3] = [
        LyricsSecondaryLineMode::Translation,
        LyricsSecondaryLineMode::Romanization,
        LyricsSecondaryLineMode::NextLine,
    ];
    let order = cfg.Order.as_deref().unwrap_or(&DEFAULT_ORDER);
    for &mode in order {
        let raw = match mode {
            LyricsSecondaryLineMode::Translation => translation,
            LyricsSecondaryLineMode::Romanization => romanization,
            _ => next_line,
        };
        if let Some(val) = raw {
            let trimmed = val.trim();
            if !trimmed.is_empty()
                && !(mode == LyricsSecondaryLineMode::Translation && trimmed == "//")
            {
                return Some((mode, val.to_string()));
            }
        }
    }
    None
}

/// 帧定时器是否需要运行：只有"播放中且有可见帧或有歌词可追"或"渲染器自身动画未收尾"时才跑，闲置即停。
pub fn should_run_timer(
    frame_visible: bool,
    media_is_playing: bool,
    lyrics_enabled: bool,
    is_connected: bool,
    loaded_line_count: usize,
    renderer_animating: bool,
) -> bool {
    if renderer_animating {
        return true;
    }
    if !media_is_playing {
        return false;
    }
    frame_visible || (lyrics_enabled && is_connected && loaded_line_count > 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cursor_hysteresis_blocks_jitter_and_allows_real_rewind() {
        let lines = vec![
            LyricLine {
                start: 1.0,
                end: 5.0,
                text: "L1".into(),
                words: vec![],
                translation: None,
                romanization: None,
                is_background: false,
            },
            LyricLine {
                start: 5.0,
                end: 10.0,
                text: "L2".into(),
                words: vec![],
                translation: None,
                romanization: None,
                is_background: false,
            },
        ];

        let mut cursor = LyricLineCursor::new();
        assert_eq!(cursor.resolve("t1", &lines, 6.0).0, 1);
        // Small jitter back before line 2 start (5.0 - 0.3 = 4.7, within 0.6s tolerance) -> holds line 1, scan holds >= 6.0
        let (idx, scan) = cursor.resolve("t1", &lines, 4.7);
        assert_eq!(idx, 1);
        assert!((scan - 6.0).abs() < 1e-6);

        // Real seek backward (> 0.6s before 5.0) -> switches back to line 0
        let (idx2, scan2) = cursor.resolve("t1", &lines, 3.0);
        assert_eq!(idx2, 0);
        assert!((scan2 - 3.0).abs() < 1e-6);
    }

    #[test]
    fn word_and_synthetic_highlight_are_linear() {
        let word_line = LyricLine {
            start: 0.0,
            end: 4.0,
            text: "abcd".into(),
            words: vec![
                LyricWord { start: 0.0, end: 2.0, text: "ab".into() },
                LyricWord { start: 2.0, end: 4.0, text: "cd".into() },
            ],
            translation: None,
            romanization: None,
            is_background: false,
        };
        assert!((resolve_highlight_progress(&word_line, 1.0).unwrap() - 0.25).abs() < 1e-6);
        assert!((resolve_highlight_progress(&word_line, 3.0).unwrap() - 0.75).abs() < 1e-6);

        let line_only = LyricLine {
            start: 0.0,
            end: 10.0,
            text: "12345".into(), // 5 * 0.22 = 1.1s effective
            words: vec![],
            translation: None,
            romanization: None,
            is_background: false,
        };
        assert!((resolve_highlight_progress(&line_only, 0.55).unwrap() - 0.5).abs() < 1e-6);
        assert!((resolve_highlight_progress(&line_only, 5.0).unwrap() - 1.0).abs() < 1e-6);
    }
}
