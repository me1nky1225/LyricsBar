//! 五源取词服务编排：优先源单路直探（达提前结束阈值即返回）+ 备用源并发竞速 + 严格度裁决。

use std::time::{Duration, Instant};

use crate::config::settings::{AppSettings, LyricsMatchStrictness};
use crate::log;

use super::{kugou, lrclib, netease, qq, soda, LyricsRequest, LyricsResult};

pub const DEFAULT_CATALOG_ORDER: &[&str] = &[
    netease::SOURCE_NETEASE,
    netease::SOURCE_NETEASE_SEARCH,
    lrclib::SOURCE_LRCLIB,
    qq::SOURCE_QQ,
    kugou::SOURCE_KUGOU,
    soda::SOURCE_SODA,
];

const PER_SOURCE_BUDGET_MS: u64 = 6000;
const TOTAL_BUDGET_MS: u64 = 12000;

pub fn minimum_score(strictness: LyricsMatchStrictness) -> i32 {
    match strictness {
        LyricsMatchStrictness::Lenient => 50,
        LyricsMatchStrictness::Strict => 75,
        _ => super::score::MINIMUM_SCORE_BALANCED,
    }
}

pub fn preferred_early_exit_score(strictness: LyricsMatchStrictness) -> i32 {
    match strictness {
        LyricsMatchStrictness::Lenient => 70,
        LyricsMatchStrictness::Strict => 90,
        _ => 80,
    }
}

pub fn is_current_playback_source(playback_source_id: &str, lyrics_source_id: &str) -> bool {
    if playback_source_id.trim().is_empty() {
        return false;
    }
    let lower = playback_source_id.to_lowercase();
    let markers: &[&str] = match lyrics_source_id {
        qq::SOURCE_QQ => &["qqmusic"],
        netease::SOURCE_NETEASE | netease::SOURCE_NETEASE_SEARCH => {
            &["cloudmusic", "netease", "163music"]
        }
        kugou::SOURCE_KUGOU => &["kugou", "kgmusic"],
        soda::SOURCE_SODA => &["sodamusic", "汽水音乐"],
        _ => &[],
    };
    markers.iter().any(|m| lower.contains(m))
}

/// 媒体来源准入策略（对应 C# `LyricsMediaEligibilityPolicy`）。
pub fn should_fetch_for_source(source_id: &str, allow_browser_and_video: bool) -> bool {
    if allow_browser_and_video || source_id.trim().is_empty() {
        return true;
    }

    const BROWSER_MARKERS: &[&str] = &[
        "chrome",
        "msedge",
        "microsoftedge",
        "firefox",
        "brave",
        "opera",
        "vivaldi",
        "chromium",
        "arc.exe",
        "thebrowser",
        "qqbrowser",
        "360se",
        "sogouexplorer",
        "ucbrowser",
        "maxthon",
        "liebao",
    ];
    const VIDEO_MARKERS: &[&str] = &[
        "bilibili",
        "哔哩哔哩",
        "嗶哩嗶哩",
        "douyin",
        "抖音",
        "tiktok",
        "youtube",
        "iqiyi",
        "爱奇艺",
        "愛奇藝",
        "qqlive",
        "腾讯视频",
        "騰訊視頻",
        "youku",
        "优酷",
        "優酷",
        "mangotv",
        "mgtv",
        "netflix",
        "potplayer",
        "vlc",
        "mpv.exe",
        "mpc-hc",
        "mpc-be",
    ];

    let lower = source_id.to_lowercase();
    !BROWSER_MARKERS.iter().any(|m| lower.contains(m))
        && !VIDEO_MARKERS.iter().any(|m| lower.contains(m))
}

fn resolve_active_sources(settings: &AppSettings) -> Vec<&'static str> {
    match &settings.LyricsSource.EnabledSourceIds {
        None => DEFAULT_CATALOG_ORDER.to_vec(),
        Some(ids) if ids.is_empty() => Vec::new(),
        Some(ids) => {
            let mut active = Vec::new();
            for id in ids {
                if let Some(&known) = DEFAULT_CATALOG_ORDER.iter().find(|&&k| k == id) {
                    if !active.contains(&known) {
                        active.push(known);
                    }
                }
            }
            active
        }
    }
}

pub fn plan_sources<'a>(
    active: &[&'a str],
    playback_source_id: &str,
) -> (Option<&'a str>, Vec<&'a str>) {
    let preferred = active
        .iter()
        .copied()
        .find(|s| is_current_playback_source(playback_source_id, s))
        .or_else(|| active.iter().copied().find(|&s| s == qq::SOURCE_QQ));
    let fallbacks = active
        .iter()
        .copied()
        .filter(|&s| Some(s) != preferred)
        .collect();
    (preferred, fallbacks)
}

fn catalog_rank(source: &str) -> usize {
    DEFAULT_CATALOG_ORDER
        .iter()
        .position(|&s| s == source)
        .unwrap_or(usize::MAX)
}

pub fn select_best_result(
    candidates: Vec<Option<LyricsResult>>,
    preferred: Option<LyricsResult>,
    current_playback: Option<LyricsResult>,
    minimum: i32,
) -> Option<LyricsResult> {
    if let Some(pb) = current_playback {
        if pb.match_score >= minimum {
            return Some(pb);
        }
    }

    let mut accepted: Vec<LyricsResult> = preferred
        .into_iter()
        .chain(candidates.into_iter().flatten())
        .filter(|r| r.match_score >= minimum)
        .collect();

    accepted.sort_by(|a, b| {
        b.match_score
            .cmp(&a.match_score)
            .then_with(|| catalog_rank(&a.source).cmp(&catalog_rank(&b.source)))
    });
    accepted.into_iter().next()
}

fn run_single_provider(
    source_name: &str,
    request: &LyricsRequest,
    min_score: i32,
    timeout_ms: u32,
) -> Option<LyricsResult> {
    let result = match source_name {
        netease::SOURCE_NETEASE => {
            let song_id = request
                .netease_song_id
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())?;
            netease::fetch_by_id(song_id, netease::SOURCE_NETEASE, request, timeout_ms)
        }
        netease::SOURCE_NETEASE_SEARCH => {
            netease::search_and_fetch(request, min_score, timeout_ms)
        }
        qq::SOURCE_QQ => qq::search_and_fetch(request, min_score, timeout_ms),
        kugou::SOURCE_KUGOU => {
            let retain = is_current_playback_source(&request.playback_source_id, kugou::SOURCE_KUGOU);
            kugou::search_and_fetch(request, min_score, timeout_ms, retain)
        }
        soda::SOURCE_SODA => {
            let retain = is_current_playback_source(&request.playback_source_id, soda::SOURCE_SODA);
            soda::search_and_fetch(request, min_score, timeout_ms, retain)
        }
        lrclib::SOURCE_LRCLIB => lrclib::search_and_fetch(request, min_score, timeout_ms),
        _ => None,
    };

    log::info(
        log::category::LYRICS,
        format!(
            "来源取词结果: source={} status={} score={}",
            source_name,
            result
                .as_ref()
                .map_or("FailedOrUnmatched", |r| r.status.name()),
            result
                .as_ref()
                .map_or("none".to_string(), |r| r.match_score.to_string())
        ),
    );
    result
}

fn remaining_budget_ms(started: Instant) -> u32 {
    let total = Duration::from_millis(TOTAL_BUDGET_MS);
    let elapsed = started.elapsed();
    if elapsed >= total {
        return 0;
    }
    let rem = (total - elapsed).as_millis() as u64;
    rem.min(PER_SOURCE_BUDGET_MS) as u32
}

/// 按当前设置执行取词：先优先源，未达提前结束门槛再并发请求其余已启用源。
pub fn get_lyrics(request: &LyricsRequest, settings: &AppSettings) -> Option<LyricsResult> {
    let started = Instant::now();
    let min_score = minimum_score(settings.LyricsMatchStrictness);
    let early_exit_score = preferred_early_exit_score(settings.LyricsMatchStrictness);

    let effective_request = LyricsRequest {
        filter_info_lines: settings.LyricsInfoLineFilterEnabled,
        artist_separators: settings.LyricsArtistSeparators.clone(),
        ..request.clone()
    };

    let active = resolve_active_sources(settings);
    let (preferred_src, fallback_srcs) = plan_sources(&active, &effective_request.playback_source_id);

    let mut preferred_result: Option<LyricsResult> = None;
    let mut current_playback_result: Option<LyricsResult> = None;

    if let Some(pref) = preferred_src {
        let budget = remaining_budget_ms(started);
        if budget > 0 {
            let res = run_single_provider(pref, &effective_request, min_score, budget);
            if res
                .as_ref()
                .is_some_and(|r| r.match_score >= early_exit_score)
            {
                return log_final(res, started, min_score);
            }
            if is_current_playback_source(&effective_request.playback_source_id, pref) {
                current_playback_result = res.clone();
            }
            preferred_result = res;
        }
    }

    let budget = remaining_budget_ms(started);
    let mut fallback_results: Vec<(String, Option<LyricsResult>)> = Vec::new();
    if budget > 0 && !fallback_srcs.is_empty() {
        std::thread::scope(|scope| {
            let handles: Vec<_> = fallback_srcs
                .iter()
                .map(|&src| {
                    let req = &effective_request;
                    scope.spawn(move || (src, run_single_provider(src, req, min_score, budget)))
                })
                .collect();
            for handle in handles {
                if let Ok((src, res)) = handle.join() {
                    fallback_results.push((src.to_string(), res));
                }
            }
        });
    }

    if current_playback_result.is_none() {
        for (src, res) in &fallback_results {
            if is_current_playback_source(&effective_request.playback_source_id, src) {
                current_playback_result = res.clone();
                break;
            }
        }
    }

    let candidates: Vec<Option<LyricsResult>> =
        fallback_results.into_iter().map(|(_, r)| r).collect();
    let final_res = select_best_result(
        candidates,
        preferred_result,
        current_playback_result,
        min_score,
    );
    log_final(final_res, started, min_score)
}

fn log_final(
    result: Option<LyricsResult>,
    started: Instant,
    min_score: i32,
) -> Option<LyricsResult> {
    log::info(
        log::category::LYRICS,
        format!(
            "取词结束: source={} score={} status={} minimum={} elapsed={}ms",
            result.as_ref().map_or("none", |r| r.source.as_str()),
            result
                .as_ref()
                .map_or("none".to_string(), |r| r.match_score.to_string()),
            result
                .as_ref()
                .map_or("FailedOrUnmatched", |r| r.status.name()),
            min_score,
            started.elapsed().as_millis()
        ),
    );
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lyrics::LyricDocument;

    #[test]
    fn retrieval_policy_prefers_current_player_then_qqmusic() {
        let (pref, fallbacks) = plan_sources(DEFAULT_CATALOG_ORDER, "cloudmusic.exe");
        assert_eq!(pref, Some(netease::SOURCE_NETEASE));
        assert!(!fallbacks.contains(&netease::SOURCE_NETEASE));

        let (pref2, _) = plan_sources(DEFAULT_CATALOG_ORDER, "Spotify.exe");
        assert_eq!(pref2, Some(qq::SOURCE_QQ));

        let (pref3, _) = plan_sources(
            &[netease::SOURCE_NETEASE_SEARCH, qq::SOURCE_QQ],
            "cloudmusic.exe",
        );
        assert_eq!(pref3, Some(netease::SOURCE_NETEASE_SEARCH));
    }

    #[test]
    fn selection_drops_below_minimum_and_prefers_playback_over_higher_fallback() {
        let mk = |src: &str, score: i32| LyricsResult::found(src, LyricDocument::empty(), score);

        // Current playback >= minimum beats higher fallback
        let picked = select_best_result(
            vec![Some(mk("QQMusic", 98))],
            Some(mk("Netease", 65)),
            Some(mk("Netease", 65)),
            60,
        );
        assert_eq!(picked.unwrap().source, "Netease");

        // All below minimum -> None
        let dropped = select_best_result(
            vec![Some(mk("QQMusic", 59))],
            Some(mk("LRCLIB", 55)),
            None,
            60,
        );
        assert!(dropped.is_none());
    }
}
