//! 来源标识格式化与网易云判定，对应 C# 版 `MediaSourceNameFormatter`。

use std::path::Path;

const UNKNOWN_SOURCE_NAME: &str = "未知播放器";
const NETEASE_SOURCE_NAME: &str = "网易云音乐";

const SOURCE_NAMES: &[(&str, &[&str])] = &[
    (NETEASE_SOURCE_NAME, &["cloudmusic", "netease", "163music"]),
    ("QQ 音乐", &["qqmusic"]),
    ("酷狗音乐", &["kugou", "kgmusic"]),
    ("汽水音乐", &["sodamusic", "soda"]),
    ("Spotify", &["spotify"]),
    ("Google Chrome", &["chrome"]),
    ("Microsoft Edge", &["msedge", "microsoftedge"]),
    ("Firefox", &["firefox"]),
    ("VLC", &["vlc"]),
    ("PotPlayer", &["potplayer", "daum"]),
    ("Windows Media Player", &["zunemusic", "media.player", "wmplayer"]),
    ("mpv", &["mpv"]),
    ("foobar2000", &["foobar"]),
];

pub fn get_display_name(source_id: &str) -> String {
    let trimmed = source_id.trim();
    let lower = trimmed.to_ascii_lowercase();
    for &(name, tokens) in SOURCE_NAMES {
        if tokens.iter().any(|token| lower.contains(token)) {
            return name.to_string();
        }
    }

    if trimmed.is_empty() {
        return UNKNOWN_SOURCE_NAME.to_string();
    }

    let mut value = trimmed;
    if let Some(bang) = value.rfind('!') {
        if bang + 1 < value.len() {
            value = &value[bang + 1..];
        }
    }

    let stem = Path::new(value)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or(value);
    let clean = match stem.find('_') {
        Some(idx) if idx > 0 => &stem[..idx],
        _ => stem,
    };

    if clean.trim().is_empty() {
        UNKNOWN_SOURCE_NAME.to_string()
    } else {
        clean.to_string()
    }
}

pub fn is_netease(source_id: &str) -> bool {
    get_display_name(source_id) == NETEASE_SOURCE_NAME
}
