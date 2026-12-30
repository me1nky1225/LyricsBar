//! 歌词解析：格式识别、LRC / YRC / 逐字行解析、占位/信息行过滤、译文配对、时间补齐。

use super::{LyricDocument, LyricLine, LyricWord, LyricsRequest, LyricsSyncType};

const TRANSLATION_MATCH_TOLERANCE_SECONDS: f64 = 0.5;
const DEFAULT_TAIL_SECONDS: f64 = 5.0;
const MAXIMUM_INFO_LINE_DROP_RATIO: f64 = 0.5;
const MAX_PLACEHOLDER_TRAILING_CHARS: usize = 2;

const PLACEHOLDER_MARKERS: &[&str] = &[
    "暂无歌词",
    "暫無歌詞",
    "暂无歌词。",
    "该歌曲暂无歌词",
    "該歌曲暫無歌詞",
    "此歌曲暂无歌词",
    "歌词加载中",
    "歌詞載入中",
    "歌词制作中",
    "純音樂，請欣賞",
    "纯音乐，请欣赏",
    "纯音乐请欣赏",
    "此歌曲为没有填词的纯音乐",
    "此歌曲為沒有填詞的純音樂",
    "该歌曲为纯音乐",
    "該歌曲為純音樂",
    "此歌曲为纯音乐",
    "此歌曲為純音樂",
    "该歌曲为没有填词的纯音乐",
    "該歌曲為沒有填詞的純音樂",
    "这首歌是纯音乐",
    "這首歌是純音樂",
    "这是一首纯音乐",
    "這是一首純音樂",
    "没有歌词",
    "沒有歌詞",
    "无歌词",
    "無歌詞",
    "暂无歌词信息",
    "暫無歌詞信息",
    "暂无歌词内容",
    "暫無歌詞內容",
    "instrumental",
    "no lyrics",
    "lyrics not available",
    "no lyrics available",
    "lyrics unavailable",
];

const INFO_LINE_PREFIXES: &[&str] = &[
    "作词",
    "作詞",
    "作曲",
    "编曲",
    "編曲",
    "制作人",
    "製作人",
    "制作",
    "製作",
    "混音",
    "母带",
    "母帶",
    "录音",
    "錄音",
    "配唱",
    "和声",
    "和聲",
    "合声",
    "吉他",
    "贝斯",
    "貝斯",
    "键盘",
    "鍵盤",
    "弦乐",
    "弦樂",
    "监制",
    "監製",
    "统筹",
    "統籌",
    "策划",
    "策劃",
    "出品",
    "发行",
    "發行",
    "文案",
    "词",
    "曲",
    "lyrics by",
    "written by",
    "composed by",
    "arranged by",
    "produced by",
    "mixed by",
    "mastered by",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RawFormat {
    Unknown,
    YrcFull,
    QrcFull,
    Ttml,
    Yrc,
    Qrc,
    Krc,
    LyricifySyllable,
    LyricifyLines,
    Lrc,
    Unsynced,
}

impl RawFormat {
    pub fn name(self) -> &'static str {
        match self {
            RawFormat::Unknown => "Unknown",
            RawFormat::YrcFull => "YrcFull",
            RawFormat::QrcFull => "QrcFull",
            RawFormat::Ttml => "Ttml",
            RawFormat::Yrc => "Yrc",
            RawFormat::Qrc => "Qrc",
            RawFormat::Krc => "Krc",
            RawFormat::LyricifySyllable => "LyricifySyllable",
            RawFormat::LyricifyLines => "LyricifyLines",
            RawFormat::Lrc => "Lrc",
            RawFormat::Unsynced => "Unsynced",
        }
    }

    pub fn is_syllable(self) -> bool {
        matches!(
            self,
            RawFormat::YrcFull
                | RawFormat::QrcFull
                | RawFormat::Yrc
                | RawFormat::Qrc
                | RawFormat::Krc
                | RawFormat::LyricifySyllable
        )
    }
}

struct DraftLine {
    start: f64,
    end: Option<f64>,
    text: String,
    words: Vec<LyricWord>,
    translation: Option<String>,
    romanization: Option<String>,
    is_background: bool,
}

pub fn detect_format(text: &str) -> RawFormat {
    let trimmed = text.trim_start();
    if trimmed.is_empty() {
        return RawFormat::Unknown;
    }

    if trimmed.starts_with('{') {
        if extract_yrc_full_json(text).is_some() {
            return RawFormat::YrcFull;
        }
    }

    if trimmed.starts_with('<') {
        if extract_qrc_full_xml(text).is_some() {
            return RawFormat::QrcFull;
        }
        if is_ttml_document(trimmed) {
            return RawFormat::Ttml;
        }
    }

    let line_fmt = detect_lines_format(text);
    if line_fmt != RawFormat::Unknown {
        return line_fmt;
    }

    if !trimmed.starts_with('{') && !trimmed.starts_with('<') && trimmed.lines().any(|l| !l.trim().is_empty()) {
        return RawFormat::Unsynced;
    }

    RawFormat::Unknown
}

fn detect_lines_format(text: &str) -> RawFormat {
    let mut has_yrc = false;
    let mut has_krc = false;
    let mut has_qrc = false;
    let mut has_ls = false;
    let mut has_bracketed = false;
    let mut has_any_syllable = false;
    let mut has_lrc = false;

    for raw_line in text.lines() {
        let line = raw_line.trim_start();
        if line.is_empty() {
            continue;
        }
        if is_krc_line(line) {
            has_krc = true;
        } else if is_yrc_line(line) {
            has_yrc = true;
        } else if is_lyricify_syllable_line(line) {
            has_ls = true;
        } else if is_qrc_line(line) {
            has_qrc = true;
        } else if parse_bracketed_header(line).is_some() {
            has_bracketed = true;
            if contains_syllable_span(line) {
                has_any_syllable = true;
            }
        } else if line_has_lrc_timestamp(line) {
            has_lrc = true;
        }
    }

    if has_krc {
        RawFormat::Krc
    } else if has_yrc {
        RawFormat::Yrc
    } else if has_ls {
        RawFormat::LyricifySyllable
    } else if has_qrc {
        RawFormat::Qrc
    } else if has_bracketed && !has_any_syllable {
        RawFormat::LyricifyLines
    } else if has_lrc {
        RawFormat::Lrc
    } else {
        RawFormat::Unknown
    }
}

pub fn parse(
    raw_text: &str,
    translation_text: Option<&str>,
    romanization_text: Option<&str>,
    request: Option<&LyricsRequest>,
    duration_seconds: Option<f64>,
    filter_info_lines: bool,
) -> LyricDocument {
    if raw_text.trim().is_empty() {
        return LyricDocument::empty();
    }

    let format = detect_format(raw_text);
    if format == RawFormat::Unknown {
        return LyricDocument::empty();
    }

    let body = match format {
        RawFormat::YrcFull => extract_yrc_full_json(raw_text).unwrap_or_else(|| raw_text.to_string()),
        RawFormat::QrcFull => extract_qrc_full_xml(raw_text).unwrap_or_else(|| raw_text.to_string()),
        _ => raw_text.to_string(),
    };
    let effective_fmt = match format {
        RawFormat::YrcFull | RawFormat::QrcFull => {
            let inner = detect_lines_format(&body);
            if inner == RawFormat::Unknown && !body.trim().is_empty() && !body.trim_start().starts_with('<') {
                RawFormat::Unsynced
            } else {
                inner
            }
        }
        other => other,
    };

    let mut raw_drafts = match effective_fmt {
        RawFormat::Yrc => parse_yrc(&body),
        RawFormat::Qrc => parse_qrc(&body),
        RawFormat::LyricifySyllable => parse_lyricify_syllable(&body),
        RawFormat::Krc => parse_krc(&body),
        RawFormat::LyricifyLines => parse_bracketed_lines(&body),
        RawFormat::Lrc => parse_lrc(&body),
        RawFormat::Ttml => parse_ttml(&body),
        RawFormat::Unsynced => parse_unsynced(&body),
        _ => Vec::new(),
    };

    if raw_drafts.is_empty() {
        return LyricDocument {
            lines: Vec::new(),
            sync_type: if effective_fmt == RawFormat::Unsynced {
                LyricsSyncType::Unsynced
            } else {
                LyricsSyncType::Unknown
            },
            source_format: format.name().to_string(),
        };
    }

    let drop_mask = if filter_info_lines {
        let flagged: Vec<bool> = raw_drafts
            .iter()
            .enumerate()
            .map(|(i, d)| is_info_line(&d.text, i == 0, request))
            .collect();
        resolve_info_drop_mask(&flagged)
    } else {
        vec![false; raw_drafts.len()]
    };

    let translations = translation_text.map(parse_timestamped_text).unwrap_or_default();
    let romanizations = romanization_text.map(parse_timestamped_text).unwrap_or_default();

    let mut kept = Vec::with_capacity(raw_drafts.len());
    for (idx, mut draft) in raw_drafts.drain(..).enumerate() {
        if drop_mask.get(idx).copied().unwrap_or(false) {
            continue;
        }
        if draft.text.trim().is_empty() || is_placeholder(&draft.text) {
            continue;
        }
        if draft.translation.is_none() {
            draft.translation = find_nearby_text(&translations, draft.start);
        }
        if draft.romanization.is_none() {
            draft.romanization = find_nearby_text(&romanizations, draft.start);
        }
        kept.push(draft);
    }

    if kept.is_empty() {
        return LyricDocument {
            lines: Vec::new(),
            sync_type: if effective_fmt == RawFormat::Unsynced {
                LyricsSyncType::Unsynced
            } else {
                LyricsSyncType::Unknown
            },
            source_format: format.name().to_string(),
        };
    }

    let resolved_duration = duration_seconds
        .or_else(|| request.and_then(|r| r.duration_seconds))
        .unwrap_or(0.0);

    let lines = if effective_fmt == RawFormat::Unsynced {
        kept.into_iter()
            .map(|d| LyricLine {
                start: 0.0,
                end: DEFAULT_TAIL_SECONDS,
                text: d.text.trim().to_string(),
                words: Vec::new(),
                translation: d.translation,
                romanization: d.romanization,
                is_background: false,
            })
            .collect()
    } else {
        resolve_timing(kept, resolved_duration)
    };

    let sync_type = if effective_fmt == RawFormat::Unsynced {
        LyricsSyncType::Unsynced
    } else {
        infer_sync_type(&lines)
    };

    LyricDocument {
        lines,
        sync_type,
        source_format: format.name().to_string(),
    }
}

fn infer_sync_type(lines: &[LyricLine]) -> LyricsSyncType {
    let mut with_words = 0usize;
    let mut without_words = 0usize;
    for line in lines {
        if line.words.len() >= 2 {
            with_words += 1;
        } else {
            without_words += 1;
        }
    }
    if with_words == 0 {
        LyricsSyncType::LineSynced
    } else if without_words == 0 {
        LyricsSyncType::SyllableSynced
    } else {
        LyricsSyncType::MixedSynced
    }
}

fn parse_timestamped_text(text: &str) -> Vec<(f64, String)> {
    if text.trim().is_empty() {
        return Vec::new();
    }
    let unwrapped = extract_qrc_full_xml(text);
    let body = unwrapped.as_deref().unwrap_or(text);
    let fmt = if is_ttml_document(body.trim_start()) {
        RawFormat::Ttml
    } else {
        detect_lines_format(body)
    };
    let drafts = match fmt {
        RawFormat::Yrc => parse_yrc(body),
        RawFormat::Qrc => parse_qrc(body),
        RawFormat::LyricifySyllable => parse_lyricify_syllable(body),
        RawFormat::Krc => parse_krc(body),
        RawFormat::LyricifyLines => parse_bracketed_lines(body),
        RawFormat::Ttml => parse_ttml(body),
        RawFormat::Lrc => parse_lrc(body),
        _ => parse_lrc(body),
    };
    let mut out: Vec<(f64, String)> = drafts
        .into_iter()
        .filter(|d| !d.text.trim().is_empty())
        .map(|d| (d.start, d.text.trim().to_string()))
        .collect();
    out.sort_by(|a, b| a.0.total_cmp(&b.0));
    out
}

fn find_nearby_text(fragments: &[(f64, String)], start: f64) -> Option<String> {
    let mut best_diff = TRANSLATION_MATCH_TOLERANCE_SECONDS;
    let mut best_text = None;
    for (ts, text) in fragments {
        let diff = (ts - start).abs();
        if diff <= best_diff {
            best_diff = diff;
            best_text = Some(text.clone());
        }
    }
    best_text
}

fn resolve_timing(mut drafts: Vec<DraftLine>, duration_seconds: f64) -> Vec<LyricLine> {
    let track_duration = if duration_seconds.is_finite() && duration_seconds > 0.0 {
        duration_seconds
    } else {
        0.0
    };

    drafts.retain(|d| d.start.is_finite() && !d.text.trim().is_empty());
    drafts.sort_by(|a, b| a.start.total_cmp(&b.start));

    let mut lines = Vec::with_capacity(drafts.len());
    for i in 0..drafts.len() {
        let start = drafts[i].start;
        let end = if let Some(explicit) = drafts[i].end.filter(|&e| e > start) {
            explicit
        } else if i + 1 < drafts.len() && drafts[i + 1].start > start {
            drafts[i + 1].start
        } else if track_duration > start {
            track_duration
        } else {
            start + DEFAULT_TAIL_SECONDS
        };

        let words = clamp_words(&drafts[i].words, start, end);
        lines.push(LyricLine {
            start,
            end,
            text: drafts[i].text.trim().to_string(),
            words,
            translation: drafts[i]
                .translation
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string),
            romanization: drafts[i]
                .romanization
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string),
            is_background: drafts[i].is_background,
        });
    }
    lines
}

fn clamp_words(words: &[LyricWord], start: f64, end: f64) -> Vec<LyricWord> {
    if words.is_empty() {
        return Vec::new();
    }
    let mut ordered: Vec<LyricWord> = words
        .iter()
        .filter(|w| !w.text.is_empty() && w.start.is_finite() && w.end.is_finite())
        .cloned()
        .collect();
    if ordered.is_empty() {
        return Vec::new();
    }
    ordered.sort_by(|a, b| a.start.total_cmp(&b.start));

    let offset = if ordered.last().unwrap().end <= start
        && ordered.last().unwrap().end > ordered.first().unwrap().start
    {
        start
    } else {
        0.0
    };

    let mut out = Vec::with_capacity(ordered.len());
    for w in ordered {
        let mut ws = (w.start + offset).clamp(start, end);
        let mut we = (w.end + offset).clamp(start, end);
        if we < ws {
            std::mem::swap(&mut ws, &mut we);
        }
        if we > ws {
            out.push(LyricWord {
                start: ws,
                end: we,
                text: w.text,
            });
        }
    }
    out
}

pub fn is_placeholder(text: &str) -> bool {
    if text.trim().is_empty() {
        return true;
    }
    let normalized = normalize_placeholder(text);
    if normalized.is_empty() {
        return true;
    }
    for marker in PLACEHOLDER_MARKERS {
        if normalized.eq_ignore_ascii_case(&normalize_placeholder(marker)) {
            return true;
        }
    }
    let required = normalized.chars().count().saturating_sub(MAX_PLACEHOLDER_TRAILING_CHARS);
    let norm_lower = normalized.to_lowercase();
    for marker in PLACEHOLDER_MARKERS {
        let shape = normalize_placeholder(marker);
        if shape.chars().count() >= required && norm_lower.contains(&shape.to_lowercase()) {
            return true;
        }
    }
    false
}

fn normalize_placeholder(text: &str) -> String {
    const EDGE_PUNCT: &[char] = &[
        '（', '）', '(', ')', '[', ']', '【', '】', '《', '》', '，', ',', '。', '.', '、', '~',
        '～', '-', '—', ':', '：', ';', '；',
    ];
    text.trim()
        .trim_matches(EDGE_PUNCT)
        .chars()
        .filter(|&c| c != ' ' && c != '\u{3000}' && c != '\t')
        .collect()
}

fn is_info_line(text: &str, is_first_line: bool, request: Option<&LyricsRequest>) -> bool {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return false;
    }
    let lower = trimmed.to_lowercase();
    for prefix in INFO_LINE_PREFIXES {
        if let Some(rest) = lower.strip_prefix(prefix) {
            let rest = rest.trim_start();
            if rest.starts_with(':') || rest.starts_with('：') || rest.starts_with('/') {
                return true;
            }
            if prefix.contains(" by") && (rest.is_empty() || rest.starts_with(' ')) {
                return true;
            }
        }
    }
    if is_first_line {
        if let Some(req) = request {
            if !req.title.trim().is_empty()
                && !req.artist.trim().is_empty()
                && lower.contains(&req.title.trim().to_lowercase())
                && lower.contains(&req.artist.trim().to_lowercase())
                && (trimmed.contains(" - ") || trimmed.contains(" — "))
            {
                return true;
            }
        }
    }
    false
}

fn resolve_info_drop_mask(flagged: &[bool]) -> Vec<bool> {
    if flagged.is_empty() {
        return Vec::new();
    }
    let count = flagged.iter().filter(|&&b| b).count();
    if count == 0
        || count == flagged.len()
        || (count as f64) > (flagged.len() as f64) * MAXIMUM_INFO_LINE_DROP_RATIO
    {
        return vec![false; flagged.len()];
    }
    flagged.to_vec()
}

fn parse_lrc(text: &str) -> Vec<DraftLine> {
    let mut drafts = Vec::new();
    for raw in text.lines() {
        let mut rest = raw.trim_start();
        let mut timestamps = Vec::new();
        while let Some((ts, after)) = parse_lrc_tag(rest) {
            timestamps.push(ts);
            rest = after;
        }
        if timestamps.is_empty() {
            continue;
        }
        let body = rest.trim();
        if body.is_empty() {
            continue;
        }
        for ts in timestamps {
            drafts.push(DraftLine {
                start: ts,
                end: None,
                text: body.to_string(),
                words: Vec::new(),
                translation: None,
                romanization: None,
                is_background: false,
            });
        }
    }
    drafts
}

fn parse_lrc_tag(s: &str) -> Option<(f64, &str)> {
    if !s.starts_with('[') {
        return None;
    }
    let close = s.find(']')?;
    let inner = &s[1..close];
    let ts = parse_lrc_time(inner)?;
    Some((ts, &s[close + 1..]))
}

fn parse_lrc_time(inner: &str) -> Option<f64> {
    let colon = inner.find(':')?;
    let mins: f64 = inner[..colon].parse().ok()?;
    let sec_part = &inner[colon + 1..];
    let (sec_str, frac_str) = if let Some(dot) = sec_part.find(['.', ':']) {
        (&sec_part[..dot], Some(&sec_part[dot + 1..]))
    } else {
        (sec_part, None)
    };
    if sec_str.is_empty() || sec_str.len() > 2 || !sec_str.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let secs: f64 = sec_str.parse().ok()?;
    let frac = match frac_str {
        Some(f) if !f.is_empty() && f.len() <= 3 && f.bytes().all(|b| b.is_ascii_digit()) => {
            let val: f64 = f.parse().ok()?;
            val / 10f64.powi(f.len() as i32)
        }
        None => 0.0,
        _ => return None,
    };
    Some(mins * 60.0 + secs + frac)
}

fn parse_yrc(text: &str) -> Vec<DraftLine> {
    let mut drafts = Vec::new();
    for raw in text.lines() {
        let line = raw.trim_start();
        let Some((start_ms, dur_ms, rest)) = parse_bracketed_header(line) else {
            continue;
        };
        let words = parse_paren_syllables(rest, true);
        if words.is_empty() {
            continue;
        }
        let full_text: String = words.iter().map(|w| w.text.as_str()).collect();
        drafts.push(DraftLine {
            start: start_ms as f64 / 1000.0,
            end: Some((start_ms + dur_ms) as f64 / 1000.0),
            text: full_text,
            words,
            translation: None,
            romanization: None,
            is_background: false,
        });
    }
    drafts
}

fn parse_qrc(text: &str) -> Vec<DraftLine> {
    let mut drafts = Vec::new();
    for raw in text.lines() {
        let line = raw.trim_start();
        let Some((start_ms, dur_ms, rest)) = parse_bracketed_header(line) else {
            continue;
        };
        let words = parse_qrc_syllables(rest);
        if words.is_empty() {
            continue;
        }
        let full_text: String = words.iter().map(|w| w.text.as_str()).collect();
        drafts.push(DraftLine {
            start: start_ms as f64 / 1000.0,
            end: Some((start_ms + dur_ms) as f64 / 1000.0),
            text: full_text,
            words,
            translation: None,
            romanization: None,
            is_background: false,
        });
    }
    drafts
}

fn parse_krc(text: &str) -> Vec<DraftLine> {
    let mut drafts = Vec::new();
    for raw in text.lines() {
        let line = raw.trim_start();
        let Some((start_ms, dur_ms, rest)) = parse_bracketed_header(line) else {
            continue;
        };
        let words = parse_angle_syllables(rest, start_ms);
        if words.is_empty() {
            continue;
        }
        let full_text: String = words.iter().map(|w| w.text.as_str()).collect();
        drafts.push(DraftLine {
            start: start_ms as f64 / 1000.0,
            end: Some((start_ms + dur_ms) as f64 / 1000.0),
            text: full_text,
            words,
            translation: None,
            romanization: None,
            is_background: false,
        });
    }
    drafts
}

fn parse_bracketed_lines(text: &str) -> Vec<DraftLine> {
    let mut drafts = Vec::new();
    for raw in text.lines() {
        let line = raw.trim_start();
        let Some((start_ms, end_ms, rest)) = parse_bracketed_header(line) else {
            continue;
        };
        let body = rest.trim();
        if body.is_empty() {
            continue;
        }
        drafts.push(DraftLine {
            start: start_ms as f64 / 1000.0,
            end: (end_ms > start_ms).then_some(end_ms as f64 / 1000.0),
            text: body.to_string(),
            words: Vec::new(),
            translation: None,
            romanization: None,
            is_background: false,
        });
    }
    drafts
}

fn parse_unsynced(text: &str) -> Vec<DraftLine> {
    text.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(|l| DraftLine {
            start: 0.0,
            end: Some(DEFAULT_TAIL_SECONDS),
            text: l.to_string(),
            words: Vec::new(),
            translation: None,
            romanization: None,
            is_background: false,
        })
        .collect()
}

/// 解析 `[start,second_num]rest`。
fn parse_bracketed_header(line: &str) -> Option<(i64, i64, &str)> {
    if !line.starts_with('[') {
        return None;
    }
    let close = line.find(']')?;
    let inner = &line[1..close];
    let (a, b) = inner.split_once(',')?;
    let start: i64 = a.parse().ok()?;
    let second: i64 = b.parse().ok()?;
    if start < 0 || second < 0 {
        return None;
    }
    Some((start, second, &line[close + 1..]))
}

/// 解析 YRC 音节 `(start,dur,reserved)text(start,dur,reserved)text...`。
fn parse_paren_syllables(rest: &str, three_args: bool) -> Vec<LyricWord> {
    let mut spans: Vec<(usize, usize, i64, i64)> = Vec::new();
    let bytes = rest.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'(' {
            if let Some(rel_close) = rest[i + 1..].find(')') {
                let inner = &rest[i + 1..i + 1 + rel_close];
                let parts: Vec<&str> = inner.split(',').collect();
                let valid = if three_args {
                    parts.len() == 3
                } else {
                    parts.len() == 2
                };
                if valid {
                    if let (Ok(s), Ok(d)) = (parts[0].parse::<i64>(), parts[1].parse::<i64>()) {
                        if d >= 0 {
                            let end_idx = i + 1 + rel_close + 1;
                            spans.push((i, end_idx, s, d));
                            i = end_idx;
                            continue;
                        }
                    }
                }
            }
        }
        i += rest[i..].chars().next().map_or(1, char::len_utf8);
    }

    let mut words = Vec::with_capacity(spans.len());
    for idx in 0..spans.len() {
        let (_, tag_end, start_ms, dur_ms) = spans[idx];
        let text_end = if idx + 1 < spans.len() {
            spans[idx + 1].0
        } else {
            rest.len()
        };
        let text = &rest[tag_end..text_end];
        if !text.is_empty() {
            words.push(LyricWord {
                start: start_ms as f64 / 1000.0,
                end: (start_ms + dur_ms) as f64 / 1000.0,
                text: text.to_string(),
            });
        }
    }
    words
}

/// 解析 QRC 音节 `text(start,dur)text(start,dur)...`。
fn parse_qrc_syllables(rest: &str) -> Vec<LyricWord> {
    let mut words = Vec::new();
    let mut prev_end = 0usize;
    let mut i = 0usize;
    let bytes = rest.as_bytes();
    while i < bytes.len() {
        if bytes[i] == b'(' {
            if let Some(rel_close) = rest[i + 1..].find(')') {
                let inner = &rest[i + 1..i + 1 + rel_close];
                if let Some((a, b)) = inner.split_once(',') {
                    if let (Ok(s), Ok(d)) = (a.parse::<i64>(), b.parse::<i64>()) {
                        if d >= 0 {
                            let text = &rest[prev_end..i];
                            if !text.is_empty() {
                                words.push(LyricWord {
                                    start: s as f64 / 1000.0,
                                    end: (s + d) as f64 / 1000.0,
                                    text: text.to_string(),
                                });
                            }
                            prev_end = i + 1 + rel_close + 1;
                            i = prev_end;
                            continue;
                        }
                    }
                }
            }
        }
        i += rest[i..].chars().next().map_or(1, char::len_utf8);
    }
    words
}

/// 解析 KRC 音节 `<offsetMs,durMs,0>text...`。
fn parse_angle_syllables(rest: &str, line_start_ms: i64) -> Vec<LyricWord> {
    let mut spans: Vec<(usize, usize, i64, i64)> = Vec::new();
    let bytes = rest.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'<' {
            if let Some(rel_close) = rest[i + 1..].find('>') {
                let inner = &rest[i + 1..i + 1 + rel_close];
                let parts: Vec<&str> = inner.split(',').collect();
                if parts.len() == 3 {
                    if let (Ok(s), Ok(d)) = (parts[0].parse::<i64>(), parts[1].parse::<i64>()) {
                        if d >= 0 {
                            let end_idx = i + 1 + rel_close + 1;
                            spans.push((i, end_idx, line_start_ms + s, d));
                            i = end_idx;
                            continue;
                        }
                    }
                }
            }
        }
        i += rest[i..].chars().next().map_or(1, char::len_utf8);
    }

    let mut words = Vec::with_capacity(spans.len());
    for idx in 0..spans.len() {
        let (_, tag_end, start_ms, dur_ms) = spans[idx];
        let text_end = if idx + 1 < spans.len() {
            spans[idx + 1].0
        } else {
            rest.len()
        };
        let text = &rest[tag_end..text_end];
        if !text.is_empty() {
            words.push(LyricWord {
                start: start_ms as f64 / 1000.0,
                end: (start_ms + dur_ms) as f64 / 1000.0,
                text: text.to_string(),
            });
        }
    }
    words
}

fn line_has_lrc_timestamp(line: &str) -> bool {
    parse_lrc_tag(line).is_some()
}

fn is_yrc_line(line: &str) -> bool {
    let Some((_, _, rest)) = parse_bracketed_header(line) else {
        return false;
    };
    rest.starts_with('(') && !parse_paren_syllables(rest, true).is_empty()
}

fn is_krc_line(line: &str) -> bool {
    let Some((start, _, rest)) = parse_bracketed_header(line) else {
        return false;
    };
    rest.starts_with('<') && !parse_angle_syllables(rest, start).is_empty()
}

fn is_qrc_line(line: &str) -> bool {
    let Some((_, _, rest)) = parse_bracketed_header(line) else {
        return false;
    };
    !parse_qrc_syllables(rest).is_empty()
}

fn is_lyricify_syllable_line(line: &str) -> bool {
    if !line.starts_with('[') {
        return false;
    }
    let Some(close) = line.find(']') else {
        return false;
    };
    let inner = &line[1..close];
    !inner.is_empty()
        && inner.bytes().all(|b| b.is_ascii_digit())
        && !parse_qrc_syllables(&line[close + 1..]).is_empty()
}

fn contains_syllable_span(line: &str) -> bool {
    !parse_paren_syllables(line, true).is_empty()
        || !parse_qrc_syllables(line).is_empty()
        || !parse_angle_syllables(line, 0).is_empty()
}

fn extract_yrc_full_json(text: &str) -> Option<String> {
    let v: serde_json::Value = serde_json::from_str(text).ok()?;
    let lyric = v.get("yrc")?.get("lyric")?.as_str()?;
    if lyric.trim().is_empty() {
        None
    } else {
        Some(lyric.to_string())
    }
}

fn extract_qrc_full_xml(text: &str) -> Option<String> {
    if !text.trim_start().starts_with('<') {
        return None;
    }
    let marker_idx = text.find("LyricContent=")?;
    let after_eq = &text[marker_idx + "LyricContent=".len()..];
    let quote = after_eq.as_bytes().first().copied()?;
    if quote != b'"' && quote != b'\'' {
        return None;
    }
    let rest = &after_eq[1..];
    let end = rest.find(quote as char)?;
    let raw_attr = &rest[..end];
    let decoded = decode_xml_entities(raw_attr);
    if decoded.trim().is_empty() {
        None
    } else {
        Some(decoded)
    }
}

fn decode_xml_entities(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(amp) = rest.find('&') {
        out.push_str(&rest[..amp]);
        let after = &rest[amp + 1..];
        if let Some(semi) = after.find(';') {
            if semi <= 10 {
                let ent = &after[..semi];
                let ch = match ent {
                    "quot" => Some('"'),
                    "apos" => Some('\''),
                    "amp" => Some('&'),
                    "lt" => Some('<'),
                    "gt" => Some('>'),
                    "nbsp" => Some(' '),
                    _ if ent.starts_with("#x") || ent.starts_with("#X") => {
                        u32::from_str_radix(&ent[2..], 16).ok().and_then(char::from_u32)
                    }
                    _ if ent.starts_with('#') => ent[1..].parse::<u32>().ok().and_then(char::from_u32),
                    _ => None,
                };
                if let Some(c) = ch {
                    out.push(c);
                    rest = &after[semi + 1..];
                    continue;
                }
            }
        }
        out.push('&');
        rest = after;
    }
    out.push_str(rest);
    out
}

fn parse_lyricify_syllable(text: &str) -> Vec<DraftLine> {
    let mut drafts = Vec::new();
    for raw in text.lines() {
        let line = raw.trim_start();
        if !line.starts_with('[') {
            continue;
        }
        let Some(close) = line.find(']') else {
            continue;
        };
        let words = parse_qrc_syllables(&line[close + 1..]);
        if words.is_empty() {
            continue;
        }
        let start = words.first().map(|w| w.start).unwrap_or(0.0);
        let end = words.last().map(|w| w.end).filter(|&e| e > start);
        let full_text: String = words.iter().map(|w| w.text.as_str()).collect();
        drafts.push(DraftLine {
            start,
            end,
            text: full_text,
            words,
            translation: None,
            romanization: None,
            is_background: false,
        });
    }
    drafts
}

fn is_ttml_document(trimmed: &str) -> bool {
    trimmed.starts_with('<')
        && (trimmed.contains("<tt") || trimmed.contains("http://www.w3.org/ns/ttml"))
        && trimmed.contains("<p")
}

fn parse_ttml(text: &str) -> Vec<DraftLine> {
    let mut drafts = Vec::new();
    let mut cursor = text;
    while let Some(p_idx) = cursor.find("<p") {
        let after_p = &cursor[p_idx + 2..];
        let next_byte = after_p.as_bytes().first().copied().unwrap_or(b' ');
        if next_byte != b' ' && next_byte != b'>' && next_byte != b'\t' && next_byte != b'\r' && next_byte != b'\n' {
            cursor = after_p;
            continue;
        }
        let Some(gt) = after_p.find('>') else {
            break;
        };
        let attrs = &after_p[..gt];
        let body_start = &after_p[gt + 1..];
        let Some(close_idx) = body_start.find("</p>") else {
            break;
        };
        let inner = &body_start[..close_idx];
        cursor = &body_start[close_idx + "</p>".len()..];

        let Some(start) = extract_xml_attr(attrs, "begin").and_then(|s| parse_ttml_time(&s)) else {
            continue;
        };
        let end = extract_xml_attr(attrs, "end").and_then(|s| parse_ttml_time(&s));
        let plain = decode_xml_entities(&strip_xml_tags(inner)).trim().to_string();
        if plain.is_empty() {
            continue;
        }
        drafts.push(DraftLine {
            start,
            end,
            text: plain,
            words: Vec::new(),
            translation: None,
            romanization: None,
            is_background: false,
        });
    }
    drafts
}

fn extract_xml_attr(attrs: &str, name: &str) -> Option<String> {
    let pat = format!("{name}=");
    let idx = attrs.find(&pat)?;
    let rest = &attrs[idx + pat.len()..];
    let q = rest.as_bytes().first().copied()?;
    if q != b'"' && q != b'\'' {
        return None;
    }
    let inner = &rest[1..];
    let end = inner.find(q as char)?;
    Some(inner[..end].to_string())
}

fn parse_ttml_time(s: &str) -> Option<f64> {
    let t = s.trim();
    if let Some(ms) = t.strip_suffix("ms") {
        return ms.parse::<f64>().ok().map(|v| v / 1000.0);
    }
    if let Some(secs) = t.strip_suffix('s') {
        return secs.parse::<f64>().ok();
    }
    let parts: Vec<&str> = t.split(':').collect();
    match parts.len() {
        1 => parts[0].parse::<f64>().ok(),
        2 => {
            let m: f64 = parts[0].parse().ok()?;
            let s: f64 = parts[1].parse().ok()?;
            Some(m * 60.0 + s)
        }
        3 => {
            let h: f64 = parts[0].parse().ok()?;
            let m: f64 = parts[1].parse().ok()?;
            let s: f64 = parts[2].parse().ok()?;
            Some(h * 3600.0 + m * 60.0 + s)
        }
        _ => None,
    }
}

fn strip_xml_tags(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut in_tag = false;
    for ch in s.chars() {
        match ch {
            '<' => in_tag = true,
            '>' => in_tag = false,
            _ if !in_tag => out.push(ch),
            _ => {}
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_multi_timestamp_lrc_and_pairs_translation() {
        let lrc = "[00:01.00][00:10.50]第一句歌词\n[00:05.00]第二句歌词\n";
        let trans = "[00:01.20]First line\n[00:05.10]Second line\n[00:10.40]Repeated first\n";
        let doc = parse(lrc, Some(trans), None, None, Some(20.0), true);
        assert_eq!(doc.sync_type, LyricsSyncType::LineSynced);
        assert_eq!(doc.lines.len(), 3);
        assert_eq!(doc.lines[0].text, "第一句歌词");
        assert_eq!(doc.lines[0].translation.as_deref(), Some("First line"));
        assert!((doc.lines[0].end - 5.0).abs() < 1e-6);
        assert_eq!(doc.lines[1].text, "第二句歌词");
        assert!((doc.lines[1].end - 10.5).abs() < 1e-6);
        assert_eq!(doc.lines[2].text, "第一句歌词");
        assert_eq!(doc.lines[2].translation.as_deref(), Some("Repeated first"));
        assert!((doc.lines[2].end - 20.0).abs() < 1e-6);
    }

    #[test]
    fn parses_yrc_mixed_with_credit_json_and_drops_info_lines() {
        let yrc = "{\"t\":0,\"c\":[{\"tx\":\"作词 : 方文山\"}]}\n\
                   [1000,2000](1000,1000,0)作词：方文山\n\
                   [4000,3000](4000,1000,0)天(5000,1000,0)青(6000,1000,0)色\n\
                   [8000,2000](8000,1000,0)等(9000,1000,0)烟雨\n";
        let doc = parse(yrc, None, None, None, Some(15.0), true);
        assert_eq!(doc.sync_type, LyricsSyncType::SyllableSynced);
        assert_eq!(doc.lines.len(), 2);
        assert_eq!(doc.lines[0].text, "天青色");
        assert_eq!(doc.lines[0].words.len(), 3);
    }

    #[test]
    fn filters_placeholder_lines() {
        let lrc = "[00:00.00]暂无歌词\n";
        let doc = parse(lrc, None, None, None, None, true);
        assert!(doc.lines.is_empty());
        assert!(!is_placeholder("纯音乐，请欣赏这一首歌"));
        assert!(is_placeholder("纯音乐，请欣赏"));
    }

    #[test]
    fn unwraps_qrc_full_xml_and_parses_words_and_translation() {
        let xml = "<?xml version=\"1.0\" encoding=\"utf-8\"?><QrcInfos><LyricInfo><Lyric_1 LyricType=\"1\" LyricContent=\"[0,2000]你(0,500)好(500,500)吗(1000,1000)\n[2500,2000]我(2500,1000)很(3500,500)好(4000,500)\"/></LyricInfo></QrcInfos>";
        let trans_xml = "<QrcInfos><Lyric_1 LyricType=\"1\" LyricContent=\"[00:00.00]How are you\n[00:02.50]I am fine\"/></QrcInfos>";
        let doc = parse(xml, Some(trans_xml), None, None, Some(6.0), true);
        assert_eq!(doc.source_format, "QrcFull");
        assert_eq!(doc.sync_type, LyricsSyncType::SyllableSynced);
        assert_eq!(doc.lines.len(), 2);
        assert_eq!(doc.lines[0].text, "你好吗");
        assert_eq!(doc.lines[0].words.len(), 3);
        assert_eq!(doc.lines[0].translation.as_deref(), Some("How are you"));
    }

    #[test]
    fn parses_ttml_lines() {
        let ttml = "<tt xmlns=\"http://www.w3.org/ns/ttml\"><body><div><p begin=\"00:01.000\" end=\"00:04.500\">Hello <span>World</span></p></div></body></tt>";
        let doc = parse(ttml, None, None, None, Some(10.0), false);
        assert_eq!(doc.source_format, "Ttml");
        assert_eq!(doc.lines.len(), 1);
        assert_eq!(doc.lines[0].text, "Hello World");
        assert!((doc.lines[0].start - 1.0).abs() < 1e-6);
        assert!((doc.lines[0].end - 4.5).abs() < 1e-6);
    }
}
