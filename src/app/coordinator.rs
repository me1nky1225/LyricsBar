//! 歌词协调器：把 SMTC 媒体流与后台取词串在一起，管理 LRU 缓存、15s×3 重试，并通过 `PostMessageW` 通知界面线程。

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

use crate::config::store as settings_store;
use crate::log;
use crate::lyrics::cache::{self, CacheLookup, LyricsCache, DEFAULT_CACHE_CAPACITY};
use crate::lyrics::service;
use crate::lyrics::{LyricsRequest, LyricsResult};
use crate::media::netease_pos::NeteasePositionService;
use crate::media::queue::NeteaseQueueService;
use crate::media::smtc::{SmtcReader, TransportCommand};
use crate::media::{source, MediaSnapshot};

const FETCH_RETRY_DELAY: Duration = Duration::from_secs(15);
const MAX_FETCH_RETRIES: u32 = 3;

struct FetchJob {
    generation: u64,
    track_key: String,
    cache_key: String,
    snapshot: MediaSnapshot,
    attempt: u32,
}

struct SharedState {
    latest: MediaSnapshot,
    latest_track_key: String,
    generation: u64,
    cache: LyricsCache,
}

pub struct Coordinator {
    shared: Arc<Mutex<SharedState>>,
    latest_gen: Arc<AtomicU64>,
    stop_flag: Arc<AtomicBool>,
    smtc: Option<SmtcReader>,
    job_tx: Option<Sender<FetchJob>>,
    worker_handle: Option<JoinHandle<()>>,
    retry_handle: Option<JoinHandle<()>>,
}

impl Coordinator {
    pub fn start(notify_hwnd: HWND, notify_msg: u32) -> Self {
        let shared = Arc::new(Mutex::new(SharedState {
            latest: MediaSnapshot::disconnected(),
            latest_track_key: String::new(),
            generation: 0,
            cache: LyricsCache::new(DEFAULT_CACHE_CAPACITY),
        }));
        let latest_gen = Arc::new(AtomicU64::new(0));
        let stop_flag = Arc::new(AtomicBool::new(false));
        let (job_tx, job_rx) = mpsc::channel::<FetchJob>();

        let worker_shared = Arc::clone(&shared);
        let worker_gen = Arc::clone(&latest_gen);
        let worker_stop = Arc::clone(&stop_flag);
        let worker_tx = job_tx.clone();
        let notify_raw = notify_hwnd.0 as usize;

        let media_shared = Arc::clone(&shared);
        let media_gen = Arc::clone(&latest_gen);
        let media_tx = job_tx.clone();

        let smtc = SmtcReader::start(move |snapshot| {
            on_media_snapshot(
                snapshot,
                &media_shared,
                &media_gen,
                &media_tx,
                notify_raw,
                notify_msg,
            );
        });
        let netease_pos = Arc::clone(smtc.netease_position());

        let worker_handle = thread::Builder::new()
            .name("lyrics-fetch".to_string())
            .spawn(move || {
                fetch_worker(
                    job_rx,
                    worker_tx,
                    worker_shared,
                    worker_gen,
                    worker_stop,
                    netease_pos,
                    notify_raw,
                    notify_msg,
                );
            })
            .ok();

        Self {
            shared,
            latest_gen,
            stop_flag,
            smtc: Some(smtc),
            job_tx: Some(job_tx),
            worker_handle,
            retry_handle: None,
        }
    }

    pub fn latest(&self) -> MediaSnapshot {
        match self.shared.lock() {
            Ok(guard) => guard.latest.clone(),
            Err(poisoned) => poisoned.into_inner().latest.clone(),
        }
    }

    pub fn on_settings_changed(&self, property_name: Option<&str>) {
        if !cache::should_clear_cache(property_name) {
            return;
        }
        let settings = settings_store::current();
        let mut job_to_send = None;
        if let Ok(mut guard) = self.shared.lock() {
            guard.cache.clear();
            if guard.latest.is_connected && !guard.latest.title.trim().is_empty() {
                guard.generation += 1;
                let gen = guard.generation;
                self.latest_gen.store(gen, Ordering::SeqCst);
                if !service::should_fetch_for_source(
                    &guard.latest.source_id,
                    settings.AllowBrowserAndVideoLyrics,
                ) {
                    guard.latest.lyrics = None;
                    guard.latest.lyrics_lookup_completed = true;
                } else {
                    guard.latest.lyrics = None;
                    guard.latest.lyrics_lookup_completed = false;
                    let cache_key = guard.latest.lyrics_cache_key();
                    let track_key = guard.latest_track_key.clone();
                    let snapshot = guard.latest.clone();
                    job_to_send = Some(FetchJob {
                        generation: gen,
                        track_key,
                        cache_key,
                        snapshot,
                        attempt: 0,
                    });
                }
            }
        }
        if let (Some(tx), Some(job)) = (&self.job_tx, job_to_send) {
            let _ = tx.send(job);
        }
    }

    pub fn reset_lyrics_position(&self) {
        if let Some(smtc) = &self.smtc {
            smtc.reset_local_clock();
        }
    }

    pub fn nudge_lyrics_position(&self, seconds: f64) {
        if let Some(smtc) = &self.smtc {
            smtc.nudge_local_clock(seconds);
        }
    }

    pub fn send_transport(&self, command: TransportCommand) {
        if let Some(smtc) = &self.smtc {
            smtc.send_transport(command);
        }
    }

    pub fn stop(&mut self) {
        self.stop_flag.store(true, Ordering::SeqCst);
        self.latest_gen.fetch_add(1, Ordering::SeqCst);
        if let Some(mut smtc) = self.smtc.take() {
            smtc.stop();
        }
        self.job_tx.take();
        if let Some(h) = self.worker_handle.take() {
            let _ = h.join();
        }
        if let Some(h) = self.retry_handle.take() {
            let _ = h.join();
        }
    }
}

impl Drop for Coordinator {
    fn drop(&mut self) {
        self.stop();
    }
}

fn on_media_snapshot(
    snapshot: MediaSnapshot,
    shared: &Arc<Mutex<SharedState>>,
    latest_gen: &Arc<AtomicU64>,
    job_tx: &Sender<FetchJob>,
    notify_raw: usize,
    notify_msg: u32,
) {
    let key = snapshot.track_key();
    let settings = settings_store::current();

    let fetch_job: Option<FetchJob>;
    {
        let mut guard = match shared.lock() {
            Ok(g) => g,
            Err(p) => p.into_inner(),
        };

        if key == guard.latest_track_key && snapshot.is_connected == guard.latest.is_connected {
            let lyrics = guard.latest.lyrics.clone();
            let completed = guard.latest.lyrics_lookup_completed;
            guard.latest = MediaSnapshot {
                lyrics,
                lyrics_lookup_completed: completed,
                ..snapshot
            };
            post_notify(notify_raw, notify_msg);
            return;
        }

        guard.latest_track_key = key.clone();
        guard.generation += 1;
        let gen = guard.generation;
        latest_gen.store(gen, Ordering::SeqCst);

        if !snapshot.title.trim().is_empty() {
            log::info(
                log::category::LYRICS,
                format!(
                    "换歌: {} — {}（{}）",
                    snapshot.title, snapshot.artist, snapshot.source_name
                ),
            );
        }

        if !snapshot.is_connected || snapshot.title.trim().is_empty() {
            guard.latest = snapshot;
            post_notify(notify_raw, notify_msg);
            return;
        }

        if !service::should_fetch_for_source(&snapshot.source_id, settings.AllowBrowserAndVideoLyrics)
        {
            guard.latest = MediaSnapshot {
                lyrics: None,
                lyrics_lookup_completed: true,
                ..snapshot
            };
            post_notify(notify_raw, notify_msg);
            return;
        }

        if let CacheLookup::Hit(cached_opt) = guard.cache.get(&snapshot.lyrics_cache_key()) {
            log::info(
                log::category::LYRICS,
                format!("缓存命中: {} — {}", snapshot.title, snapshot.artist),
            );
            guard.latest = MediaSnapshot {
                lyrics: cached_opt,
                lyrics_lookup_completed: true,
                ..snapshot
            };
            post_notify(notify_raw, notify_msg);
            return;
        }

        let cache_key = snapshot.lyrics_cache_key();
        guard.latest = MediaSnapshot {
            lyrics: None,
            lyrics_lookup_completed: false,
            ..snapshot.clone()
        };
        fetch_job = Some(FetchJob {
            generation: gen,
            track_key: key,
            cache_key,
            snapshot,
            attempt: 0,
        });
    }

    post_notify(notify_raw, notify_msg);

    if let Some(job) = fetch_job {
        let _ = job_tx.send(job);
    }
}

fn fetch_worker(
    rx: Receiver<FetchJob>,
    tx: Sender<FetchJob>,
    shared: Arc<Mutex<SharedState>>,
    latest_gen: Arc<AtomicU64>,
    stop_flag: Arc<AtomicBool>,
    netease_pos: Arc<NeteasePositionService>,
    notify_raw: usize,
    notify_msg: u32,
) {
    let mut queue_service = NeteaseQueueService::new();

    while let Ok(job) = rx.recv() {
        if stop_flag.load(Ordering::Relaxed) {
            break;
        }
        if job.generation != latest_gen.load(Ordering::Relaxed) {
            continue;
        }

        let settings = settings_store::current();
        let netease_song_id = if source::is_netease(&job.snapshot.source_id) {
            netease_pos
                .get_signature_song_id()
                .or_else(|| queue_service.try_resolve_song_id(&job.snapshot.title, &job.snapshot.artist))
        } else {
            None
        };

        let request = LyricsRequest {
            title: job.snapshot.title.clone(),
            artist: job.snapshot.artist.clone(),
            album: job.snapshot.album.clone(),
            duration_seconds: (job.snapshot.duration > 0.0).then_some(job.snapshot.duration),
            netease_song_id,
            playback_source_id: job.snapshot.source_id.clone(),
            filter_info_lines: settings.LyricsInfoLineFilterEnabled,
            artist_separators: settings.LyricsArtistSeparators.clone(),
        };

        let result = service::get_lyrics(&request, &settings);
        if stop_flag.load(Ordering::Relaxed)
            || job.generation != latest_gen.load(Ordering::Relaxed)
        {
            continue;
        }

        let succeeded = result.is_some();
        let attempt = job.attempt;
        if let Some(res) = result {
            let arc = Arc::new(res);
            apply_lyrics(&shared, &job.track_key, &job.cache_key, job.generation, Some(arc), true);
        } else {
            let cache_negative = attempt >= MAX_FETCH_RETRIES;
            apply_lyrics(&shared, &job.track_key, &job.cache_key, job.generation, None, cache_negative);
            if attempt < MAX_FETCH_RETRIES {
                schedule_retry(
                    tx.clone(),
                    Arc::clone(&latest_gen),
                    Arc::clone(&stop_flag),
                    job,
                );
            }
        }

        if succeeded || attempt == 0 {
            post_notify(notify_raw, notify_msg);
        }
    }
}

fn apply_lyrics(
    shared: &Arc<Mutex<SharedState>>,
    track_key: &str,
    cache_key: &str,
    generation: u64,
    lyrics: Option<Arc<LyricsResult>>,
    write_cache: bool,
) {
    let mut guard = match shared.lock() {
        Ok(g) => g,
        Err(p) => p.into_inner(),
    };
    if guard.generation != generation || guard.latest_track_key != track_key {
        return;
    }
    if write_cache {
        guard.cache.insert(cache_key.to_string(), lyrics.clone());
    }
    guard.latest.lyrics = lyrics;
    guard.latest.lyrics_lookup_completed = true;
}

fn schedule_retry(
    tx: Sender<FetchJob>,
    latest_gen: Arc<AtomicU64>,
    stop_flag: Arc<AtomicBool>,
    job: FetchJob,
) {
    let next_attempt = job.attempt + 1;
    let _ = thread::Builder::new()
        .name("lyrics-retry".to_string())
        .spawn(move || {
            let deadline = std::time::Instant::now() + FETCH_RETRY_DELAY;
            while std::time::Instant::now() < deadline {
                if stop_flag.load(Ordering::Relaxed)
                    || job.generation != latest_gen.load(Ordering::Relaxed)
                {
                    return;
                }
                thread::sleep(Duration::from_millis(250));
            }
            if stop_flag.load(Ordering::Relaxed)
                || job.generation != latest_gen.load(Ordering::Relaxed)
            {
                return;
            }
            log::info(
                log::category::LYRICS,
                format!(
                    "第 {}/{} 次重试取词: {} — {}",
                    next_attempt, MAX_FETCH_RETRIES, job.snapshot.title, job.snapshot.artist
                ),
            );
            let _ = tx.send(FetchJob {
                attempt: next_attempt,
                ..job
            });
        });
}

fn post_notify(notify_raw: usize, notify_msg: u32) {
    if notify_raw != 0 {
        let hwnd = HWND(notify_raw as *mut std::ffi::c_void);
        unsafe {
            let _ = PostMessageW(Some(hwnd), notify_msg, WPARAM(0), LPARAM(0));
        }
    }
}
