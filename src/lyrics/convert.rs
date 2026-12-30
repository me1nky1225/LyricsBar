//! 中文简繁转换：使用 Windows 原生 `LCMapStringEx`（零词典常驻内存）+ 256 条 LRU 缓存。

use std::collections::VecDeque;
use std::sync::Mutex;

use once_cell::sync::OnceCell;
use windows::core::PCWSTR;
use windows::Win32::Foundation::LPARAM;
use windows::Win32::Globalization::{
    LCMapStringEx, LCMAP_SIMPLIFIED_CHINESE, LCMAP_TRADITIONAL_CHINESE,
};

use crate::config::settings::LyricsChineseConversionMode;

const CACHE_CAPACITY: usize = 256;

struct ConversionCache {
    entries: VecDeque<((u8, String), String)>,
}

impl ConversionCache {
    fn new() -> Self {
        Self {
            entries: VecDeque::with_capacity(CACHE_CAPACITY),
        }
    }

    fn get(&mut self, mode: u8, text: &str) -> Option<String> {
        let pos = self
            .entries
            .iter()
            .position(|((m, k), _)| *m == mode && k == text)?;
        let item = self.entries.remove(pos)?;
        let out = item.1.clone();
        self.entries.push_back(item);
        Some(out)
    }

    fn insert(&mut self, mode: u8, text: String, converted: String) {
        if let Some(pos) = self
            .entries
            .iter()
            .position(|((m, k), _)| *m == mode && k == &text)
        {
            self.entries.remove(pos);
        } else if self.entries.len() >= CACHE_CAPACITY {
            self.entries.pop_front();
        }
        self.entries.push_back(((mode, text), converted));
    }
}

static CACHE: OnceCell<Mutex<ConversionCache>> = OnceCell::new();

pub fn convert(text: &str, mode: LyricsChineseConversionMode) -> String {
    if text.is_empty() || matches!(mode, LyricsChineseConversionMode::None | LyricsChineseConversionMode::Unknown) {
        return text.to_string();
    }

    let mode_tag = match mode {
        LyricsChineseConversionMode::SimplifiedToTraditional => 1u8,
        LyricsChineseConversionMode::TraditionalToSimplified => 2u8,
        _ => return text.to_string(),
    };

    let cache = CACHE.get_or_init(|| Mutex::new(ConversionCache::new()));
    if let Ok(mut guard) = cache.lock() {
        if let Some(hit) = guard.get(mode_tag, text) {
            return hit;
        }
    }

    let converted = lcmap_convert(text, mode);
    if let Ok(mut guard) = cache.lock() {
        guard.insert(mode_tag, text.to_string(), converted.clone());
    }
    converted
}

fn lcmap_convert(text: &str, mode: LyricsChineseConversionMode) -> String {
    let flags = match mode {
        LyricsChineseConversionMode::SimplifiedToTraditional => LCMAP_TRADITIONAL_CHINESE,
        LyricsChineseConversionMode::TraditionalToSimplified => LCMAP_SIMPLIFIED_CHINESE,
        _ => return text.to_string(),
    };

    let src: Vec<u16> = text.encode_utf16().collect();
    if src.is_empty() {
        return String::new();
    }
    let mut dst = vec![0u16; src.len() + 16];
    let written = unsafe {
        LCMapStringEx(
            PCWSTR::null(),
            flags,
            &src,
            Some(&mut dst),
            None,
            None,
            LPARAM(0),
        )
    };
    if written <= 0 {
        return text.to_string();
    }
    String::from_utf16_lossy(&dst[..written as usize])
        .trim_end_matches('\0')
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converts_simplified_and_traditional_chinese() {
        let trad = convert("简体中文歌词", LyricsChineseConversionMode::SimplifiedToTraditional);
        assert_eq!(trad, "簡體中文歌詞");
        let simp = convert(&trad, LyricsChineseConversionMode::TraditionalToSimplified);
        assert_eq!(simp, "简体中文歌词");
    }
}
