//! 闲置工作集裁剪：每 30 秒巡检一次，无播放持续满 1 分钟调一次 `EmptyWorkingSet`，
//! 恢复播放时复原等待下次闲置；`LYRICSBAR_TRIM=0` 可关闭（用于内存对照评测）。

use std::time::{Duration, Instant};

use windows::Win32::System::ProcessStatus::K32EmptyWorkingSet;
use windows::Win32::System::Threading::GetCurrentProcess;

use crate::log;

const IDLE_THRESHOLD: Duration = Duration::from_secs(60);
pub const SURVEY_INTERVAL_MS: u32 = 30_000;

pub struct WorkingSetTrimmer {
    last_active_at: Instant,
    trimmed: bool,
    disabled: bool,
}

impl WorkingSetTrimmer {
    pub fn new() -> Self {
        let disabled = std::env::var("LYRICSBAR_TRIM")
            .ok()
            .is_some_and(|v| v.trim() == "0");
        Self {
            last_active_at: Instant::now(),
            trimmed: false,
            disabled,
        }
    }

    pub fn survey(&mut self, is_playing: bool) {
        if self.disabled {
            return;
        }
        if is_playing {
            self.last_active_at = Instant::now();
            self.trimmed = false;
            return;
        }
        if self.trimmed || self.last_active_at.elapsed() < IDLE_THRESHOLD {
            return;
        }

        let ok = unsafe { K32EmptyWorkingSet(GetCurrentProcess()) }.as_bool();
        if ok {
            self.trimmed = true;
            log::info(
                log::category::MEMORY,
                "程序已闲置超过 1 分钟，将闲置工作集交还操作系统。",
            );
        }
    }
}
