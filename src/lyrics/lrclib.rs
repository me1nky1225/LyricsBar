//! LRCLIB 歌词源：必须携带约定 User-Agent 否则返回 403，不传 duration 容差字段由本地统一打分。

use serde::Deserialize;

use super::parse;
use super::score;
use super::{LyricsRequest, LyricsResult};
use crate::net::{crypto, http};

pub const SOURCE_LRCLIB: &str = "LRCLIB";

const LRCLIB_UA: &str = "Lyricify-Lyrics-Helper (https://github.com/WXRIW/Lyricify-Lyrics-Helper)";

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct LrclibItem {
    #[serde(default)]
    track_name: String,
    #[serde(default)]
    artist_name: String,
    #[serde(default)]
    album_name: String,
    #[serde(default)]
    duration: f64,
    #[serde(default)]
    instrumental: bool,
    synced_lyrics: Option<String>,
    plain_lyrics: Option<String>,
}

pub fn search_and_fetch(
    request: &LyricsRequest,
    _minimum_score: i32,
    timeout_ms: u32,
) -> Option<LyricsResult> {
    if request.title.trim().is_empty() {
        return None;
    }

    let title = score::without_translation(&request.title);
    for artist in build_artists(request) {
        let url = format!(
            "https://lrclib.net/api/search?track_name={}&artist_name={}",
            crypto::url_encode(&title),
            crypto::url_encode(&artist)
        );
        let headers = [("User-Agent", LRCLIB_UA)];
        let Ok(resp) = http::get(&url, &headers, timeout_ms) else {
            continue;
        };
        if resp.status != 200 {
            continue;
        }
        let Ok(items) = serde_json::from_str::<Vec<LrclibItem>>(&resp.text()) else {
            continue;
        };

        let mut best: Option<(LrclibItem, i32)> = None;
        for item in items {
            let s = score::calculate_score(
                request,
                &[item.track_name.clone()],
                &[item.artist_name.clone()],
                &[item.album_name.clone()],
                (item.duration > 0.0).then_some(item.duration),
            );
            if s >= score::MINIMUM_SCORE_BALANCED && best.as_ref().is_none_or(|(_, bs)| s > *bs) {
                best = Some((item, s));
            }
        }

        if let Some((cand, match_score)) = best {
            let synced = cand.synced_lyrics.as_deref().map(str::trim).unwrap_or("");
            let plain = cand.plain_lyrics.as_deref().map(str::trim).unwrap_or("");
            if cand.instrumental || (synced.is_empty() && plain.is_empty()) {
                return Some(LyricsResult::no_lyrics(SOURCE_LRCLIB, match_score));
            }
            let main = if !synced.is_empty() { synced } else { plain };
            let doc = parse::parse(
                main,
                None,
                None,
                Some(request),
                request.duration_seconds,
                request.filter_info_lines,
            );
            if !doc.lines.is_empty() {
                return Some(LyricsResult::found(SOURCE_LRCLIB, doc, match_score));
            }
        }
    }

    None
}

fn build_artists(request: &LyricsRequest) -> Vec<String> {
    if request.artist_separators.trim().is_empty() {
        return vec![score::without_translation(&request.artist)];
    }
    let split: Vec<String> = score::split_artists(&request.artist, &request.artist_separators)
        .into_iter()
        .map(|a| score::without_translation(&a))
        .collect();
    let mut out = Vec::new();
    let joined = split.join(" ");
    if !joined.trim().is_empty() {
        out.push(joined);
    }
    for a in split {
        if !a.trim().is_empty() && !out.contains(&a) {
            out.push(a);
        }
    }
    if out.is_empty() {
        out.push(String::new());
    }
    out
}
