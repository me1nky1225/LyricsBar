//! 设置的读写与变更广播：`%LOCALAPPDATA%\LyricsBar\settings.json`，
//! 改动立即落盘（原子写：临时文件 + `MoveFileEx(REPLACE_EXISTING)`），没有"应用"按钮。

use std::fs;
use std::path::PathBuf;
use std::sync::RwLock;

use once_cell::sync::OnceCell;
use windows::Win32::Storage::FileSystem::{MoveFileExW, MOVEFILE_REPLACE_EXISTING};

use super::settings::AppSettings;
use crate::log;
use crate::util::WideStr;

struct Store {
    current: RwLock<AppSettings>,
}

static STORE: OnceCell<Store> = OnceCell::new();

fn store() -> &'static Store {
    STORE.get_or_init(|| Store {
        current: RwLock::new(AppSettings::default()),
    })
}

/// 设置目录：`%LOCALAPPDATA%\LyricsBar`。
pub fn directory() -> PathBuf {
    PathBuf::from(std::env::var("LOCALAPPDATA").unwrap_or_default()).join("LyricsBar")
}

/// 设置文件完整路径。
pub fn file_path() -> PathBuf {
    directory().join("settings.json")
}

/// 从磁盘读取设置；文件缺失或损坏时回落到默认值并保持可用，不 panic。
pub fn load() {
    let path = file_path();
    let existing = fs::read_to_string(&path).ok();
    let (mut settings, needs_write) = match existing {
        Some(text) => match serde_json::from_str::<AppSettings>(text.trim_start_matches('\u{FEFF}')) {
            Ok(parsed) => (parsed, false),
            Err(error) => {
                log::warn(
                    log::category::SETTINGS,
                    format!("设置文件读取失败，已回落到默认值: {error}"),
                );
                (AppSettings::default(), true)
            }
        },
        None => (AppSettings::default(), true),
    };
    settings.normalize();

    {
        let mut current = store().current.write().unwrap_or_else(|e| e.into_inner());
        *current = settings;
    }

    // 文件缺失或读不懂时立刻落一份默认值，用户才能看到并手改它。
    if needs_write {
        save();
    }
}

/// 当前设置快照；渲染与取词层直接读它。
pub fn current() -> AppSettings {
    store()
        .current
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
}

/// 整体替换当前设置并落盘。
pub fn apply(mut settings: AppSettings, _property: Option<&str>) {
    settings.normalize();
    {
        let mut current = store().current.write().unwrap_or_else(|e| e.into_inner());
        *current = settings;
    }

    save();
}

/// 在当前设置上做一次修改并落盘、广播。
pub fn update(mutate: impl FnOnce(&mut AppSettings), property: Option<&str>) {
    let mut settings = current();
    mutate(&mut settings);
    apply(settings, property);
}

/// 把当前设置写入磁盘；失败只记日志，不影响运行中的界面。
pub fn save() {
    let settings = current();
    let Ok(json) = serde_json::to_string_pretty(&settings) else {
        log::warn(log::category::SETTINGS, "设置文件保存失败: 序列化失败");
        return;
    };

    let path = file_path();
    if let Some(parent) = path.parent() {
        if let Err(error) = fs::create_dir_all(parent) {
            log::warn(
                log::category::SETTINGS,
                format!("设置文件保存失败: {error}"),
            );
            return;
        }
    }

    let temp = path.with_extension("json.tmp");
    if let Err(error) = fs::write(&temp, json.as_bytes()) {
        log::warn(
            log::category::SETTINGS,
            format!("设置文件保存失败: {error}"),
        );
        return;
    }

    let from = WideStr::new(&temp.to_string_lossy());
    let to = WideStr::new(&path.to_string_lossy());
    let moved = unsafe { MoveFileExW(from.as_pcwstr(), to.as_pcwstr(), MOVEFILE_REPLACE_EXISTING) };
    if let Err(error) = moved {
        log::warn(
            log::category::SETTINGS,
            format!("设置文件保存失败: {error}"),
        );
        let _ = fs::remove_file(&temp);
    }
}
