//! 日志：`%LOCALAPPDATA%\LyricsBar\lyricsbar.log`，行格式与 C# 版一致，超过 1MB 整体清空重写。
//! 写失败静默——日志自身永不抛、永不影响主流程。

use std::fmt::Write as _;
use std::fs::{self, OpenOptions};
use std::io::Write as _;
use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard};

use once_cell::sync::OnceCell;
use windows::Win32::System::SystemInformation::GetLocalTime;

/// 日志分类全集（13 个，不自创）。
pub mod category {
    pub const APP: &str = "App";
    pub const SETTINGS: &str = "Settings";
    pub const STARTUP: &str = "Startup";
    pub const TRAY: &str = "Tray";
    pub const MEMORY: &str = "Memory";
    pub const DIAGNOSE: &str = "Diagnose";
    pub const PREVIEW: &str = "Preview";
    pub const COVER: &str = "Cover";
    pub const ICON: &str = "Icon";
    pub const LYRICS: &str = "Lyrics";
    pub const MEDIA: &str = "Media";
    pub const TRANSPORT: &str = "Transport";
    pub const TASKBAR: &str = "Taskbar";
}

const MAXIMUM_BYTES: u64 = 1024 * 1024;

struct Logger {
    path: PathBuf,
    write_lock: Mutex<()>,
}

static LOGGER: OnceCell<Logger> = OnceCell::new();

pub fn init(path: PathBuf) {
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let _ = LOGGER.set(Logger {
        path,
        write_lock: Mutex::new(()),
    });
}

pub fn info(category: &str, message: impl AsRef<str>) {
    write("Info", category, message.as_ref(), None);
}

pub fn warn(category: &str, message: impl AsRef<str>) {
    write("Warning", category, message.as_ref(), None);
}

pub fn error(category: &str, message: impl AsRef<str>) {
    write("Error", category, message.as_ref(), None);
}

/// 带附加现场（异常栈）的错误日志，附加内容另起一行。
pub fn error_with(category: &str, message: impl AsRef<str>, detail: impl AsRef<str>) {
    write("Error", category, message.as_ref(), Some(detail.as_ref()));
}

fn write(level: &str, category: &str, message: &str, detail: Option<&str>) {
    let Some(logger) = LOGGER.get() else {
        return;
    };
    let _guard: MutexGuard<()> = match logger.write_lock.lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    };

    let now = unsafe { GetLocalTime() };
    let mut line = String::with_capacity(96 + message.len());
    let _ = write!(
        line,
        "{:04}-{:02}-{:02} {:02}:{:02}:{:02}.{:03} [{}] [{}] {}",
        now.wYear,
        now.wMonth,
        now.wDay,
        now.wHour,
        now.wMinute,
        now.wSecond,
        now.wMilliseconds,
        level,
        category,
        message
    );
    if let Some(detail) = detail {
        line.push_str("\r\n");
        line.push_str(detail);
    }
    line.push_str("\r\n");

    if let Ok(metadata) = fs::metadata(&logger.path) {
        if metadata.len() > MAXIMUM_BYTES {
            let _ = fs::write(&logger.path, b"");
        }
    }

    if let Ok(mut file) = OpenOptions::new()
        .create(true)
        .append(true)
        .open(&logger.path)
    {
        let _ = file.write_all(line.as_bytes());
    }
}
