//! 网易云音乐取词与搜索：weapi 双 AES + RSA、eapi AES-ECB，并发请求新旧双端点并按 `NetEaseLyricMerge` 合并。

use std::time::{SystemTime, UNIX_EPOCH};

use serde::Deserialize;

use super::parse::{self, RawFormat};
use super::score;
use super::{LyricsRequest, LyricsResult};
use crate::log;
use crate::net::{crypto, http};

pub const SOURCE_NETEASE: &str = "Netease";
pub const SOURCE_NETEASE_SEARCH: &str = "NeteaseSearch";

const PRESET_KEY: &[u8; 16] = b"0CoJUm6Qyw8W8jud";
const WEAPI_IV: &[u8; 16] = b"0102030405060708";
const BASE62: &[u8; 62] = b"abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789";
const RSA_MODULUS: &str = "00e0b509f6259df8642dbc35662901477df22677ec152b5ff68ace615bb7b725152b3ab17a876aea8a5aa76d2e417629ec4ee341f56135fccf695280104e0312ecbda92557c93870114af6c9d05c4f7f0c3685b7a46bee255932575cce10b424d813cfe4875d3e82047b97ddef52741d546b8e289dc6935b3ece0462db0a22b8e7";
const RSA_EXP: u64 = 65537;
const EAPI_KEY: &[u8; 16] = b"e82ckenh8dichen8";

const USER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/124.0.0.0 Safari/537.36";

#[derive(Debug, Deserialize)]
struct LyricPayload {
    #[serde(default)]
    code: i32,
    #[serde(default)]
    nolyric: bool,
    lrc: Option<LyricField>,
    tlyric: Option<LyricField>,
    romalrc: Option<LyricField>,
    yrc: Option<LyricField>,
    ytlrc: Option<LyricField>,
    yromalrc: Option<LyricField>,
}

#[derive(Debug, Deserialize)]
struct LyricField {
    lyric: Option<String>,
}

#[derive(Debug, Deserialize)]
struct SearchResponse {
    #[serde(default)]
    code: i32,
    result: Option<SearchResultBody>,
}

#[derive(Debug, Deserialize)]
struct SearchResultBody {
    #[serde(default)]
    songs: Vec<SearchSong>,
}

#[derive(Debug, Deserialize)]
struct SearchSong {
    id: u64,
    #[serde(default)]
    name: String,
    #[serde(default)]
    ar: Vec<SearchArtist>,
    #[serde(default)]
    artists: Vec<SearchArtist>,
    al: Option<SearchAlbum>,
    album: Option<SearchAlbum>,
    #[serde(default)]
    dt: f64,
    #[serde(default)]
    duration: f64,
}

#[derive(Debug, Deserialize)]
struct SearchArtist {
    #[serde(default)]
    name: String,
}

#[derive(Debug, Deserialize)]
struct SearchAlbum {
    #[serde(default)]
    name: String,
}

pub fn search_and_fetch(
    request: &LyricsRequest,
    minimum_score: i32,
    timeout_ms: u32,
) -> Option<LyricsResult> {
    if request.title.trim().is_empty() || request.artist.trim().is_empty() {
        return None;
    }

    let queries = score::build_search_queries(request);
    let mut best: Option<(String, i32)> = None;
    let mut best_cand_score: Option<i32> = None;

    for query in queries {
        let songs = search_songs(&query, timeout_ms);
        for song in songs {
            let artists: Vec<String> = if !song.ar.is_empty() {
                song.ar.iter().map(|a| a.name.clone()).collect()
            } else {
                song.artists.iter().map(|a| a.name.clone()).collect()
            };
            let album = song
                .al
                .as_ref()
                .or(song.album.as_ref())
                .map(|a| a.name.clone())
                .unwrap_or_default();
            let dur_ms = if song.dt > 0.0 { song.dt } else { song.duration };
            let s = score::calculate_score(
                request,
                &[song.name],
                &artists,
                &[album],
                (dur_ms > 0.0).then_some(dur_ms / 1000.0),
            );
            best_cand_score = Some(best_cand_score.map_or(s, |prev| prev.max(s)));
            if s >= minimum_score && best.as_ref().is_none_or(|(_, bs)| s > *bs) {
                best = Some((song.id.to_string(), s));
            }
        }
        if best.is_some() {
            break;
        }
    }

    log::info(
        log::category::LYRICS,
        format!(
            "歌曲匹配: source={} score={} bestCandidateScore={} minimum={}",
            SOURCE_NETEASE_SEARCH,
            best.as_ref().map_or("none".to_string(), |(_, s)| s.to_string()),
            best_cand_score.map_or("none".to_string(), |s| s.to_string()),
            minimum_score
        ),
    );

    let (song_id, match_score) = best?;
    let mut result = fetch_by_id(&song_id, SOURCE_NETEASE_SEARCH, request, timeout_ms)?;
    result.match_score = match_score;
    Some(result)
}

pub fn fetch_by_id(
    song_id: &str,
    source_name: &str,
    request: &LyricsRequest,
    timeout_ms: u32,
) -> Option<LyricsResult> {
    let (legacy, word_level) = std::thread::scope(|scope| {
        let h_legacy = scope.spawn(|| fetch_legacy_lyric(song_id, timeout_ms));
        let h_new = scope.spawn(|| fetch_new_lyric(song_id, timeout_ms));
        (
            h_legacy.join().ok().flatten(),
            h_new.join().ok().flatten(),
        )
    });

    merge_lyrics(source_name, legacy.as_ref(), word_level.as_ref(), request)
}

fn merge_lyrics(
    source_name: &str,
    legacy: Option<&LyricPayload>,
    word_level: Option<&LyricPayload>,
    request: &LyricsRequest,
) -> Option<LyricsResult> {
    let translation = non_empty(
        word_level
            .and_then(|p| p.ytlrc.as_ref())
            .and_then(|f| f.lyric.as_deref()),
    )
    .or_else(|| {
        non_empty(
            legacy
                .and_then(|p| p.tlyric.as_ref())
                .and_then(|f| f.lyric.as_deref()),
        )
    });

    let romanization = non_empty(
        word_level
            .and_then(|p| p.yromalrc.as_ref())
            .and_then(|f| f.lyric.as_deref()),
    )
    .or_else(|| {
        non_empty(
            legacy
                .and_then(|p| p.romalrc.as_ref())
                .and_then(|f| f.lyric.as_deref()),
        )
    });

    let mut candidates: Vec<&str> = Vec::new();
    if let Some(wl) = word_level.filter(|p| has_lyrics(p)) {
        if let Some(yrc) = non_empty(wl.yrc.as_ref().and_then(|f| f.lyric.as_deref())) {
            if parse::detect_format(yrc).is_syllable() {
                candidates.push(yrc);
            }
        }
    }
    if let Some(leg) = legacy.filter(|p| has_lyrics(p)) {
        if let Some(lrc) = non_empty(leg.lrc.as_ref().and_then(|f| f.lyric.as_deref())) {
            candidates.push(lrc);
        }
    }
    if let Some(wl) = word_level.filter(|p| has_lyrics(p)) {
        if let Some(wl_lrc) = non_empty(wl.lrc.as_ref().and_then(|f| f.lyric.as_deref())) {
            let leg_lrc = legacy
                .and_then(|p| p.lrc.as_ref())
                .and_then(|f| f.lyric.as_deref())
                .map(str::trim);
            if Some(wl_lrc) != leg_lrc {
                candidates.push(wl_lrc);
            }
        }
    }

    for cand in candidates {
        let doc = parse::parse(
            cand,
            translation,
            romanization,
            Some(request),
            request.duration_seconds,
            request.filter_info_lines,
        );
        if !doc.lines.is_empty() {
            return Some(LyricsResult::found(source_name, doc, 100));
        }
    }

    let is_nolyric = legacy.is_some_and(|p| p.code == 200 && p.nolyric)
        || word_level.is_some_and(|p| p.code == 200 && p.nolyric);
    if is_nolyric {
        Some(LyricsResult::no_lyrics(source_name, 100))
    } else {
        None
    }
}

fn has_lyrics(payload: &LyricPayload) -> bool {
    payload.code == 200 && !payload.nolyric
}

fn non_empty(value: Option<&str>) -> Option<&str> {
    value.map(str::trim).filter(|s| !s.is_empty())
}

fn search_songs(query: &str, timeout_ms: u32) -> Vec<SearchSong> {
    let payload = serde_json::json!({
        "s": query,
        "type": "1",
        "limit": "10",
        "offset": "0",
        "total": "true",
        "header": eapi_header()
    });

    if let Some(resp) = eapi_post(
        "https://interface.music.163.com/eapi/cloudsearch/pc",
        "/api/cloudsearch/pc",
        &payload,
        timeout_ms,
    ) {
        if let Ok(parsed) = serde_json::from_str::<SearchResponse>(&resp) {
            if parsed.code == 200 {
                if let Some(body) = parsed.result {
                    if !body.songs.is_empty() {
                        return body.songs;
                    }
                }
            }
        }
    }

    // 460 或网络回退：旧版搜索入口
    let url = format!(
        "http://music.163.com/api/search/get/web?s={}&type=1&limit=10&offset=0",
        crypto::url_encode(query)
    );
    let headers = [
        ("Referer", "https://music.163.com/"),
        ("User-Agent", USER_AGENT),
    ];
    if let Ok(resp) = http::get(&url, &headers, timeout_ms) {
        if resp.status == 200 {
            if let Ok(parsed) = serde_json::from_str::<SearchResponse>(&resp.text()) {
                if parsed.code == 200 {
                    return parsed.result.map(|r| r.songs).unwrap_or_default();
                }
            }
        }
    }
    Vec::new()
}

fn fetch_legacy_lyric(song_id: &str, timeout_ms: u32) -> Option<LyricPayload> {
    let id_num: serde_json::Value = song_id
        .parse::<u64>()
        .map(serde_json::Value::from)
        .unwrap_or_else(|_| serde_json::Value::String(song_id.to_string()));
    let payload = serde_json::json!({
        "id": id_num,
        "lv": -1,
        "kv": -1,
        "tv": -1,
        "rv": -1,
        "csrf_token": ""
    });
    let text = weapi_post(
        "https://music.163.com/weapi/song/lyric?csrf_token=",
        &payload,
        timeout_ms,
    )?;
    serde_json::from_str(&text).ok()
}

fn fetch_new_lyric(song_id: &str, timeout_ms: u32) -> Option<LyricPayload> {
    let id_num: serde_json::Value = song_id
        .parse::<u64>()
        .map(serde_json::Value::from)
        .unwrap_or_else(|_| serde_json::Value::String(song_id.to_string()));
    let payload = serde_json::json!({
        "id": id_num,
        "cp": false,
        "tv": 0,
        "lv": 0,
        "rv": 0,
        "kv": 0,
        "yv": 0,
        "ytv": 0,
        "yrv": 0,
        "header": eapi_header()
    });
    let text = eapi_post(
        "https://interface3.music.163.com/eapi/song/lyric/v1",
        "/api/song/lyric/v1",
        &payload,
        timeout_ms,
    )?;
    serde_json::from_str(&text).ok()
}

fn eapi_header() -> String {
    let now_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(1700000000000u64, |d| d.as_millis() as u64);
    let mut rnd = [0u8; 2];
    let _ = crypto::random_bytes(&mut rnd);
    let suffix = (u16::from_le_bytes(rnd) % 9000) + 1000;
    let buildver = (now_ms / 1000).to_string();
    let request_id = format!("{now_ms}_{suffix:04}");
    serde_json::json!({
        "os": "pc",
        "appver": "8.0.0",
        "buildver": buildver,
        "channel": "netease",
        "requestId": request_id
    })
    .to_string()
}

fn weapi_post(url: &str, payload: &serde_json::Value, timeout_ms: u32) -> Option<String> {
    let json = serde_json::to_string(payload).ok()?;
    let mut rand_raw = [0u8; 16];
    crypto::random_bytes(&mut rand_raw).ok()?;
    let mut sec_key = [0u8; 16];
    for (dst, &b) in sec_key.iter_mut().zip(rand_raw.iter()) {
        *dst = BASE62[(b as usize) % BASE62.len()];
    }

    let first = crypto::aes_128_cbc_encrypt(json.as_bytes(), PRESET_KEY, WEAPI_IV).ok()?;
    let first_b64 = crypto::base64_encode(&first);
    let second = crypto::aes_128_cbc_encrypt(first_b64.as_bytes(), &sec_key, WEAPI_IV).ok()?;
    let params = crypto::base64_encode(&second);

    let mut reversed_key = sec_key;
    reversed_key.reverse();
    let enc_sec_key = crypto::rsa_nopad_hex(&reversed_key, RSA_EXP, RSA_MODULUS, 256);

    let form = format!(
        "params={}&encSecKey={}",
        crypto::url_encode(&params),
        crypto::url_encode(&enc_sec_key)
    );
    let headers = [
        ("Content-Type", "application/x-www-form-urlencoded"),
        ("Referer", "https://music.163.com/"),
        ("User-Agent", USER_AGENT),
    ];
    let resp = http::post(url, &headers, form.as_bytes(), timeout_ms).ok()?;
    if resp.status == 200 {
        Some(resp.text())
    } else {
        log::warn(
            log::category::LYRICS,
            format!("网易云 weapi 请求失败: status={}", resp.status),
        );
        None
    }
}

fn eapi_post(
    url: &str,
    api_path: &str,
    payload: &serde_json::Value,
    timeout_ms: u32,
) -> Option<String> {
    let json = serde_json::to_string(payload).ok()?;
    let digest_input = format!("nobody{api_path}use{json}md5forencrypt");
    let md5_hex = crypto::hex_lower(&crypto::md5(digest_input.as_bytes()).ok()?);
    let plain = format!("{api_path}-36cd479b6b5-{json}-36cd479b6b5-{md5_hex}");
    let cipher = crypto::aes_128_ecb_encrypt(plain.as_bytes(), EAPI_KEY).ok()?;
    let params = crypto::hex_upper(&cipher);

    let form = format!("params={}", crypto::url_encode(&params));
    let headers = [
        ("Content-Type", "application/x-www-form-urlencoded"),
        ("Referer", "https://music.163.com/"),
        ("User-Agent", USER_AGENT),
    ];
    let resp = http::post(url, &headers, form.as_bytes(), timeout_ms).ok()?;
    if resp.status == 200 {
        Some(resp.text())
    } else {
        log::warn(
            log::category::LYRICS,
            format!("网易云 eapi 请求失败: path={api_path} status={}", resp.status),
        );
        None
    }
}

/// 保留对 `RawFormat` 的引用以防未用告警。
#[allow(dead_code)]
fn _raw_format_marker() -> RawFormat {
    RawFormat::Unknown
}
