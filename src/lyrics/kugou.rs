//! 酷狗音乐歌词源：搜索哈希 → 按时长挑候选 → 下载 KRC 解密（去 4 字节 → XOR → zlib → 去首字符）。

use serde::Deserialize;

use super::parse;
use super::score;
use super::{LyricsRequest, LyricsResult};
use crate::log;
use crate::net::{crypto, http, inflate};

pub const SOURCE_KUGOU: &str = "Kugou";

const KRC_XOR_KEY: [u8; 16] = [
    0x40, 0x47, 0x61, 0x77, 0x5e, 0x32, 0x74, 0x47, 0x51, 0x36, 0x31, 0x2d, 0xce, 0xd2, 0x6e, 0x69,
];
const USER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/124.0.0.0 Safari/537.36";

#[derive(Deserialize)]
struct SongSearchResp {
    #[serde(default)]
    status: i32,
    data: Option<SongSearchData>,
}

#[derive(Deserialize)]
struct SongSearchData {
    #[serde(default)]
    info: Vec<SongSearchItem>,
}

#[derive(Deserialize)]
struct SongSearchItem {
    #[serde(default)]
    songname: String,
    #[serde(default)]
    singername: String,
    #[serde(default)]
    album_name: String,
    #[serde(default)]
    duration: f64,
    #[serde(default)]
    hash: String,
}

#[derive(Deserialize)]
struct LyricSearchResp {
    #[serde(default)]
    status: i32,
    #[serde(default)]
    errcode: i32,
    #[serde(default)]
    candidates: Vec<LyricCandidate>,
}

#[derive(Deserialize)]
struct LyricCandidate {
    #[serde(default)]
    id: String,
    #[serde(default)]
    accesskey: String,
    #[serde(default)]
    duration: f64,
}

#[derive(Deserialize)]
struct LyricDownloadResp {
    #[serde(default)]
    content: String,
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
        let items = search_songs(&query, timeout_ms);
        for item in items {
            if item.hash.trim().is_empty() {
                continue;
            }
            let s = score::calculate_score(
                request,
                &[item.songname],
                &[item.singername],
                &[item.album_name],
                (item.duration > 0.0).then_some(item.duration),
            );
            best_cand_score = Some(best_cand_score.map_or(s, |prev| prev.max(s)));
            if (retain_below_minimum || s >= minimum_score)
                && best.as_ref().is_none_or(|(_, bs)| s > *bs)
            {
                best = Some((item.hash, s));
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
            SOURCE_KUGOU,
            best.as_ref().map_or("none".to_string(), |(_, s)| s.to_string()),
            best_cand_score.map_or("none".to_string(), |s| s.to_string()),
            minimum_score
        ),
    );

    let (hash, match_score) = best?;
    let (cand, confirmed_no_lyrics) = find_candidate(&hash, request, timeout_ms);
    if confirmed_no_lyrics {
        return Some(LyricsResult::no_lyrics(SOURCE_KUGOU, match_score));
    }
    let cand = cand?;
    let krc = download_krc(&cand.id, &cand.accesskey, timeout_ms)?;
    let doc = parse::parse(
        &krc,
        None,
        None,
        Some(request),
        request.duration_seconds,
        request.filter_info_lines,
    );
    if doc.lines.is_empty() {
        None
    } else {
        Some(LyricsResult::found(SOURCE_KUGOU, doc, match_score))
    }
}

fn search_songs(query: &str, timeout_ms: u32) -> Vec<SongSearchItem> {
    let url = format!(
        "http://mobilecdn.kugou.com/api/v3/search/song?format=json&keyword={}&page=1&pagesize=10&showtype=1",
        crypto::url_encode(query)
    );
    let headers = [("User-Agent", USER_AGENT)];
    let Ok(resp) = http::get(&url, &headers, timeout_ms) else {
        return Vec::new();
    };
    if resp.status != 200 {
        return Vec::new();
    }
    let Ok(parsed) = serde_json::from_str::<SongSearchResp>(&resp.text()) else {
        return Vec::new();
    };
    if parsed.status != 1 {
        return Vec::new();
    }
    parsed.data.map(|d| d.info).unwrap_or_default()
}

fn find_candidate(
    hash: &str,
    request: &LyricsRequest,
    timeout_ms: u32,
) -> (Option<LyricCandidate>, bool) {
    let dur_param = request
        .duration_seconds
        .filter(|d| d.is_finite() && *d > 0.0)
        .map(|d| (d * 1000.0).round() as i64)
        .map_or_else(String::new, |ms| ms.to_string());
    let kw = format!("{} {}", request.title.trim(), request.artist.trim());
    let url = format!(
        "http://lyrics.kugou.com/search?ver=1&man=yes&client=pc&keyword={}&duration={}&hash={}",
        crypto::url_encode(&kw),
        dur_param,
        crypto::url_encode(hash)
    );
    let headers = [("User-Agent", USER_AGENT)];
    let Ok(resp) = http::get(&url, &headers, timeout_ms) else {
        return (None, false);
    };
    if resp.status != 200 {
        return (None, false);
    }
    let Ok(parsed) = serde_json::from_str::<LyricSearchResp>(&resp.text()) else {
        return (None, false);
    };
    if parsed.status != 200 || (parsed.errcode != 0 && parsed.errcode != 200) {
        return (None, false);
    }
    if parsed.candidates.is_empty() {
        return (None, true);
    }

    let mut usable: Vec<LyricCandidate> = parsed
        .candidates
        .into_iter()
        .filter(|c| !c.id.trim().is_empty() && !c.accesskey.trim().is_empty())
        .collect();
    if usable.is_empty() {
        return (None, false);
    }

    if let Some(target_sec) = request.duration_seconds.filter(|d| d.is_finite() && *d > 0.0) {
        let target_ms = target_sec * 1000.0;
        usable.sort_by(|a, b| {
            (a.duration - target_ms)
                .abs()
                .total_cmp(&(b.duration - target_ms).abs())
        });
    }
    (usable.into_iter().next(), false)
}

fn download_krc(id: &str, accesskey: &str, timeout_ms: u32) -> Option<String> {
    let url = format!(
        "http://lyrics.kugou.com/download?ver=1&client=pc&id={}&accesskey={}&fmt=krc&charset=utf8",
        crypto::url_encode(id),
        crypto::url_encode(accesskey)
    );
    let headers = [("User-Agent", USER_AGENT)];
    let resp = http::get(&url, &headers, timeout_ms).ok()?;
    if resp.status != 200 {
        return None;
    }
    let parsed: LyricDownloadResp = serde_json::from_str(&resp.text()).ok()?;
    decrypt_krc_base64(&parsed.content)
}

pub fn decrypt_krc_base64(b64: &str) -> Option<String> {
    let raw = crypto::base64_decode(b64).ok()?;
    if raw.len() <= 4 {
        return None;
    }
    let mut xored = raw[4..].to_vec();
    for (idx, byte) in xored.iter_mut().enumerate() {
        *byte ^= KRC_XOR_KEY[idx % KRC_XOR_KEY.len()];
    }
    let inflated = inflate::zlib_decompress(&xored).ok()?;
    let text = String::from_utf8(inflated).ok()?;
    // 酷狗 KRC 解压后首字符是 BOM 占位字符，按契约丢掉。
    let mut chars = text.chars();
    chars.next()?;
    let rest: String = chars.collect();
    if rest.trim().is_empty() {
        None
    } else {
        Some(rest)
    }
}
