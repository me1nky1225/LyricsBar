//! 网易云播放位置服务：特征码通道优先（100ms 轮询，兼取时长/播放状态/歌曲 id），
//! 失效时退回三遍流式 4MB 内存扫描通道（400ms 轮询），10 分钟无网易云播放释放句柄。

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, SystemTime};

use crate::log;

use super::netease_sig::NeteaseSignatureChannel;
use super::proc_mem::{find_processes_by_name, ProcessMemoryReader};
use super::source;

const PLAYER_PROCESS_NAME: &str = "cloudmusic";
const MAXIMUM_PROCESS_CANDIDATES: usize = 3;
const MAXIMUM_REGION_BYTES: usize = 64 * 1024 * 1024;
const SCAN_BUFFER_BYTES: usize = 4 * 1024 * 1024;
const SCAN_GAP: Duration = Duration::from_millis(2000);
const POLL_INTERVAL: Duration = Duration::from_millis(400);
const SIGNATURE_POLL_INTERVAL: Duration = Duration::from_millis(100);
const SONG_ID_POLL_INTERVAL: Duration = Duration::from_millis(1000);
const MAXIMUM_POLL_FAILURES: u32 = 4;
const RESCAN_COOLDOWN: Duration = Duration::from_millis(20_000);
const RESCAN_AFTER_LOSS: Duration = Duration::from_millis(1_500);
const SANITY_RESCAN_COOLDOWN: Duration = Duration::from_millis(30_000);
const IDLE_SHUTDOWN: Duration = Duration::from_secs(10 * 60);

const MINIMUM_POSITION_SECONDS: f64 = 0.2;
const MAXIMUM_POSITION_SECONDS: f64 = 6.0 * 60.0 * 60.0;
const SCAN_ADVANCE_TOLERANCE_SECONDS: f64 = 1.4;
const CONFIRM_ADVANCE_TOLERANCE_SECONDS: f64 = 0.45;
const CLUSTER_TOLERANCE_SECONDS: f64 = 2.5;
const MINIMUM_CLUSTER_SIZE: usize = 3;
const MAXIMUM_CLUSTERS_TO_CONFIRM: usize = 3;

struct SharedState {
    started: bool,
    last_request: Instant,
    position: f64,
    sampled_at: SystemTime,
    has_position: bool,
    using_signature: bool,
    signature_duration: f64,
    signature_is_playing: bool,
    signature_song_id: String,
    invalidate_requested: bool,
    invalidate_reason: String,
    invalidate_cooldown: Duration,
}

impl SharedState {
    fn new() -> Self {
        Self {
            started: false,
            last_request: Instant::now(),
            position: 0.0,
            sampled_at: SystemTime::UNIX_EPOCH,
            has_position: false,
            using_signature: false,
            signature_duration: 0.0,
            signature_is_playing: false,
            signature_song_id: String::new(),
            invalidate_requested: false,
            invalidate_reason: String::new(),
            invalidate_cooldown: RESCAN_AFTER_LOSS,
        }
    }
}

pub struct NeteasePositionService {
    shared: Arc<Mutex<SharedState>>,
    stop_flag: Arc<AtomicBool>,
    signature: Arc<NeteaseSignatureChannel>,
    handle: Mutex<Option<JoinHandle<()>>>,
}

impl NeteasePositionService {
    pub fn new() -> Self {
        Self {
            shared: Arc::new(Mutex::new(SharedState::new())),
            stop_flag: Arc::new(AtomicBool::new(false)),
            signature: Arc::new(NeteaseSignatureChannel::new()),
            handle: Mutex::new(None),
        }
    }

    pub fn try_get_position(&self, source_id: &str) -> Option<(f64, SystemTime)> {
        if !source::is_netease(source_id) {
            return None;
        }
        self.ensure_started();
        let Ok(mut g) = self.shared.lock() else {
            return None;
        };
        g.last_request = Instant::now();
        if g.has_position {
            Some((g.position, g.sampled_at))
        } else {
            None
        }
    }

    pub fn is_locked(&self) -> bool {
        self.shared
            .lock()
            .map(|g| g.has_position)
            .unwrap_or(false)
    }

    pub fn is_signature_channel(&self) -> bool {
        self.shared
            .lock()
            .map(|g| g.using_signature)
            .unwrap_or(false)
    }

    pub fn try_get_track_info(&self) -> Option<(f64, bool)> {
        let g = self.shared.lock().ok()?;
        if g.using_signature {
            Some((g.signature_duration, g.signature_is_playing))
        } else {
            None
        }
    }

    pub fn get_signature_song_id(&self) -> Option<String> {
        let g = self.shared.lock().ok()?;
        if g.signature_song_id.is_empty() {
            None
        } else {
            Some(g.signature_song_id.clone())
        }
    }

    pub fn invalidate_channel(&self, reason: &str, sanity_backoff: bool) {
        if let Ok(mut g) = self.shared.lock() {
            g.invalidate_requested = true;
            g.invalidate_reason = reason.to_string();
            g.invalidate_cooldown = if sanity_backoff {
                SANITY_RESCAN_COOLDOWN
            } else {
                RESCAN_AFTER_LOSS
            };
        }
    }

    pub fn stop(&self) {
        self.stop_flag.store(true, Ordering::SeqCst);
        self.signature.reset();
        if let Ok(mut h) = self.handle.lock() {
            if let Some(join) = h.take() {
                let _ = join.join();
            }
        }
    }

    fn ensure_started(&self) {
        let Ok(mut g) = self.shared.lock() else {
            return;
        };
        if g.started || self.stop_flag.load(Ordering::Relaxed) {
            return;
        }
        g.started = true;
        g.last_request = Instant::now();
        drop(g);

        let shared = Arc::clone(&self.shared);
        let stop = Arc::clone(&self.stop_flag);
        let sig = Arc::clone(&self.signature);

        if let Ok(join) = thread::Builder::new()
            .name("netease-pos".to_string())
            .spawn(move || poll_loop(shared, stop, sig))
        {
            if let Ok(mut h) = self.handle.lock() {
                *h = Some(join);
            }
        }
    }
}

impl Drop for NeteasePositionService {
    fn drop(&mut self) {
        self.stop();
    }
}

fn poll_loop(
    shared: Arc<Mutex<SharedState>>,
    stop_flag: Arc<AtomicBool>,
    signature: Arc<NeteaseSignatureChannel>,
) {
    let mut reader: Option<ProcessMemoryReader> = None;
    let mut addresses: Vec<usize> = Vec::new();
    let mut failures = 0u32;
    let mut next_scan_allowed: Option<Instant> = None;
    let mut next_song_id_poll = Instant::now();

    while !stop_flag.load(Ordering::Relaxed) {
        let idle = shared
            .lock()
            .map(|g| g.last_request.elapsed() > IDLE_SHUTDOWN)
            .unwrap_or(false);
        if idle {
            reader = None;
            addresses.clear();
            signature.reset();
            if let Ok(mut g) = shared.lock() {
                g.using_signature = false;
                g.signature_song_id.clear();
                g.has_position = false;
                g.position = 0.0;
            }
            sleep_interruptibly(&stop_flag, Duration::from_secs(2));
            continue;
        }

        // 看门狗 / 健全性作废请求
        let inv = shared.lock().ok().and_then(|mut g| {
            if g.invalidate_requested {
                g.invalidate_requested = false;
                let reason = std::mem::take(&mut g.invalidate_reason);
                Some((reason, g.invalidate_cooldown))
            } else {
                None
            }
        });
        if let Some((reason, cooldown)) = inv {
            if !addresses.is_empty() {
                failures = 0;
                log::info(
                    log::category::MEDIA,
                    format!("网易云内存通道已失效（{reason}），将重新扫描。"),
                );
                addresses.clear();
                next_scan_allowed = Some(Instant::now() + cooldown);
            }
        }

        // 1. 优先尝试特征码通道
        if let Some(sample) = signature.try_read() {
            let became_sig = shared
                .lock()
                .map(|mut g| {
                    let first = !g.using_signature;
                    g.using_signature = true;
                    g.signature_duration = sample.duration_seconds;
                    g.signature_is_playing = sample.status.is_playing();
                    g.position = sample.position;
                    g.sampled_at = sample.sampled_at;
                    g.has_position = true;
                    first
                })
                .unwrap_or(false);

            if became_sig {
                log::info(
                    log::category::MEDIA,
                    format!(
                        "网易云位置改用特征码通道（{}），不再扫描内存。",
                        signature.module_description()
                    ),
                );
            }

            if Instant::now() >= next_song_id_poll {
                next_song_id_poll = Instant::now() + SONG_ID_POLL_INTERVAL;
                if let Some(song_id) = signature.try_get_song_id() {
                    let changed = shared
                        .lock()
                        .map(|mut g| {
                            if g.signature_song_id == song_id {
                                false
                            } else {
                                g.signature_song_id = song_id.clone();
                                true
                            }
                        })
                        .unwrap_or(false);
                    if changed {
                        log::info(
                            log::category::MEDIA,
                            format!("网易云特征码通道读到歌曲 id: {song_id}（播放器自己记的 id）。"),
                        );
                    }
                }
            }

            if !addresses.is_empty() {
                log::info(
                    log::category::MEDIA,
                    format!(
                        "网易云内存扫描通道已停用（特征码通道可用），释放 {} 个地址。",
                        addresses.len()
                    ),
                );
                addresses.clear();
                failures = 0;
            }
            reader = None;

            sleep_interruptibly(&stop_flag, SIGNATURE_POLL_INTERVAL);
            continue;
        }

        // 若刚刚离开特征码通道
        let left_sig = shared
            .lock()
            .map(|mut g| {
                let was = g.using_signature;
                g.using_signature = false;
                if was {
                    g.signature_song_id.clear();
                }
                was
            })
            .unwrap_or(false);
        if left_sig {
            log::info(
                log::category::MEDIA,
                "网易云特征码通道读不到位置，退回内存扫描通道。",
            );
        }

        // 2. 扫描通道
        if addresses.is_empty() {
            if let Some(until) = next_scan_allowed {
                if Instant::now() < until {
                    sleep_interruptibly(&stop_flag, Duration::from_millis(500));
                    continue;
                }
            }
            reader = None;
            if let Some((r, found_addrs)) = scan_processes(&stop_flag) {
                log::info(
                    log::category::MEDIA,
                    format!("网易云内存通道已锁定 {} 个播放位置地址。", found_addrs.len()),
                );
                reader = Some(r);
                addresses = found_addrs;
                failures = 0;
                continue;
            } else {
                next_scan_allowed = Some(Instant::now() + RESCAN_COOLDOWN);
                sleep_interruptibly(&stop_flag, Duration::from_millis(500));
                continue;
            }
        }

        let pos = reader
            .as_ref()
            .map(|r| read_values(r, &addresses))
            .and_then(|vals| select_position(&vals));
        match pos {
            None => {
                failures += 1;
                if failures >= MAXIMUM_POLL_FAILURES {
                    log::info(log::category::MEDIA, "网易云内存位置已失效，将重新扫描。");
                    addresses.clear();
                    next_scan_allowed = Some(Instant::now() + RESCAN_AFTER_LOSS);
                }
            }
            Some(p) => {
                failures = 0;
                if let Ok(mut g) = shared.lock() {
                    g.position = p;
                    g.sampled_at = SystemTime::now();
                    g.has_position = true;
                }
            }
        }

        sleep_interruptibly(&stop_flag, POLL_INTERVAL);
    }
}

fn sleep_interruptibly(stop_flag: &AtomicBool, dur: Duration) -> bool {
    let deadline = Instant::now() + dur;
    while Instant::now() < deadline {
        if stop_flag.load(Ordering::Relaxed) {
            return true;
        }
        let left = deadline.saturating_duration_since(Instant::now());
        thread::sleep(left.min(Duration::from_millis(100)));
    }
    stop_flag.load(Ordering::Relaxed)
}

fn scan_processes(stop_flag: &AtomicBool) -> Option<(ProcessMemoryReader, Vec<usize>)> {
    for cand in find_processes_by_name(PLAYER_PROCESS_NAME, MAXIMUM_PROCESS_CANDIDATES) {
        if stop_flag.load(Ordering::Relaxed) {
            return None;
        }
        let Some(reader) = ProcessMemoryReader::try_open(cand.pid) else {
            continue;
        };

        let first_start = Instant::now();
        let first = collect_candidates(&reader, stop_flag);
        if first.is_empty() || sleep_interruptibly(stop_flag, SCAN_GAP) {
            continue;
        }

        let elapsed = first_start.elapsed().as_secs_f64();
        let advancing = select_advancing(&reader, &first, elapsed, stop_flag);
        let clusters = select_clusters(advancing);
        let advancing_count = clusters.iter().map(Vec::len).sum::<usize>();

        for cluster in &clusters {
            let confirm_start = Instant::now();
            if sleep_interruptibly(stop_flag, SCAN_GAP) {
                return None;
            }
            let confirm_elapsed = confirm_start.elapsed().as_secs_f64();
            let mut confirmed = Vec::with_capacity(cluster.len());
            for &(addr, val) in cluster {
                if let Some(now) = reader.read_f64(addr) {
                    let delta = now - val;
                    if delta > 0.0 && (delta - confirm_elapsed).abs() <= CONFIRM_ADVANCE_TOLERANCE_SECONDS {
                        confirmed.push(addr);
                    }
                }
            }
            if confirmed.len() >= MINIMUM_CLUSTER_SIZE {
                log::info(
                    log::category::MEDIA,
                    format!(
                        "网易云内存位置已找到：候选 {} 个，粗筛通过 {} 个，成簇 {} 个，复核通过 {} 个（间隔 {:.1} 秒）。",
                        first.len(),
                        advancing_count,
                        cluster.len(),
                        confirmed.len(),
                        elapsed
                    ),
                );
                return Some((reader, confirmed));
            }
        }

        log::info(
            log::category::MEDIA,
            format!(
                "网易云内存位置扫描未通过：候选 {} 个，最大簇 {} 个（间隔 {:.1} 秒）。",
                first.len(),
                clusters.first().map_or(0, Vec::len),
                elapsed
            ),
        );
    }
    None
}

fn is_plausible_position(val: f64) -> bool {
    val.is_finite() && (MINIMUM_POSITION_SECONDS..=MAXIMUM_POSITION_SECONDS).contains(&val)
}

fn collect_candidates(reader: &ProcessMemoryReader, stop_flag: &AtomicBool) -> HashMap<usize, f64> {
    let mut candidates = HashMap::new();
    let mut buf = vec![0u8; SCAN_BUFFER_BYTES];

    for (base, size) in reader.enumerate_scannable_regions(MAXIMUM_REGION_BYTES) {
        if stop_flag.load(Ordering::Relaxed) {
            break;
        }
        let mut offset = 0usize;
        while offset + 8 <= size {
            let want = SCAN_BUFFER_BYTES.min(size - offset);
            if reader.read(base + offset, &mut buf[..want]) != want {
                offset += SCAN_BUFFER_BYTES;
                continue;
            }
            for (i, chunk) in buf[..want].chunks_exact(8).enumerate() {
                let val = f64::from_le_bytes(chunk.try_into().unwrap());
                if is_plausible_position(val) {
                    candidates.insert(base + offset + i * 8, val);
                }
            }
            offset += SCAN_BUFFER_BYTES;
        }
    }
    candidates
}

fn select_advancing(
    reader: &ProcessMemoryReader,
    previous: &HashMap<usize, f64>,
    elapsed: f64,
    stop_flag: &AtomicBool,
) -> Vec<(usize, f64)> {
    let mut advancing = Vec::new();
    let mut buf = vec![0u8; SCAN_BUFFER_BYTES];

    for (base, size) in reader.enumerate_scannable_regions(MAXIMUM_REGION_BYTES) {
        if stop_flag.load(Ordering::Relaxed) {
            break;
        }
        let mut offset = 0usize;
        while offset + 8 <= size {
            let want = SCAN_BUFFER_BYTES.min(size - offset);
            if reader.read(base + offset, &mut buf[..want]) != want {
                offset += SCAN_BUFFER_BYTES;
                continue;
            }
            for (i, chunk) in buf[..want].chunks_exact(8).enumerate() {
                let val = f64::from_le_bytes(chunk.try_into().unwrap());
                if !is_plausible_position(val) {
                    continue;
                }
                let addr = base + offset + i * 8;
                if let Some(&before) = previous.get(&addr) {
                    let delta = val - before;
                    if delta > 0.0 && (delta - elapsed).abs() <= SCAN_ADVANCE_TOLERANCE_SECONDS {
                        advancing.push((addr, val));
                    }
                }
            }
            offset += SCAN_BUFFER_BYTES;
        }
    }
    advancing
}

fn select_clusters(mut advancing: Vec<(usize, f64)>) -> Vec<Vec<(usize, f64)>> {
    if advancing.is_empty() {
        return Vec::new();
    }
    advancing.sort_by(|a, b| a.1.total_cmp(&b.1));
    let mut clusters: Vec<Vec<(usize, f64)>> = Vec::new();
    let mut current = vec![advancing[0]];

    for item in advancing.into_iter().skip(1) {
        let prev = current.last().unwrap().1;
        if item.1 - prev <= CLUSTER_TOLERANCE_SECONDS {
            current.push(item);
        } else {
            clusters.push(current);
            current = vec![item];
        }
    }
    clusters.push(current);

    clusters.sort_by(|a, b| b.len().cmp(&a.len()));
    clusters.truncate(MAXIMUM_CLUSTERS_TO_CONFIRM);
    clusters
}

fn read_values(reader: &ProcessMemoryReader, addresses: &[usize]) -> Vec<f64> {
    addresses
        .iter()
        .filter_map(|&addr| reader.read_f64(addr).filter(|&v| is_plausible_position(v)))
        .collect()
}

fn select_position(values: &[f64]) -> Option<f64> {
    if values.is_empty() {
        return None;
    }
    let mut sorted = values.to_vec();
    sorted.sort_by(|a, b| a.total_cmp(b));
    let median = sorted[sorted.len() / 2];

    sorted
        .into_iter()
        .filter(|&v| (v - median).abs() <= CLUSTER_TOLERANCE_SECONDS)
        .max_by(|a, b| a.total_cmp(b))
}
