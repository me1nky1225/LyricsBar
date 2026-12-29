//! 汽水音乐歌词源：Luna 搜索接口 + Douyin H5 曲目详情取 LRC 与中文译文。

use std::collections::HashMap;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::Deserialize;

use super::parse;
use super::score;
use super::{LyricsRequest, LyricsResult};
use crate::log;
use crate::net::{crypto, http};

pub const SOURCE_SODA: &str = "SodaMusic";

const SEARCH_UA: &str = "com.luna.music/100198030 (Linux; U; Android 13; zh_CN; Pixel 7; Build/TQ3A.230901.001; Cronet/TTNetVersion:4df3ca9d 2023-11-24 QuicVersion:0144d358 2023-03-24)";
const DETAIL_UA: &str = "LunaPC/2.1.0(12292405)";

#[derive(Deserialize)]
struct SodaSearchResp {
    #[serde(default)]
    result_groups: Vec<SodaResultGroup>,
}

#[derive(Deserialize)]
struct SodaResultGroup {
    #[serde(default)]
    data: Vec<SodaSearchItem>,
}

#[derive(Deserialize)]
struct SodaSearchItem {
    entity: Option<SodaEntity>,
}

#[derive(Deserialize)]
struct SodaEntity {
    track: Option<SodaTrack>,
}

#[derive(Deserialize)]
struct SodaTrack {
    #[serde(default)]
    id: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    artists: Vec<SodaArtist>,
    album: Option<SodaAlbum>,
    #[serde(default)]
    duration: f64,
}

#[derive(Deserialize)]
struct SodaArtist {
    #[serde(default)]
    name: String,
}

#[derive(Deserialize)]
struct SodaAlbum {
    #[serde(default)]
    name: String,
}

#[derive(Deserialize)]
struct TrackDetailResp {
    #[serde(default)]
    status_code: i32,
    track: Option<serde_json::Value>,
    lyric: Option<SodaLyricInfo>,
}

#[derive(Deserialize)]
struct SodaLyricInfo {
    #[serde(default)]
    content: String,
    #[serde(default)]
    lang_translations: HashMap<String, SodaLangTranslation>,
    translations: Option<SodaLegacyTranslations>,
}

#[derive(Deserialize)]
struct SodaLangTranslation {
    #[serde(default)]
    content: String,
}

#[derive(Deserialize)]
struct SodaLegacyTranslations {
    #[serde(default)]
    cn_translation: String,
}

pub fn search_and_fetch(
    request: &LyricsRequest,
    minimum_score: i32,
    timeout_ms: u32,
    retain_below_minimum: bool,
) -> Option<LyricsResult> {
    if request.title.trim().is_empty() || request.artist.trim().is_empty() {
        return None;
    }

    let queries = score::build_search_queries(request);
    let mut best: Option<(String, i32)> = None;
    let mut best_cand_score: Option<i32> = None;

    for query in queries {
        let tracks = search_tracks(&query, timeout_ms);
        for track in tracks {
            if track.id.trim().is_empty() {
                continue;
            }
            let artists: Vec<String> = track.artists.into_iter().map(|a| a.name).collect();
            let album = track.album.map(|a| a.name).unwrap_or_default();
            let dur_sec = if track.duration > 0.0 {
                Some(track.duration / 1000.0)
            } else {
                None
            };
            let s = score::calculate_score(request, &[track.name], &artists, &[album], dur_sec);
            best_cand_score = Some(best_cand_score.map_or(s, |prev| prev.max(s)));
            if (retain_below_minimum || s >= minimum_score)
                && best.as_ref().is_none_or(|(_, bs)| s > *bs)
            {
                best = Some((track.id, s));
            }
        }
        if best.as_ref().is_some_and(|(_, s)| *s >= minimum_score) {
            break;
        }
    }

    log::info(
        log::category::LYRICS,
        format!(
            "歌曲匹配: source={} score={} bestCandidateScore={} minimum={}",
            SOURCE_SODA,
            best.as_ref().map_or("none".to_string(), |(_, s)| s.to_string()),
            best_cand_score.map_or("none".to_string(), |s| s.to_string()),
            minimum_score
        ),
    );

    let (track_id, match_score) = best?;
    let detail = fetch_detail(&track_id, timeout_ms)?;
    if detail.status_code != 0 || detail.track.is_none() {
        return None;
    }
    let lyric = detail.lyric?;
    if lyric.content.trim().is_empty() {
        return Some(LyricsResult::no_lyrics(SOURCE_SODA, match_score));
    }

    let trans = lyric
        .lang_translations
        .get("zh")
        .map(|t| t.content.as_str())
        .filter(|s| !s.trim().is_empty())
        .or_else(|| {
            lyric
                .translations
                .as_ref()
                .map(|t| t.cn_translation.as_str())
                .filter(|s| !s.trim().is_empty())
        });

    let doc = parse::parse(
        &lyric.content,
        trans,
        None,
        Some(request),
        request.duration_seconds,
        request.filter_info_lines,
    );
    if doc.lines.is_empty() {
        None
    } else {
        Some(LyricsResult::found(SOURCE_SODA, doc, match_score))
    }
}

fn search_tracks(query: &str, timeout_ms: u32) -> Vec<SodaTrack> {
    let rticket = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(1700000000000u64, |d| d.as_millis() as u64);
    let url = format!(
        "https://api.qishui.com/luna/search/track?q={}&cursor=&search_id=&search_method=input&\
         aid=386088&app_name=luna&version_code=100198030&version_name=1.9.8&device_platform=android&\
         os_version=13&device_type=Pixel+7&device_brand=Google&channel=googleplay&\
         language=zh&region=CN&iid=7310000000000000000&device_id=7310000000000000000&\
         openudid=0000000000000000&resolution=1080*2400&dpi=420&os_api=33&ac=wifi&\
         sys_region=CN&tz_name=Asia%2FShanghai&tz_offset=28800&mcc_mnc=46000&_rticket={}",
        crypto::url_encode(query),
        rticket
    );
    let headers = [("User-Agent", SEARCH_UA)];
    let Ok(resp) = http::get(&url, &headers, timeout_ms) else {
        return Vec::new();
    };
    if resp.status != 200 {
        return Vec::new();
    }
    let Ok(parsed) = serde_json::from_str::<SodaSearchResp>(&resp.text()) else {
        return Vec::new();
    };

    let mut out = Vec::new();
    for group in parsed.result_groups {
        for item in group.data {
            if let Some(track) = item.entity.and_then(|e| e.track) {
                out.push(track);
            }
        }
    }
    out
}

fn fetch_detail(track_id: &str, timeout_ms: u32) -> Option<TrackDetailResp> {
    let url = format!(
        "https://beta-luna.douyin.com/luna/h5/seo_track?track_id={}&device_platform=web",
        crypto::url_encode(track_id)
    );
    let headers = [("User-Agent", DETAIL_UA)];
    let resp = http::get(&url, &headers, timeout_ms).ok()?;
    if resp.status != 200 {
        return None;
    }
    serde_json::from_str(&resp.text()).ok()
}
