//! 匹配打分与搜索查询构建，对应 C# `LyricsMetadataScore` / `LyricsSearchQueryPolicy` / `LyricsArtistPolicy`。

use super::LyricsRequest;

pub const MINIMUM_SCORE_BALANCED: i32 = 60;
const TITLE_WEIGHT: f64 = 0.40;
const ARTIST_WEIGHT: f64 = 0.40;
const ALBUM_WEIGHT: f64 = 0.10;
const DURATION_WEIGHT: f64 = 0.10;

const VERSION_KEYWORDS: &[&str] = &[
    "现场",
    "現場",
    "伴奏",
    "翻唱",
    "混音",
    "重制",
    "重製",
    "倍速",
    "live",
    "remix",
    "cover",
    "acoustic",
    "instrumental",
];

/// 按统一分隔符拆分歌手列表（从左到右消费最长字面量）。
pub fn split_artists(artist: &str, custom_separators: &str) -> Vec<String> {
    let mut separators: Vec<String> = custom_separators
        .split(['\r', '\n'])
        .filter(|s| !s.trim().is_empty())
        .map(|s| s.to_string())
        .collect();
    // 去重（忽略大小写）并按长度降序。
    let mut ordered: Vec<String> = Vec::new();
    for sep in separators.drain(..) {
        if !ordered.iter().any(|e| e.eq_ignore_ascii_case(&sep)) {
            ordered.push(sep);
        }
    }
    ordered.sort_by(|a, b| b.len().cmp(&a.len()));

    if ordered.is_empty() {
        return vec![artist.to_string()];
    }

    let mut artists: Vec<String> = Vec::new();
    let mut start = 0usize;
    let mut index = 0usize;
    let artist_lower = artist.to_lowercase();
    let ordered_lower: Vec<String> = ordered.iter().map(|s| s.to_lowercase()).collect();

    while index < artist.len() {
        let rest = &artist[index..];
        let rest_lower = &artist_lower[index..];
        let matched = ordered
            .iter()
            .zip(ordered_lower.iter())
            .find(|(orig, low)| {
                if orig.is_ascii() {
                    rest.len() >= orig.len()
                        && rest.is_char_boundary(orig.len())
                        && rest[..orig.len()].eq_ignore_ascii_case(orig)
                } else {
                    rest_lower.starts_with(low.as_str())
                }
            });

        if let Some((sep, _)) = matched {
            push_artist(&mut artists, &artist[start..index]);
            index += sep.len();
            start = index;
        } else {
            let ch_len = rest.chars().next().map_or(1, char::len_utf8);
            index += ch_len;
        }
    }
    push_artist(&mut artists, &artist[start..]);

    if artists.is_empty() {
        vec![String::new()]
    } else {
        artists
    }
}

fn push_artist(list: &mut Vec<String>, raw: &str) {
    let trimmed = raw.trim();
    if !trimmed.is_empty() && !list.iter().any(|e| e.eq_ignore_ascii_case(trimmed)) {
        list.push(trimmed.to_string());
    }
}

/// 剥离结尾的括号译名（仅当括号内含汉字且不含版本词时）。
pub fn without_translation(value: &str) -> String {
    let trimmed = value.trim_end();
    let close_len = if trimmed.ends_with(')') {
        1
    } else if trimmed.ends_with('）') {
        '）'.len_utf8()
    } else {
        return value.trim().to_string();
    };

    let without_close = &trimmed[..trimmed.len() - close_len];
    let Some((open_idx, open_ch)) = without_close
        .char_indices()
        .rfind(|&(_, ch)| ch == '(' || ch == '（')
    else {
        return value.trim().to_string();
    };

    let inner = &without_close[open_idx + open_ch.len_utf8()..];
    if inner.contains('(') || inner.contains(')') || inner.contains('（') || inner.contains('）') {
        return value.trim().to_string();
    }

    let has_cjk = inner.chars().any(is_cjk_ideograph);
    if !has_cjk {
        return value.trim().to_string();
    }

    let inner_lower = inner.to_lowercase();
    if VERSION_KEYWORDS.iter().any(|kw| inner_lower.contains(kw)) {
        return value.trim().to_string();
    }

    trimmed[..open_idx].trim().to_string()
}

fn is_cjk_ideograph(ch: char) -> bool {
    matches!(ch as u32, 0x4E00..=0x9FFF | 0x3400..=0x4DBF)
}

/// 生成 4 级搜索查询并去重。
pub fn build_search_queries(request: &LyricsRequest) -> Vec<String> {
    let title = without_translation(&request.title);
    let split = split_artists(&request.artist, &request.artist_separators);
    let artist_joined = split
        .iter()
        .map(|a| without_translation(a))
        .collect::<Vec<_>>()
        .join(" ");

    let mut queries = Vec::new();
    let mut push_unique = |q: String| {
        let q = q.trim().to_string();
        if !q.is_empty() && !queries.contains(&q) {
            queries.push(q);
        }
    };

    push_unique(format!("{title} {artist_joined}"));
    push_unique(format!("{} {}", request.title.trim(), request.artist.trim()));
    if !request.artist_separators.trim().is_empty() {
        for a in &split {
            push_unique(format!("{title} {}", without_translation(a)));
        }
    }
    push_unique(title);
    queries
}

/// 计算候选曲目与请求的综合匹配分（0..100）。
pub fn calculate_score(
    request: &LyricsRequest,
    titles: &[String],
    artists: &[String],
    albums: &[String],
    duration_seconds: Option<f64>,
) -> i32 {
    let req_artists = split_artists(&request.artist, &request.artist_separators);
    let cand_artists: Vec<String> = artists
        .iter()
        .flat_map(|a| split_artists(a, &request.artist_separators))
        .collect();

    if request.title.trim().is_empty() || !titles.iter().any(|t| !t.trim().is_empty()) {
        let mut best = 0.0f64;
        for ra in &req_artists {
            let q = fingerprint(&format!("{} {}", request.title, ra));
            if q.is_empty() {
                continue;
            }
            for t in titles {
                for ca in &cand_artists {
                    let c = fingerprint(&format!("{t} {ca}"));
                    if !c.is_empty() {
                        best = best.max(jaro_winkler(&q, &c));
                    }
                }
            }
        }
        return (100.0 * best).round() as i32;
    }

    let title_score = titles
        .iter()
        .map(|t| compare_str(&request.title, t))
        .fold(0.0f64, f64::max);

    let mut artist_score = 0.0f64;
    for ra in &req_artists {
        for ca in &cand_artists {
            artist_score = artist_score.max(compare_str(ra, ca));
        }
    }

    let album_score = albums
        .iter()
        .map(|a| compare_str(&request.album, a))
        .fold(0.0f64, f64::max);

    let dur_score = compare_duration(request.duration_seconds, duration_seconds);
    let total = 100.0
        * (TITLE_WEIGHT * title_score
            + ARTIST_WEIGHT * artist_score
            + ALBUM_WEIGHT * album_score
            + DURATION_WEIGHT * dur_score);
    total.round() as i32
}

fn compare_str(left: &str, right: &str) -> f64 {
    let l = left.trim().to_lowercase();
    let r = right.trim().to_lowercase();
    if l.is_empty() && r.is_empty() {
        return 1.0;
    }
    if l.is_empty() || r.is_empty() {
        return 0.0;
    }
    jaro_winkler(&l, &r)
}

fn compare_duration(local: Option<f64>, remote: Option<f64>) -> f64 {
    let (Some(l), Some(r)) = (local, remote) else {
        return 0.0;
    };
    if !l.is_finite() || !r.is_finite() || l <= 0.0 || r <= 0.0 {
        return 0.0;
    }
    let diff = (l - r).abs();
    if diff <= 1.0 {
        1.0
    } else if diff >= 10.0 {
        0.0
    } else {
        1.0 - (diff - 1.0) / 9.0
    }
}

fn fingerprint(text: &str) -> String {
    let cleaned: String = text
        .to_lowercase()
        .chars()
        .map(|ch| {
            if ch.is_alphanumeric() || is_cjk_ideograph(ch) {
                ch
            } else {
                ' '
            }
        })
        .collect();
    let mut tokens: Vec<&str> = cleaned.split_whitespace().collect();
    tokens.sort_unstable();
    tokens.join(" ")
}

/// Jaro-Winkler 字符串相似度（与 F23.StringSimilarity 对齐，阈值 0.7，prefix weight 0.1）。
pub fn jaro_winkler(s1: &str, s2: &str) -> f64 {
    if s1 == s2 {
        return 1.0;
    }
    let c1: Vec<char> = s1.chars().collect();
    let c2: Vec<char> = s2.chars().collect();
    let len1 = c1.len();
    let len2 = c2.len();
    if len1 == 0 || len2 == 0 {
        return 0.0;
    }

    let match_distance = (len1.max(len2) / 2).saturating_sub(1);
    let mut matched1 = vec![false; len1];
    let mut matched2 = vec![false; len2];
    let mut matches = 0usize;

    for i in 0..len1 {
        let start = i.saturating_sub(match_distance);
        let end = (i + match_distance + 1).min(len2);
        for j in start..end {
            if matched2[j] || c1[i] != c2[j] {
                continue;
            }
            matched1[i] = true;
            matched2[j] = true;
            matches += 1;
            break;
        }
    }

    if matches == 0 {
        return 0.0;
    }

    let mut transpositions = 0usize;
    let mut k = 0usize;
    for i in 0..len1 {
        if !matched1[i] {
            continue;
        }
        while !matched2[k] {
            k += 1;
        }
        if c1[i] != c2[k] {
            transpositions += 1;
        }
        k += 1;
    }

    let m = matches as f64;
    let jaro = (m / len1 as f64 + m / len2 as f64 + (m - (transpositions as f64 / 2.0)) / m) / 3.0;
    if jaro <= 0.7 {
        return jaro;
    }

    let prefix = c1
        .iter()
        .zip(c2.iter())
        .take(4)
        .take_while(|(a, b)| a == b)
        .count();
    (jaro + (prefix as f64 * 0.1 * (1.0 - jaro))).min(1.0)
}
