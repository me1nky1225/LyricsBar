//! `--diagnose` 命令行自检：必须在单实例检查之前执行，覆盖环境/任务栏/SMTC/网易云通道/取词/呈现全链路。

use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use windows::Media::Control::GlobalSystemMediaTransportControlsSessionManager;
use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_MULTITHREADED};

use crate::config::store as settings_store;
use crate::log;
use crate::lyrics::{presentation, service, LyricsRequest};
use crate::media::queue::NeteaseQueueService;
use crate::media::smtc::SmtcReader;
use crate::media::{source, MediaSnapshot};
use crate::win::dock;

const DEFAULT_TITLE: &str = "晴天";
const DEFAULT_ARTIST: &str = "周杰伦";

pub fn try_run(args: &[String]) -> bool {
    let Some(idx) = args
        .iter()
        .position(|a| a.eq_ignore_ascii_case("--diagnose"))
    else {
        return false;
    };

    let title = args
        .get(idx + 1)
        .filter(|s| !s.starts_with('-'))
        .cloned()
        .unwrap_or_else(|| DEFAULT_TITLE.to_string());
    let artist = args
        .get(idx + 2)
        .filter(|s| !s.starts_with('-'))
        .cloned()
        .unwrap_or_else(|| DEFAULT_ARTIST.to_string());

    run(&title, &artist);
    true
}

fn run(title: &str, artist: &str) {
    log::info(log::category::DIAGNOSE, "===== LyricsBar 自检开始 =====");
    log::info(
        log::category::DIAGNOSE,
        format!(
            "运行环境: Windows ({}), LyricsBar {} (Rust/Direct2D)",
            std::env::consts::ARCH,
            env!("CARGO_PKG_VERSION")
        ),
    );
    log::info(
        log::category::DIAGNOSE,
        format!("设置文件: {}", settings_store::file_path().display()),
    );

    let taskbars = dock::enumerate_taskbars();
    log::info(
        log::category::DIAGNOSE,
        format!("发现任务栏 {} 块", taskbars.len()),
    );
    for tb in &taskbars {
        log::info(
            log::category::DIAGNOSE,
            format!(
                "  - {} ({}×{}), DPI 缩放 {:.2}",
                tb.display_name(),
                tb.width,
                tb.height,
                tb.dpi_scale()
            ),
        );
    }

    // 启动 SMTC 读取一次当前会话状态
    let latest: Arc<(Mutex<Option<MediaSnapshot>>, Condvar)> =
        Arc::new((Mutex::new(None), Condvar::new()));
    let latest_cb = Arc::clone(&latest);
    let mut reader = SmtcReader::start(move |snap| {
        if let Ok(mut g) = latest_cb.0.lock() {
            *g = Some(snap);
            latest_cb.1.notify_all();
        }
    });

    let snapshot = wait_for_snapshot(&latest, Duration::from_secs(3));
    log::info(
        log::category::DIAGNOSE,
        format!(
            "媒体会话管理器: {}",
            if snapshot.is_some() { "可用" } else { "不可用/超时" }
        ),
    );

    if let Some(snap) = snapshot {
        if snap.is_connected {
            log::info(
                log::category::DIAGNOSE,
                format!(
                    "当前曲目: {} — {}（{}，{:.1}/{:.1} 秒，播放中={}）",
                    snap.title, snap.artist, snap.source_name, snap.position, snap.duration, snap.is_playing
                ),
            );
        } else {
            log::info(log::category::DIAGNOSE, "当前没有正在播放的媒体会话");
        }

        if let Some(cover) = &snap.cover {
            log::info(
                log::category::DIAGNOSE,
                format!(
                    "封面: 已读取，解码尺寸 {}×{}，原图 {} KB",
                    cover.width,
                    cover.height,
                    cover.raw_len / 1024
                ),
            );
        } else {
            log::info(
                log::category::DIAGNOSE,
                "封面: 无（播放器未提供，或读取失败）",
            );
        }

        wait_for_netease_channel(&reader, &snap);
        dump_netease_queue(&snap);
        dump_raw_timeline();
        verify_position_advance(&latest);
        if snap.is_connected && !snap.title.trim().is_empty() {
            let final_snap = latest
                .0
                .lock()
                .ok()
                .and_then(|g| g.clone())
                .unwrap_or(snap);
            diagnose_presentation(&reader, &final_snap);
        }
    } else {
        dump_raw_timeline();
    }

    reader.stop();

    log::info(
        log::category::DIAGNOSE,
        format!("开始试取歌词: {title} — {artist}"),
    );
    let settings = settings_store::current();
    let req = LyricsRequest {
        title: title.to_string(),
        artist: artist.to_string(),
        album: String::new(),
        duration_seconds: None,
        netease_song_id: None,
        playback_source_id: String::new(),
        filter_info_lines: settings.LyricsInfoLineFilterEnabled,
        artist_separators: settings.LyricsArtistSeparators.clone(),
    };
    match service::get_lyrics(&req, &settings) {
        None => {
            log::error(
                log::category::DIAGNOSE,
                "取词失败：所有来源都没有返回结果。",
            );
        }
        Some(res) => {
            let doc = &res.document;
            log::info(
                log::category::DIAGNOSE,
                format!(
                    "取词成功: 来源={}, 匹配分={}, 状态={}",
                    res.source,
                    res.match_score,
                    res.status.name()
                ),
            );
            log::info(
                log::category::DIAGNOSE,
                format!(
                    "格式={}, 同步级别={}, 行数={}",
                    doc.source_format,
                    doc.sync_type.name(),
                    doc.lines.len()
                ),
            );
            for line in doc.lines.iter().take(5) {
                log::info(
                    log::category::DIAGNOSE,
                    format!(
                        "  [{:.2}-{:.2}] {}（逐字片段 {} 个）",
                        line.start,
                        line.end,
                        line.text,
                        line.words.len()
                    ),
                );
            }
            for (i, sample) in doc.lines.iter().take(3).enumerate() {
                let following = doc.lines.get(i + 1).map(|l| l.text.as_str());
                let picked = presentation::pick_secondary(
                    &settings.LyricsSecondaryLine,
                    following,
                    sample.translation.as_deref(),
                    sample.romanization.as_deref(),
                );
                log::info(
                    log::category::DIAGNOSE,
                    format!(
                        "  第二行样例 {}: 翻译=「{}」, 音译=「{}」, 下一句=「{}」 → 选中 {}「{}」",
                        i,
                        sample.translation.as_deref().unwrap_or(""),
                        sample.romanization.as_deref().unwrap_or(""),
                        following.unwrap_or(""),
                        picked.as_ref().map_or("无", |(m, _)| m.name()),
                        picked.as_ref().map_or("", |(_, t)| t.as_str())
                    ),
                );
            }
        }
    }

    log::info(log::category::DIAGNOSE, "===== 自检结束 =====");
}

fn wait_for_snapshot(
    cell: &Arc<(Mutex<Option<MediaSnapshot>>, Condvar)>,
    timeout: Duration,
) -> Option<MediaSnapshot> {
    let Ok(mut guard) = cell.0.lock() else {
        return None;
    };
    let deadline = Instant::now() + timeout;
    while guard.is_none() {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            break;
        }
        let (g, res) = cell.1.wait_timeout(guard, left).ok()?;
        guard = g;
        if res.timed_out() && guard.is_none() {
            break;
        }
    }
    guard.clone()
}

fn wait_for_netease_channel(reader: &SmtcReader, snap: &MediaSnapshot) {
    if !source::is_netease(&snap.source_id) {
        log::info(
            log::category::DIAGNOSE,
            format!("网易云位置通道: 跳过（当前来源是{}）", snap.source_name),
        );
        return;
    }

    let pos_svc = reader.netease_position();
    let _ = pos_svc.try_get_position(&snap.source_id);

    log::info(
        log::category::DIAGNOSE,
        "网易云位置通道: 等待特征码通道（最多 5 秒）",
    );
    for attempt in 0..10 {
        if pos_svc.is_signature_channel() {
            let (dur, playing) = pos_svc.try_get_track_info().unwrap_or((0.0, false));
            log::info(
                log::category::DIAGNOSE,
                format!(
                    "网易云位置通道: 特征码通道可用（用时约 {:.1} 秒，时长 {:.1} 秒，播放状态 {}）。",
                    attempt as f64 * 0.5,
                    dur,
                    if playing { "播放中" } else { "未播放" }
                ),
            );
            return;
        }
        thread::sleep(Duration::from_millis(500));
    }

    log::info(
        log::category::DIAGNOSE,
        "网易云位置通道: 特征码通道不可用，等待内存扫描锁定位址（最多 20 秒）",
    );
    for attempt in 0..40 {
        if pos_svc.is_locked() {
            log::info(
                log::category::DIAGNOSE,
                format!(
                    "网易云位置通道: 内存扫描已锁定（用时 {:.1} 秒）",
                    attempt as f64 * 0.5
                ),
            );
            return;
        }
        thread::sleep(Duration::from_millis(500));
    }

    log::info(
        log::category::DIAGNOSE,
        "网易云位置通道: 20 秒内都没可用通道，这次会退回本地计时",
    );
}

fn dump_netease_queue(snap: &MediaSnapshot) {
    let mut q = NeteaseQueueService::new();
    match q.try_resolve_song_id(&snap.title, &snap.artist) {
        Some(id) => log::info(
            log::category::DIAGNOSE,
            format!("网易云本地队列: 命中歌曲 ID={id}，将走精确取词路径"),
        ),
        None => log::info(
            log::category::DIAGNOSE,
            "网易云本地队列: 未命中当前曲目（可能未安装网易云、未播放、或曲名不匹配）",
        ),
    }
}

fn dump_raw_timeline() {
    let com = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
    if let Some(mgr) = GlobalSystemMediaTransportControlsSessionManager::RequestAsync()
        .ok()
        .and_then(|op| op.get().ok())
    {
        if let Ok(sessions) = mgr.GetSessions() {
            let count = sessions.Size().unwrap_or(0);
            log::info(log::category::DIAGNOSE, format!("SMTC 会话数: {count}"));
            for i in 0..count {
                if let Ok(session) = sessions.GetAt(i) {
                    let app = session
                        .SourceAppUserModelId()
                        .map(|s| s.to_string_lossy())
                        .unwrap_or_default();
                    let status = session
                        .GetPlaybackInfo()
                        .ok()
                        .and_then(|p| p.PlaybackStatus().ok())
                        .map_or("Unknown".to_string(), |s| format!("{:?}", s));
                    if let Ok(tl) = session.GetTimelineProperties() {
                        let start = tl.StartTime().map(|t| t.Duration as f64 / 1e7).unwrap_or(0.0);
                        let end = tl.EndTime().map(|t| t.Duration as f64 / 1e7).unwrap_or(0.0);
                        let pos = tl.Position().map(|t| t.Duration as f64 / 1e7).unwrap_or(0.0);
                        let min_s = tl.MinSeekTime().map(|t| t.Duration as f64 / 1e7).unwrap_or(0.0);
                        let max_s = tl.MaxSeekTime().map(|t| t.Duration as f64 / 1e7).unwrap_or(0.0);
                        let updated = tl.LastUpdatedTime().map(|d| d.UniversalTime).unwrap_or(0);
                        log::info(
                            log::category::DIAGNOSE,
                            format!(
                                "  会话 {app}: 状态={status}, Start={start:.2}, End={end:.2}, Position={pos:.2}, LastUpdatedTicks={updated}, MinSeek={min_s:.2}, MaxSeek={max_s:.2}"
                            ),
                        );
                    }
                }
            }
        }
    }
    if com.is_ok() {
        unsafe { CoUninitialize() };
    }
}

fn verify_position_advance(cell: &Arc<(Mutex<Option<MediaSnapshot>>, Condvar)>) {
    log::info(log::category::DIAGNOSE, "位置推进检查（间隔 1 秒读 3 次）:");
    for i in 0..3 {
        if let Ok(g) = cell.0.lock() {
            if let Some(snap) = g.as_ref() {
                let ref_ms = snap
                    .timeline_updated_at
                    .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                    .map_or(0, |d| d.as_millis());
                log::info(
                    log::category::DIAGNOSE,
                    format!(
                        "  第 {} 次: 位置={:.2} 秒, 时长={:.2} 秒, 播放中={}, 外推基准ms={ref_ms}",
                        i + 1,
                        snap.position,
                        snap.duration,
                        snap.is_playing
                    ),
                );
            }
        }
        if i < 2 {
            thread::sleep(Duration::from_secs(1));
        }
    }
}

fn diagnose_presentation(reader: &SmtcReader, snap: &MediaSnapshot) {
    log::info(
        log::category::DIAGNOSE,
        format!("--- 呈现链路自检: {} — {} ---", snap.title, snap.artist),
    );
    let settings = settings_store::current();
    log::info(
        log::category::DIAGNOSE,
        format!(
            "设置: 歌词开关={}, 双行={}, 繁简={}, 逐字={}",
            settings.LyricsEnabled,
            settings.TwoLineLyricsEnabled,
            settings.LyricsChineseConversion.name(),
            settings.LyricsSyllableHighlightEnabled
        ),
    );

    let netease_song_id = if source::is_netease(&snap.source_id) {
        reader.netease_position().get_signature_song_id().or_else(|| {
            let mut q = NeteaseQueueService::new();
            q.try_resolve_song_id(&snap.title, &snap.artist)
        })
    } else {
        None
    };

    let req = LyricsRequest {
        title: snap.title.clone(),
        artist: snap.artist.clone(),
        album: snap.album.clone(),
        duration_seconds: (snap.duration > 0.0).then_some(snap.duration),
        netease_song_id,
        playback_source_id: snap.source_id.clone(),
        filter_info_lines: settings.LyricsInfoLineFilterEnabled,
        artist_separators: settings.LyricsArtistSeparators.clone(),
    };
    let Some(result) = service::get_lyrics(&req, &settings) else {
        log::warn(
            log::category::DIAGNOSE,
            "取词无结果：这首歌没有任何来源返回歌词。",
        );
        return;
    };

    let lines = &result.document.lines;
    log::info(
        log::category::DIAGNOSE,
        format!(
            "取词: 来源={}, 状态={}, 格式={}, 行数={}",
            result.source,
            result.status.name(),
            result.document.source_format,
            lines.len()
        ),
    );
    let mut with_lyrics = snap.clone();
    with_lyrics.lyrics = Some(Arc::new(result));
    with_lyrics.lyrics_lookup_completed = true;

    let mut cursor = presentation::LyricLineCursor::new();
    let frame = presentation::project(&with_lyrics, &settings, SystemTime::now(), Some(&mut cursor));
    log::info(
        log::category::DIAGNOSE,
        format!(
            "投影结果: IsVisible={}, 行下标={}, 当前=「{}」, 下一句=「{}」, 当前翻译=「{}」, 次句翻译=「{}」, 翻译模式={}",
            frame.is_visible,
            frame.current_line_index,
            frame.current,
            frame.next,
            frame.current_translation,
            frame.next_translation,
            frame.translation_mode
        ),
    );
    if !frame.is_visible {
        let pos = with_lyrics.extrapolated_position(SystemTime::now());
        log::warn(
            log::category::DIAGNOSE,
            format!(
                "投影为隐藏。推算位置={pos:.2} 秒，曲长={:.2} 秒。",
                with_lyrics.duration
            ),
        );
    }
}
