//! 网易云特征码位置通道：流式扫 `cloudmusic.dll` 的 `.text` 段（4MB 复用缓冲），
//! 通过两条特征码解析全局 `AudioPlayer` 与 `AudioSchedule` 指针，读出位置、时长、状态与歌曲 id。

use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime};

use crate::log;

use super::proc_mem::{find_module_base, find_processes_by_name, ProcessMemoryReader};

const PLAYER_PROCESS_NAME: &str = "cloudmusic";
const PLAYER_MODULE_NAME: &str = "cloudmusic.dll";
const MAXIMUM_PROCESS_CANDIDATES: usize = 3;
const PATTERN_CHUNK_BYTES: usize = 4 * 1024 * 1024;
const ATTACH_FAILURE_COOLDOWN: Duration = Duration::from_secs(60);
const READ_FAILURE_LIMIT: u32 = 5;
const MAXIMUM_POSITION_SECONDS: f64 = 6.0 * 60.0 * 60.0;

const DURATION_OFFSET: usize = 0xA8;
const STATUS_OFFSET: usize = 0x60;
const PLAY_INFO_OFFSET: usize = 0x50;
const SONG_ID_PROBE_BYTES: usize = 96;

const AUDIO_PLAYER_PATTERN: &str = "48 8D 0D ? ? ? ? E8 ? ? ? ? 48 8D 0D ? ? ? ? E8 ? ? ? ? 90 48 8D 0D ? ? ? ? E8 ? ? ? ? 48 8D 05 ? ? ? ? 48 8D A5 ? ? ? ? 5F 5D C3 CC CC CC CC CC 48 89 4C 24 ? 55 57 48 81 EC ? ? ? ? 48 8D 6C 24 ? 48 8D 7C 24";
const AUDIO_SCHEDULE_PATTERN: &str = "66 0F 2E 0D ? ? ? ? 7A ? 75 ? 66 0F 2E 15";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NeteasePlayStatus {
    Waiting = 0,
    Playing = 1,
    Paused = 2,
    Unknown3 = 3,
    Unknown4 = 4,
}

impl NeteasePlayStatus {
    fn from_i32(v: i32) -> Self {
        match v {
            1 => Self::Playing,
            2 => Self::Paused,
            3 => Self::Unknown3,
            4 => Self::Unknown4,
            _ => Self::Waiting,
        }
    }

    pub fn is_playing(self) -> bool {
        self == Self::Playing
    }
}

#[derive(Clone, Copy, Debug)]
pub struct NeteaseSignatureSample {
    pub position: f64,
    pub duration_seconds: f64,
    pub status: NeteasePlayStatus,
    pub sampled_at: SystemTime,
}

struct SignatureState {
    reader: Option<ProcessMemoryReader>,
    player_ptr: usize,
    schedule_ptr: usize,
    attached: bool,
    next_attach_after: Option<Instant>,
    read_failures: u32,
    module_desc: String,
    last_failure: String,
}

impl SignatureState {
    fn new() -> Self {
        Self {
            reader: None,
            player_ptr: 0,
            schedule_ptr: 0,
            attached: false,
            next_attach_after: None,
            read_failures: 0,
            module_desc: String::new(),
            last_failure: String::new(),
        }
    }

    fn detach(&mut self) {
        self.reader = None;
        self.attached = false;
        self.player_ptr = 0;
        self.schedule_ptr = 0;
        self.read_failures = 0;
    }
}

pub struct NeteaseSignatureChannel {
    state: Mutex<SignatureState>,
    player_needle: Vec<Option<u8>>,
    schedule_needle: Vec<Option<u8>>,
}

impl NeteaseSignatureChannel {
    pub fn new() -> Self {
        Self {
            state: Mutex::new(SignatureState::new()),
            player_needle: parse_pattern(AUDIO_PLAYER_PATTERN),
            schedule_needle: parse_pattern(AUDIO_SCHEDULE_PATTERN),
        }
    }

    pub fn module_description(&self) -> String {
        self.state
            .lock()
            .map(|g| g.module_desc.clone())
            .unwrap_or_default()
    }

    pub fn reset(&self) {
        if let Ok(mut g) = self.state.lock() {
            g.detach();
            g.next_attach_after = None;
        }
    }

    pub fn try_read(&self) -> Option<NeteaseSignatureSample> {
        if !self.ensure_attached() {
            return None;
        }

        let mut g = self.state.lock().ok()?;
        let schedule_ptr = g.schedule_ptr;
        let player_ptr = g.player_ptr;
        let reader = g.reader.as_ref()?;
        if schedule_ptr == 0 {
            return None;
        }

        let position = match reader.read_f64(schedule_ptr) {
            Some(p) if p.is_finite() && (0.0..=MAXIMUM_POSITION_SECONDS).contains(&p) => p,
            _ => {
                g.read_failures += 1;
                if g.read_failures >= READ_FAILURE_LIMIT {
                    log::warn(
                        log::category::MEDIA,
                        format!(
                            "网易云特征码通道连续 {} 次读不到位置（播放器可能已重启），将重新匹配特征码。",
                            g.read_failures
                        ),
                    );
                    g.detach();
                    g.next_attach_after = None;
                }
                return None;
            }
        };

        let duration_seconds = reader
            .read_f64(player_ptr.saturating_add(DURATION_OFFSET))
            .filter(|&d| d.is_finite() && d > 0.0 && d <= MAXIMUM_POSITION_SECONDS)
            .unwrap_or(0.0);

        let status = reader
            .read_i32(player_ptr.saturating_add(STATUS_OFFSET))
            .filter(|&s| (0..=4).contains(&s))
            .map(NeteasePlayStatus::from_i32)
            .unwrap_or(NeteasePlayStatus::Waiting);

        g.read_failures = 0;

        Some(NeteaseSignatureSample {
            position,
            duration_seconds,
            status,
            sampled_at: SystemTime::now(),
        })
    }

    /// 尝试读播放器自己记录的当前歌曲 id（依次尝试 1 次解引用、2 次解引用 `+0x10`、内联短串）。
    pub fn try_get_song_id(&self) -> Option<String> {
        if !self.ensure_attached() {
            return None;
        }

        let g = self.state.lock().ok()?;
        let reader = g.reader.as_ref()?;
        if g.player_ptr == 0 {
            return None;
        }
        let play_info = g.player_ptr.saturating_add(PLAY_INFO_OFFSET);

        // 1 次解引用
        if let Some(first) = reader.read_i64(play_info).filter(|&v| looks_like_ptr(v)) {
            let mut buf = [0u8; SONG_ID_PROBE_BYTES];
            let n = reader.read(first as usize, &mut buf);
            if let Some(id) = try_decode_song_id(&buf[..n]) {
                return Some(id);
            }
        }

        // 2 次解引用：playInfo -> obj -> obj+0x10 -> str
        if let Some(first) = reader.read_i64(play_info).filter(|&v| looks_like_ptr(v)) {
            if let Some(second) = reader
                .read_i64((first as usize).saturating_add(0x10))
                .filter(|&v| looks_like_ptr(v))
            {
                let mut buf = [0u8; SONG_ID_PROBE_BYTES];
                let n = reader.read(second as usize, &mut buf);
                if let Some(id) = try_decode_song_id(&buf[..n]) {
                    return Some(id);
                }
            }
        }

        // 内联短串
        let mut buf = [0u8; SONG_ID_PROBE_BYTES];
        let n = reader.read(play_info, &mut buf);
        try_decode_song_id(&buf[..n])
    }

    fn ensure_attached(&self) -> bool {
        {
            let Ok(g) = self.state.lock() else {
                return false;
            };
            if g.attached && g.reader.is_some() && g.schedule_ptr != 0 {
                return true;
            }
            if let Some(until) = g.next_attach_after {
                if Instant::now() < until {
                    return false;
                }
            }
        }

        let attached = self.attach_outside_lock();
        let Ok(mut g) = self.state.lock() else {
            return false;
        };

        if let Some((reader, player_ptr, schedule_ptr, desc)) = attached {
            g.reader = Some(reader);
            g.player_ptr = player_ptr;
            g.schedule_ptr = schedule_ptr;
            g.module_desc = desc;
            g.attached = true;
            g.read_failures = 0;
            g.next_attach_after = None;
            true
        } else {
            g.next_attach_after = Some(Instant::now() + ATTACH_FAILURE_COOLDOWN);
            false
        }
    }

    fn attach_outside_lock(&self) -> Option<(ProcessMemoryReader, usize, usize, String)> {
        for cand in find_processes_by_name(PLAYER_PROCESS_NAME, MAXIMUM_PROCESS_CANDIDATES) {
            let Some(reader) = ProcessMemoryReader::try_open(cand.pid) else {
                continue;
            };
            let Some((module_base, desc)) = find_module_base(cand.pid, PLAYER_MODULE_NAME) else {
                continue;
            };
            let Some((text_start, text_size)) = find_text_section(&reader, module_base) else {
                self.record_failure(format!(
                    "网易云特征码通道：候选进程读不到 {PLAYER_MODULE_NAME} 的 .text 段，换下一个候选。{desc}"
                ));
                continue;
            };

            let (player_off, schedule_off) = scan_text_section(
                &reader,
                text_start,
                text_size,
                &self.player_needle,
                &self.schedule_needle,
            );
            let (Some(p_off), Some(s_off)) = (player_off, schedule_off) else {
                self.record_failure(format!(
                    "网易云特征码在当前 {PLAYER_MODULE_NAME} 上未命中（AudioPlayer {}，AudioSchedule {}），该候选不可用。{desc}",
                    if player_off.is_some() { "命中" } else { "未命中" },
                    if schedule_off.is_some() { "命中" } else { "未命中" }
                ));
                continue;
            };

            let player_rip = text_start + p_off + 3;
            let schedule_rip = text_start + s_off + 4;
            let (Some(p_disp), Some(s_disp)) =
                (reader.read_i32(player_rip), reader.read_i32(schedule_rip))
            else {
                self.record_failure(format!(
                    "网易云特征码通道：候选进程读不到特征码处的相对位移，换下一个候选。{desc}"
                ));
                continue;
            };

            let player_ptr = (player_rip as isize + p_disp as isize + 4) as usize;
            let schedule_ptr = (schedule_rip as isize + s_disp as isize + 4) as usize;

            let probe = reader.read_f64(schedule_ptr);
            let valid_probe = probe.filter(|&v| v.is_finite() && (0.0..=MAXIMUM_POSITION_SECONDS).contains(&v));
            let Some(p_val) = valid_probe else {
                let shown = probe.map_or("NaN".to_string(), |v| format!("{v:.3}"));
                self.record_failure(format!(
                    "网易云特征码通道：候选进程的调度器读数不合理（{shown} 秒），换下一个候选。"
                ));
                continue;
            };

            log::info(
                log::category::MEDIA,
                format!("网易云特征码通道已附加：{desc}（调度器读数 {p_val:.3} 秒）。"),
            );
            return Some((reader, player_ptr, schedule_ptr, desc));
        }

        self.record_failure(
            "网易云特征码通道附加失败：所有候选进程都不可用，退回内存扫描通道。".to_string(),
        );
        None
    }

    fn record_failure(&self, msg: String) {
        if let Ok(mut g) = self.state.lock() {
            if g.last_failure == msg {
                return;
            }
            g.last_failure = msg.clone();
        }
        log::info(log::category::MEDIA, msg);
    }
}

fn find_text_section(reader: &ProcessMemoryReader, module_base: usize) -> Option<(usize, usize)> {
    let nt_offset = reader.read_i32(module_base.saturating_add(0x3C))?;
    if nt_offset <= 0 {
        return None;
    }
    let nt_header = module_base.saturating_add(nt_offset as usize);
    let section_count = reader.read_i16(nt_header.saturating_add(6))?;
    let opt_size = reader.read_i16(nt_header.saturating_add(20))?;
    if section_count <= 0 || opt_size < 0 {
        return None;
    }

    let section_header = nt_header.saturating_add(24 + opt_size as usize);
    let mut name = [0u8; 8];

    for i in 0..section_count as usize {
        let cursor = section_header + i * 40;
        if !reader.read_exact(cursor, &mut name) {
            return None;
        }
        let s_name = std::str::from_utf8(&name)
            .unwrap_or("")
            .trim_end_matches('\0');
        if s_name != ".text" {
            continue;
        }
        let virtual_size = reader.read_i32(cursor + 8)?;
        let virtual_addr = reader.read_i32(cursor + 12)?;
        if virtual_size <= 0 || virtual_addr <= 0 {
            return None;
        }
        return Some((
            module_base.saturating_add(virtual_addr as usize),
            virtual_size as usize,
        ));
    }
    None
}

fn scan_text_section(
    reader: &ProcessMemoryReader,
    start: usize,
    virtual_size: usize,
    player_needle: &[Option<u8>],
    schedule_needle: &[Option<u8>],
) -> (Option<usize>, Option<usize>) {
    let longest = player_needle.len().max(schedule_needle.len());
    let overlap = longest.saturating_sub(1);
    let mut buf = vec![0u8; PATTERN_CHUNK_BYTES];
    let mut player_match = None;
    let mut schedule_match = None;
    let mut offset = 0usize;

    while offset < virtual_size && (player_match.is_none() || schedule_match.is_none()) {
        let step = (PATTERN_CHUNK_BYTES).min(virtual_size - offset);
        let read = reader.read(start + offset, &mut buf[..step]);
        if read == 0 {
            break;
        }
        let slice = &buf[..read];
        if player_match.is_none() {
            if let Some(pos) = match_pattern(slice, player_needle) {
                player_match = Some(offset + pos);
            }
        }
        if schedule_match.is_none() {
            if let Some(pos) = match_pattern(slice, schedule_needle) {
                schedule_match = Some(offset + pos);
            }
        }

        if read <= overlap || offset + read >= virtual_size {
            break;
        }
        offset += read - overlap;
    }

    (player_match, schedule_match)
}

fn parse_pattern(pattern: &str) -> Vec<Option<u8>> {
    pattern
        .split_whitespace()
        .map(|tok| {
            if tok == "?" || tok == "??" {
                None
            } else {
                u8::from_str_radix(tok, 16).ok()
            }
        })
        .collect()
}

fn match_pattern(haystack: &[u8], needle: &[Option<u8>]) -> Option<usize> {
    if needle.is_empty() || haystack.len() < needle.len() {
        return None;
    }
    let first_fixed = needle.iter().position(|b| b.is_some());
    let limit = haystack.len() - needle.len();
    for i in 0..=limit {
        if let Some(idx) = first_fixed {
            if Some(haystack[i + idx]) != needle[idx] {
                continue;
            }
        }
        let matched = needle
            .iter()
            .enumerate()
            .all(|(j, pat)| pat.is_none_or(|b| haystack[i + j] == b));
        if matched {
            return Some(i);
        }
    }
    None
}

fn looks_like_ptr(val: i64) -> bool {
    (0x10000..0x0000_7FFF_FFFF_FFFF).contains(&val)
}

fn try_decode_song_id(bytes: &[u8]) -> Option<String> {
    if bytes.is_empty() {
        return None;
    }

    let utf8_end = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
    if let Ok(text) = std::str::from_utf8(&bytes[..utf8_end]) {
        if let Some(id) = extract_song_id(text) {
            return Some(id);
        }
    }

    let pairs = bytes.len() / 2;
    let mut u16s = Vec::with_capacity(pairs);
    for chunk in bytes.chunks_exact(2) {
        let code = u16::from_le_bytes([chunk[0], chunk[1]]);
        if code == 0 {
            break;
        }
        u16s.push(code);
    }
    let utf16 = String::from_utf16_lossy(&u16s);
    extract_song_id(&utf16)
}

fn extract_song_id(text: &str) -> Option<String> {
    let bytes = text.as_bytes();
    let mut digits = 0usize;
    while digits < bytes.len() && bytes[digits].is_ascii_digit() {
        digits += 1;
    }
    if !(4..=20).contains(&digits) {
        return None;
    }
    if digits < bytes.len() && bytes[digits] != b'_' {
        return None;
    }
    Some(text[..digits].to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_pattern_with_wildcards() {
        let needle = parse_pattern("48 8D 0D ? ? ? ? E8");
        let hay = [0x90, 0x48, 0x8D, 0x0D, 0x12, 0x34, 0x56, 0x78, 0xE8, 0x00];
        assert_eq!(match_pattern(&hay, &needle), Some(1));
    }

    #[test]
    fn extracts_song_id_utf8_and_utf16() {
        assert_eq!(
            try_decode_song_id(b"153784_IHZ0DX\0junk"),
            Some("153784".to_string())
        );
        let u16_bytes: Vec<u8> = "2094851_abc\0"
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect();
        assert_eq!(try_decode_song_id(&u16_bytes), Some("2094851".to_string()));
        assert_eq!(try_decode_song_id(b"12_short"), None);
    }
}
