//! 歌词域模型与模块组织。

pub mod cache;
pub mod convert;
pub mod kugou;
pub mod lrclib;
pub mod netease;
pub mod parse;
pub mod presentation;
pub mod qq;
pub mod score;
pub mod service;
pub mod soda;

/// 单个逐字音节。
#[derive(Clone, Debug, PartialEq)]
pub struct LyricWord {
    pub start: f64,
    pub end: f64,
    pub text: String,
}

/// 一行歌词。
#[derive(Clone, Debug, PartialEq)]
pub struct LyricLine {
    pub start: f64,
    pub end: f64,
    pub text: String,
    pub words: Vec<LyricWord>,
    pub translation: Option<String>,
    pub romanization: Option<String>,
    pub is_background: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LyricsSyncType {
    Unknown,
    SyllableSynced,
    LineSynced,
    MixedSynced,
    Unsynced,
}

impl LyricsSyncType {
    pub fn name(self) -> &'static str {
        match self {
            LyricsSyncType::Unknown => "Unknown",
            LyricsSyncType::SyllableSynced => "SyllableSynced",
            LyricsSyncType::LineSynced => "LineSynced",
            LyricsSyncType::MixedSynced => "MixedSynced",
            LyricsSyncType::Unsynced => "Unsynced",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct LyricDocument {
    pub lines: Vec<LyricLine>,
    pub sync_type: LyricsSyncType,
    pub source_format: String,
}

impl LyricDocument {
    pub fn empty() -> Self {
        Self {
            lines: Vec::new(),
            sync_type: LyricsSyncType::Unknown,
            source_format: "Unknown".to_string(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LyricsStatus {
    Found,
    NoLyrics,
}

impl LyricsStatus {
    pub fn name(self) -> &'static str {
        match self {
            LyricsStatus::Found => "Found",
            LyricsStatus::NoLyrics => "NoLyrics",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct LyricsResult {
    pub source: String,
    pub document: LyricDocument,
    pub match_score: i32,
    pub status: LyricsStatus,
}

impl LyricsResult {
    pub fn found(source: impl Into<String>, document: LyricDocument, match_score: i32) -> Self {
        Self {
            source: source.into(),
            document,
            match_score,
            status: LyricsStatus::Found,
        }
    }

    pub fn no_lyrics(source: impl Into<String>, match_score: i32) -> Self {
        Self {
            source: source.into(),
            document: LyricDocument::empty(),
            match_score,
            status: LyricsStatus::NoLyrics,
        }
    }
}

#[derive(Clone, Debug)]
pub struct LyricsRequest {
    pub title: String,
    pub artist: String,
    pub album: String,
    pub duration_seconds: Option<f64>,
    pub netease_song_id: Option<String>,
    pub playback_source_id: String,
    pub filter_info_lines: bool,
    pub artist_separators: String,
}
