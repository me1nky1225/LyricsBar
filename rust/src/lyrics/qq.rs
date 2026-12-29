//! QQ 音乐歌词源：musicu 搜索 + 剥离 `<em>` 高亮 + 新版 QRC(hex→3DES→zlib) 与旧版 jsonp 双路径。

use std::time::{SystemTime, UNIX_EPOCH};

use serde::Deserialize;

use super::parse;
use super::score;
use super::{LyricsRequest, LyricsResult};
use crate::log;
use crate::net::{crypto, http, inflate};

pub const SOURCE_QQ: &str = "QQMusic";

const QRC_DES3_KEY: &[u8; 24] = b"!@#)(*$%123ZXC!@!@#)(NHL";
const QQ_USER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/124.0.0.0 Safari/537.36";

#[derive(Debug)]
struct QqCandidate {
    id: String,
    mid: String,
    title: String,
    artists: Vec<String>,
    album: String,
    duration_secs: Option<f64>,
}

pub fn search_and_fetch(
    request: &LyricsRequest,
    _minimum_score: i32,
    timeout_ms: u32,
) -> Option<LyricsResult> {
    if request.title.trim().is_empty() || request.artist.trim().is_empty() {
        return None;
    }

    // QQMusic 允许保留低分候选供跨源比较（由 LyricsService 最终按门槛过滤）。
    let queries = score::build_search_queries(request);
    let mut best: Option<(QqCandidate, i32)> = None;
    let mut best_cand_score: Option<i32> = None;

    for query in queries {
        let candidates = search_tracks(&query, timeout_ms);
        for cand in candidates {
            let s = score::calculate_score(
                request,
                &[cand.title.clone()],
                &cand.artists,
                &[cand.album.clone()],
                cand.duration_secs,
            );
            best_cand_score = Some(best_cand_score.map_or(s, |prev| prev.max(s)));
            if best.as_ref().is_none_or(|(_, bs)| s > *bs) {
                best = Some((cand, s));
            }
        }
        if best
            .as_ref()
            .is_some_and(|(_, s)| *s >= score::MINIMUM_SCORE_BALANCED)
        {
            break;
        }
    }

    log::info(
        log::category::LYRICS,
        format!(
            "歌曲匹配: source={} score={} bestCandidateScore={}",
            SOURCE_QQ,
            best.as_ref().map_or("none".to_string(), |(_, s)| s.to_string()),
            best_cand_score.map_or("none".to_string(), |s| s.to_string())
        ),
    );

    let (cand, match_score) = best?;
    let (main, trans, confirmed_no_lyrics) = fetch_lyric(&cand, timeout_ms);
    if confirmed_no_lyrics {
        return Some(LyricsResult::no_lyrics(SOURCE_QQ, match_score));
    }
    let main = main?;
    let doc = parse::parse(
        &main,
        trans.as_deref(),
        None,
        Some(request),
        request.duration_seconds,
        request.filter_info_lines,
    );
    if doc.lines.is_empty() {
        None
    } else {
        Some(LyricsResult::found(SOURCE_QQ, doc, match_score))
    }
}

#[derive(Deserialize)]
struct MusicuResp {
    #[serde(default)]
    code: i32,
    req_0: Option<MusicuReq0>,
}

#[derive(Deserialize)]
struct MusicuReq0 {
    #[serde(default)]
    code: i32,
    data: Option<MusicuData>,
}

#[derive(Deserialize)]
struct MusicuData {
    body: Option<MusicuBody>,
}

#[derive(Deserialize)]
struct MusicuBody {
    song: Option<MusicuSongList>,
}

#[derive(Deserialize)]
struct MusicuSongList {
    #[serde(default)]
    list: Vec<MusicuSong>,
}

#[derive(Deserialize)]
struct MusicuSong {
    #[serde(default)]
    id: u64,
    #[serde(default)]
    mid: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    singer: Vec<MusicuSinger>,
    album: Option<MusicuAlbum>,
    #[serde(default)]
    interval: f64,
}

#[derive(Deserialize)]
struct MusicuSinger {
    #[serde(default)]
    name: String,
}

#[derive(Deserialize)]
struct MusicuAlbum {
    #[serde(default)]
    name: String,
}

#[derive(Deserialize)]
struct SmartboxResp {
    #[serde(default)]
    code: i32,
    data: Option<SmartboxData>,
}

#[derive(Deserialize)]
struct SmartboxData {
    song: Option<SmartboxSongList>,
}

#[derive(Deserialize)]
struct SmartboxSongList {
    #[serde(default)]
    itemlist: Vec<SmartboxItem>,
}

#[derive(Deserialize)]
struct SmartboxItem {
    #[serde(default)]
    id: String,
    #[serde(default)]
    mid: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    singer: String,
}

fn search_tracks(query: &str, timeout_ms: u32) -> Vec<QqCandidate> {
    let payload = serde_json::json!({
        "comm": {
            "ct": 19,
            "cv": 1859,
            "uin": 0
        },
        "req_0": {
            "method": "DoSearchForQQMusicDesktop",
            "module": "music.search.SearchCgiService",
            "param": {
                "grp": 1,
                "num_per_page": 10,
                "page_num": 1,
                "query": query,
                "search_type": 0
            }
        }
    });

    let headers = [
        ("Content-Type", "application/json; charset=utf-8"),
        ("Referer", "https://y.qq.com/"),
        ("User-Agent", QQ_USER_AGENT),
    ];

    if let Ok(resp) = http::post(
        "https://u.y.qq.com/cgi-bin/musicu.fcg",
        &headers,
        payload.to_string().as_bytes(),
        timeout_ms,
    ) {
        if resp.status == 200 {
            if let Ok(parsed) = serde_json::from_str::<MusicuResp>(&resp.text()) {
                if parsed.code == 0 {
                    if let Some(req) = parsed.req_0.filter(|r| r.code == 0) {
                        if let Some(songs) = req
                            .data
                            .and_then(|d| d.body)
                            .and_then(|b| b.song)
                            .map(|s| s.list)
                        {
                            if !songs.is_empty() {
                                return songs
                                    .into_iter()
                                    .map(|s| QqCandidate {
                                        id: s.id.to_string(),
                                        mid: s.mid,
                                        title: strip_em(&s.name),
                                        artists: s.singer.into_iter().map(|a| strip_em(&a.name)).collect(),
                                        album: s.album.map(|a| strip_em(&a.name)).unwrap_or_default(),
                                        duration_secs: (s.interval > 0.0).then_some(s.interval),
                                    })
                                    .collect();
                            }
                        }
                    }
                }
            }
        }
    }

    search_smartbox(query, timeout_ms)
}

fn search_smartbox(query: &str, timeout_ms: u32) -> Vec<QqCandidate> {
    let url = format!(
        "https://c.y.qq.com/splcloud/fcgi-bin/smartbox_new.fcg?key={}&format=json",
        crypto::url_encode(query)
    );
    let headers = [
        ("Referer", "https://y.qq.com/"),
        ("User-Agent", QQ_USER_AGENT),
    ];
    let Ok(resp) = http::get(&url, &headers, timeout_ms) else {
        return Vec::new();
    };
    if resp.status != 200 {
        return Vec::new();
    }
    let Ok(parsed) = serde_json::from_str::<SmartboxResp>(&resp.text()) else {
        return Vec::new();
    };
    if parsed.code != 0 {
        return Vec::new();
    }
    let Some(items) = parsed.data.and_then(|d| d.song).map(|s| s.itemlist) else {
        return Vec::new();
    };
    items
        .into_iter()
        .map(|s| QqCandidate {
            id: s.id,
            mid: s.mid,
            title: strip_em(&s.name),
            artists: s
                .singer
                .split('/')
                .map(str::trim)
                .filter(|a| !a.is_empty())
                .map(str::to_string)
                .collect(),
            album: String::new(),
            duration_secs: None,
        })
        .collect()
}

fn strip_em(s: &str) -> String {
    s.replace("<em>", "").replace("</em>", "")
}

fn fetch_lyric(cand: &QqCandidate, timeout_ms: u32) -> (Option<String>, Option<String>, bool) {
    if !cand.id.is_empty() && cand.id != "0" {
        let form = format!(
            "version=15&miniversion=82&lrctype=4&musicid={}",
            crypto::url_encode(&cand.id)
        );
        let headers = [
            ("Content-Type", "application/x-www-form-urlencoded"),
            ("Referer", "https://c.y.qq.com/"),
            ("User-Agent", QQ_USER_AGENT),
        ];
        if let Ok(resp) = http::post(
            "https://c.y.qq.com/qqmusic/fcgi-bin/lyric_download.fcg",
            &headers,
            form.as_bytes(),
            timeout_ms,
        ) {
            if resp.status == 200 {
                let body = resp.text();
                let stripped = body.trim().trim_start_matches("<!--").trim_end_matches("-->");
                let main_hex = extract_tag_inner(stripped, "content");
                let trans_hex = extract_tag_inner(stripped, "contentts");
                if let Some(main) = main_hex.as_deref().and_then(decrypt_qrc_hex) {
                    let trans = trans_hex.as_deref().and_then(decrypt_qrc_hex);
                    return (Some(main), trans, false);
                }
            }
        }
    }

    if !cand.mid.is_empty() {
        let now_ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(1700000000000u64, |d| d.as_millis() as u64);
        let url = format!(
            "https://c.y.qq.com/lyric/fcgi-bin/fcg_query_lyric_new.fcg?songmid={}&pcachetime={}&g_tk=5381&format=jsonp&nobase64=0",
            crypto::url_encode(&cand.mid),
            now_ms
        );
        let headers = [
            ("Referer", "https://y.qq.com/"),
            ("User-Agent", QQ_USER_AGENT),
        ];
        if let Ok(resp) = http::get(&url, &headers, timeout_ms) {
            if resp.status == 200 {
                let text = resp.text();
                if let Some(json_str) = unwrap_jsonp(&text) {
                    if let Ok(val) = serde_json::from_str::<serde_json::Value>(json_str) {
                        if val.get("code").and_then(|c| c.as_i64()) == Some(0) {
                            let lyric = val
                                .get("lyric")
                                .and_then(|v| v.as_str())
                                .and_then(decode_base64_or_qrc);
                            let trans = val
                                .get("trans")
                                .and_then(|v| v.as_str())
                                .and_then(decode_base64_or_qrc);
                            let no_lyric = lyric.as_deref().is_none_or(|s| s.trim().is_empty());
                            return (lyric, trans, no_lyric);
                        }
                    }
                }
            }
        }
    }

    (None, None, false)
}

fn extract_tag_inner(xml: &str, tag: &str) -> Option<String> {
    let open = format!("<{tag}");
    let start = xml.find(&open)?;
    let gt = xml[start..].find('>')? + start + 1;
    let close = format!("</{tag}>");
    let end = xml[gt..].find(&close)? + gt;
    let inner = xml[gt..end].trim();
    let inner = inner
        .strip_prefix("<![CDATA[")
        .and_then(|s| s.strip_suffix("]]>"))
        .unwrap_or(inner)
        .trim();
    if inner.is_empty() {
        None
    } else {
        Some(inner.to_string())
    }
}

fn decrypt_qrc_hex(hex: &str) -> Option<String> {
    let encrypted = crypto::hex_decode(hex).ok()?;
    decrypt_qrc_bytes(&encrypted)
}

fn decrypt_qrc_bytes(encrypted: &[u8]) -> Option<String> {
    let decrypted = crypto::des3_ecb_decrypt(encrypted, QRC_DES3_KEY).ok()?;
    let inflated = inflate::zlib_decompress(&decrypted).ok()?;
    let text = String::from_utf8_lossy(&inflated);
    let trimmed = text.trim_start_matches('\u{FEFF}').trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_string())
    }
}

fn decode_base64_or_qrc(b64: &str) -> Option<String> {
    if b64.trim().is_empty() {
        return None;
    }
    let raw = crypto::base64_decode(b64).ok()?;
    if raw.is_empty() {
        return None;
    }
    if let Some(qrc) = decrypt_qrc_bytes(&raw) {
        return Some(qrc);
    }
    let text = String::from_utf8_lossy(&raw).trim().to_string();
    if text.is_empty() {
        None
    } else {
        Some(text)
    }
}

fn unwrap_jsonp(text: &str) -> Option<&str> {
    let trimmed = text.trim();
    if trimmed.starts_with('{') {
        return Some(trimmed);
    }
    let open = trimmed.find('(')?;
    let close = trimmed.rfind(')')?;
    if close > open {
        Some(&trimmed[open + 1..close])
    } else {
        None
    }
}
