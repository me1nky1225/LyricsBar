//! 歌词内存 LRU 缓存：容量 64 条 + 4MB 估算内存上限 + 30 秒空结果 TTL。

use std::collections::VecDeque;
use std::sync::Arc;
use std::time::{Duration, Instant};

use super::LyricsResult;

pub const DEFAULT_CACHE_CAPACITY: usize = 64;
pub const DEFAULT_BUDGET_BYTES: usize = 4 * 1024 * 1024;
pub const NEGATIVE_ENTRY_TTL: Duration = Duration::from_secs(30);

struct CacheEntry {
    key: String,
    value: Option<Arc<LyricsResult>>,
    estimated_bytes: usize,
    expires_at: Option<Instant>,
}

/// 缓存查询结果：未命中 / 命中歌词 / 命中短时负缓存（30s 内不再重复请求）。
#[derive(Clone, Debug)]
pub enum CacheLookup {
    Miss,
    Hit(Option<Arc<LyricsResult>>),
}

pub struct LyricsCache {
    capacity: usize,
    budget_bytes: usize,
    total_bytes: usize,
    entries: VecDeque<CacheEntry>,
}

impl LyricsCache {
    pub fn new(capacity: usize) -> Self {
        Self::with_budget(capacity, DEFAULT_BUDGET_BYTES)
    }

    pub fn with_budget(capacity: usize, budget_bytes: usize) -> Self {
        Self {
            capacity: capacity.max(1),
            budget_bytes: budget_bytes.max(1024),
            total_bytes: 0,
            entries: VecDeque::with_capacity(capacity.max(1)),
        }
    }

    pub fn get(&mut self, key: &str) -> CacheLookup {
        self.evict_expired();
        let Some(pos) = self.entries.iter().position(|e| e.key == key) else {
            return CacheLookup::Miss;
        };
        let entry = self.entries.remove(pos).expect("position valid");
        let val = entry.value.clone();
        self.entries.push_back(entry);
        CacheLookup::Hit(val)
    }

    pub fn insert(&mut self, key: String, value: Option<Arc<LyricsResult>>) {
        self.evict_expired();
        if let Some(pos) = self.entries.iter().position(|e| e.key == key) {
            if let Some(old) = self.entries.remove(pos) {
                self.total_bytes = self.total_bytes.saturating_sub(old.estimated_bytes);
            }
        }

        let estimated_bytes = estimate_entry_bytes(value.as_deref());
        let expires_at = if value.is_none() {
            Some(Instant::now() + NEGATIVE_ENTRY_TTL)
        } else {
            None
        };

        while !self.entries.is_empty()
            && (self.entries.len() >= self.capacity
                || self.total_bytes.saturating_add(estimated_bytes) > self.budget_bytes)
        {
            if let Some(old) = self.entries.pop_front() {
                self.total_bytes = self.total_bytes.saturating_sub(old.estimated_bytes);
            }
        }

        self.total_bytes = self.total_bytes.saturating_add(estimated_bytes);
        self.entries.push_back(CacheEntry {
            key,
            value,
            estimated_bytes,
            expires_at,
        });
    }

    pub fn clear(&mut self) {
        self.entries.clear();
        self.total_bytes = 0;
    }

    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    #[cfg(test)]
    pub fn estimated_bytes(&self) -> usize {
        self.total_bytes
    }

    fn evict_expired(&mut self) {
        let now = Instant::now();
        let mut idx = 0;
        while idx < self.entries.len() {
            if self.entries[idx]
                .expires_at
                .is_some_and(|exp| now >= exp)
            {
                if let Some(old) = self.entries.remove(idx) {
                    self.total_bytes = self.total_bytes.saturating_sub(old.estimated_bytes);
                }
            } else {
                idx += 1;
            }
        }
    }
}

fn estimate_entry_bytes(result: Option<&LyricsResult>) -> usize {
    const OBJECT_OVERHEAD: usize = 48;
    const STRING_OVERHEAD: usize = 24;
    const WORD_OVERHEAD: usize = 24;
    const REF_BYTES: usize = 8;

    let Some(res) = result else {
        return OBJECT_OVERHEAD;
    };
    let doc = &res.document;
    if doc.lines.is_empty() {
        return OBJECT_OVERHEAD;
    }
    let str_bytes = |s: &str| -> usize {
        if s.is_empty() {
            0
        } else {
            STRING_OVERHEAD + s.encode_utf16().count() * 2
        }
    };

    let mut total = OBJECT_OVERHEAD + str_bytes(&doc.source_format);
    for line in &doc.lines {
        total += OBJECT_OVERHEAD + REF_BYTES + str_bytes(&line.text);
        if let Some(t) = &line.translation {
            total += str_bytes(t);
        }
        if let Some(r) = &line.romanization {
            total += str_bytes(r);
        }
        if !line.words.is_empty() {
            total += OBJECT_OVERHEAD + line.words.len() * WORD_OVERHEAD;
            for w in &line.words {
                total += str_bytes(&w.text);
            }
        }
    }
    total
}

/// 只有影响取词结果的设置变更才清缓存。
pub fn should_clear_cache(property_name: Option<&str>) -> bool {
    match property_name {
        None => true,
        Some(name) => matches!(
            name,
            "LyricsSource"
                | "LyricsMatchStrictness"
                | "LyricsInfoLineFilterEnabled"
                | "LyricsArtistSeparators"
                | "AllowBrowserAndVideoLyrics"
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lyrics::{LyricDocument, LyricLine};

    #[test]
    fn budget_evicts_large_documents_under_4mb() {
        let mut cache = LyricsCache::with_budget(64, 1500);
        let big_text = "啊".repeat(200);
        let mk_doc = || {
            Arc::new(LyricsResult::found(
                "QQMusic",
                LyricDocument {
                    lines: vec![LyricLine {
                        start: 0.0,
                        end: 5.0,
                        text: big_text.clone(),
                        words: vec![],
                        translation: None,
                        romanization: None,
                        is_background: false,
                    }],
                    sync_type: crate::lyrics::LyricsSyncType::LineSynced,
                    source_format: "Lrc".to_string(),
                },
                90,
            ))
        };

        cache.insert("k1".into(), Some(mk_doc()));
        cache.insert("k2".into(), Some(mk_doc()));
        cache.insert("k3".into(), Some(mk_doc()));
        cache.insert("k4".into(), Some(mk_doc()));
        assert!(cache.estimated_bytes() <= 1500);
        assert!(cache.len() <= 3);
    }

    #[test]
    fn caches_none_briefly_and_allows_clear() {
        let mut cache = LyricsCache::new(8);
        cache.insert("miss".into(), None);
        assert!(matches!(cache.get("miss"), CacheLookup::Hit(None)));
        cache.clear();
        assert!(matches!(cache.get("miss"), CacheLookup::Miss));
    }
}
