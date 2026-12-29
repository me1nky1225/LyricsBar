//! 网易云本地播放队列反查歌曲 id：`playingList` 与 `fmPlay`，共享读打开，2 秒最小重载间隔。

use std::fs::{self, OpenOptions};
use std::io::Read;
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use crate::log;

const MINIMUM_RELOAD_INTERVAL: Duration = Duration::from_secs(2);
const FILE_SHARE_READ_WRITE_DELETE: u32 = 0x0000_0001 | 0x0000_0002 | 0x0000_0004;

#[derive(Clone, Debug, PartialEq, Eq)]
struct FileStamp {
    path: PathBuf,
    len: u64,
    modified: Option<SystemTime>,
}

#[derive(Clone, Debug)]
struct QueueTrack {
    id: String,
    title: String,
    artists: Vec<String>,
    aliases: Vec<String>,
}

pub struct NeteaseQueueService {
    tracks: Vec<QueueTrack>,
    fingerprint: Vec<FileStamp>,
    last_attempt: Option<Instant>,
    last_resolution: String,
}

impl NeteaseQueueService {
    pub fn new() -> Self {
        Self {
            tracks: Vec::new(),
            fingerprint: Vec::new(),
            last_attempt: None,
            last_resolution: String::new(),
        }
    }

    pub fn try_resolve_song_id(&mut self, title: &str, artist: &str) -> Option<String> {
        if title.trim().is_empty() {
            return None;
        }
        self.reload_if_needed();

        let wanted_title = normalize(title);
        if wanted_title.is_empty() {
            return None;
        }
        let wanted_artist = normalize(artist);

        let mut unconfirmed: Vec<&QueueTrack> = Vec::new();
        for track in &self.tracks {
            if track.id.is_empty() || !matches_title(track, &wanted_title) {
                continue;
            }
            if !wanted_artist.is_empty() && matches_artist(track, &wanted_artist) {
                let id = track.id.clone();
                let desc = describe(track);
                self.log_resolution(&format!("网易云队列命中「{desc}」，按 id 精确取词：ID={id}"));
                return Some(id);
            }
            unconfirmed.push(track);
        }

        if unconfirmed.len() != 1 {
            if unconfirmed.len() > 1 {
                let names: Vec<String> = unconfirmed.iter().map(|t| describe(t)).collect();
                let count = unconfirmed.len();
                let msg = format!(
                    "网易云队列里有 {count} 首同名曲，歌手都对不上，跳过按 id 精确取词：当前「{title} — {artist}」，队列同名曲 {}",
                    names.join("、")
                );
                self.log_resolution(&msg);
            }
            return None;
        }

        let only = unconfirmed[0];
        if wanted_artist.is_empty() || only.artists.is_empty() {
            let id = only.id.clone();
            let desc = describe(only);
            self.log_resolution(&format!(
                "网易云队列里唯一同名曲「{desc}」，按 id 精确取词：ID={id}"
            ));
            return Some(id);
        }

        let desc = describe(only);
        self.log_resolution(&format!(
            "网易云队列里「{desc}」的歌手与当前曲目对不上，跳过按 id 精确取词：当前「{title} — {artist}」"
        ));
        None
    }

    fn log_resolution(&mut self, message: &str) {
        if self.last_resolution == message {
            return;
        }
        self.last_resolution = message.to_string();
        log::info(log::category::LYRICS, message);
    }

    fn reload_if_needed(&mut self) {
        let now = Instant::now();
        if let Some(last) = self.last_attempt {
            if now.duration_since(last) < MINIMUM_RELOAD_INTERVAL {
                return;
            }
        }
        self.last_attempt = Some(now);

        let mut fp = Vec::new();
        for dir in queue_directories() {
            for name in ["playingList", "fmPlay"] {
                let path = dir.join(name);
                if let Ok(meta) = fs::metadata(&path) {
                    if meta.is_file() {
                        fp.push(FileStamp {
                            path,
                            len: meta.len(),
                            modified: meta.modified().ok(),
                        });
                    }
                }
            }
            if !fp.is_empty() {
                break;
            }
        }

        if fp.is_empty() {
            self.tracks.clear();
            self.fingerprint.clear();
            return;
        }
        if fp == self.fingerprint {
            return;
        }

        self.tracks.clear();
        for item in &fp {
            self.read_queue(&item.path);
        }
        self.fingerprint = fp;
        log::info(
            log::category::LYRICS,
            format!(
                "已载入网易云播放队列：{} 首（用于按 id 精确取词）。",
                self.tracks.len()
            ),
        );
    }

    fn read_queue(&mut self, path: &Path) {
        let Ok(mut file) = OpenOptions::new()
            .read(true)
            .share_mode(FILE_SHARE_READ_WRITE_DELETE)
            .open(path)
        else {
            return;
        };
        let mut buf = Vec::new();
        if file.read_to_end(&mut buf).is_err() {
            return;
        }
        let Ok(root) = serde_json::from_slice::<serde_json::Value>(&buf) else {
            return;
        };

        if let Some(list) = root.get("list").and_then(|v| v.as_array()) {
            for entry in list {
                self.add_track(entry);
            }
            return;
        }
        if let Some(queue) = root.get("queue").and_then(|v| v.as_array()) {
            for entry in queue {
                self.add_track(entry);
            }
        }
    }

    fn add_track(&mut self, entry: &serde_json::Value) {
        let track = entry
            .get("track")
            .filter(|v| v.is_object())
            .unwrap_or(entry);
        let id = match track.get("id") {
            Some(serde_json::Value::String(s)) => s.clone(),
            Some(serde_json::Value::Number(n)) => n.to_string(),
            _ => return,
        };
        if id.is_empty() {
            return;
        }
        let title = track
            .get("name")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        if title.is_empty() {
            return;
        }

        let mut artists = Vec::new();
        if let Some(arr) = track.get("artists").and_then(|v| v.as_array()) {
            for a in arr {
                if let Some(name) = a.get("name").and_then(|v| v.as_str()) {
                    if !name.trim().is_empty() {
                        artists.push(name.to_string());
                    }
                }
            }
        }

        let mut aliases = Vec::new();
        for key in ["alia", "alias"] {
            if let Some(arr) = track.get(key).and_then(|v| v.as_array()) {
                for al in arr {
                    if let Some(s) = al.as_str() {
                        if !s.trim().is_empty() {
                            aliases.push(s.to_string());
                        }
                    }
                }
            }
        }

        self.tracks.push(QueueTrack {
            id,
            title,
            artists,
            aliases,
        });
    }
}

fn queue_directories() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Ok(local) = std::env::var("LOCALAPPDATA") {
        let base = PathBuf::from(local);
        dirs.push(base.join("NetEase").join("CloudMusic").join("WebData").join("file"));
        dirs.push(
            base.join("Packages")
                .join("1F8B0F44.1099513045_x64__zy60xjz0syz92")
                .join("LocalCache")
                .join("Roaming")
                .join("NetEase")
                .join("CloudMusic")
                .join("WebData")
                .join("file"),
        );
    }
    dirs
}

fn describe(track: &QueueTrack) -> String {
    if track.artists.is_empty() {
        track.title.clone()
    } else {
        format!("{} — {}", track.title, track.artists.join(" / "))
    }
}

fn matches_title(track: &QueueTrack, wanted_title: &str) -> bool {
    if normalize(&track.title) == wanted_title {
        return true;
    }
    track.aliases.iter().any(|a| normalize(a) == wanted_title)
}

fn matches_artist(track: &QueueTrack, wanted_artist: &str) -> bool {
    for a in &track.artists {
        let norm = normalize(a);
        if !norm.is_empty() && (wanted_artist.contains(&norm) || norm.contains(wanted_artist)) {
            return true;
        }
    }
    false
}

fn normalize(value: &str) -> String {
    value
        .chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(|c| c.to_lowercase())
        .collect()
}
