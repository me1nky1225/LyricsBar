//! 设置模型：字段名、默认值与归一化规则与 C# 版 `AppSettings` 一致。
//! 枚举一律以名字落盘；`null` 必须保留（`LyricsSource` 里 `null` 与 `[]` 语义相反）。

#![allow(non_snake_case)]

use serde::de::{self, Visitor};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::fmt;

/// 定义一个"按名字落盘"的枚举：JSON 里既能读名字也能读数字，
/// 认不出的值落到 `Unknown`，由 `normalize()` 收敛回默认——与 C# 版
/// `JsonStringEnumConverter` + `Enum.IsDefined` 的组合行为一致。
macro_rules! string_enum {
    ($(#[$meta:meta])* $name:ident { $($variant:ident = $num:literal),+ $(,)? }, default = $default:ident) => {
        $(#[$meta])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum $name {
            $($variant,)+
            Unknown,
        }

        impl $name {
            #[allow(dead_code)]
            pub const DEFAULT: $name = $name::$default;

            pub fn name(self) -> &'static str {
                match self {
                    $($name::$variant => stringify!($variant),)+
                    $name::Unknown => stringify!($default),
                }
            }

            fn from_name(value: &str) -> Option<Self> {
                match value {
                    $(stringify!($variant) => Some($name::$variant),)+
                    _ => None,
                }
            }

            fn from_number(value: i64) -> Option<Self> {
                match value {
                    $($num => Some($name::$variant),)+
                    _ => None,
                }
            }

            /// 认不出的值收敛回默认；其余原样返回。
            #[allow(dead_code)]
            pub fn normalized(self) -> Self {
                if matches!(self, $name::Unknown) {
                    $name::$default
                } else {
                    self
                }
            }
        }

        impl Default for $name {
            fn default() -> Self {
                $name::$default
            }
        }

        impl Serialize for $name {
            fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
                serializer.serialize_str(self.name())
            }
        }

        impl<'de> Deserialize<'de> for $name {
            fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
                struct EnumVisitor;

                impl<'de> Visitor<'de> for EnumVisitor {
                    type Value = $name;

                    fn expecting(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
                        formatter.write_str("an enum name or number")
                    }

                    fn visit_str<E: de::Error>(self, value: &str) -> Result<$name, E> {
                        Ok($name::from_name(value).unwrap_or($name::Unknown))
                    }

                    fn visit_i64<E: de::Error>(self, value: i64) -> Result<$name, E> {
                        Ok($name::from_number(value).unwrap_or($name::Unknown))
                    }

                    fn visit_u64<E: de::Error>(self, value: u64) -> Result<$name, E> {
                        Ok($name::from_number(value as i64).unwrap_or($name::Unknown))
                    }

                    fn visit_f64<E: de::Error>(self, value: f64) -> Result<$name, E> {
                        Ok($name::from_number(value as i64).unwrap_or($name::Unknown))
                    }
                }

                deserializer.deserialize_any(EnumVisitor)
            }
        }
    };
}

string_enum!(
    /// 歌词栏在任务栏上的水平停靠位置。
    LyricsBarAlignment { Left = 0, Center = 1, Right = 2 },
    default = Center
);

string_enum!(
    /// 歌词文本的水平对齐方式。
    LyricsTextAlignment { Left = 0, Center = 1, Right = 2, Split = 3 },
    default = Center
);

string_enum!(
    /// 歌词中文转换方向。
    LyricsChineseConversionMode {
        None = 0,
        SimplifiedToTraditional = 1,
        TraditionalToSimplified = 2
    },
    default = None
);

string_enum!(
    /// 歌词匹配严格度。
    LyricsMatchStrictness { Lenient = 0, Balanced = 1, Strict = 2 },
    default = Balanced
);

string_enum!(
    /// 第二行歌词的内容来源。
    LyricsSecondaryLineMode { NextLine = 0, Translation = 1, Romanization = 2 },
    default = NextLine
);

string_enum!(
    /// 帧率档位（1.7.1 起；Rust 版只影响帧定时器间隔）。
    LyricsFrameRate { Eco = 0, Standard = 1, Smooth = 2, HighRefresh = 3, Max = 4 },
    default = Standard
);

/// 未唱部分不透明度。
pub mod unsung_opacity {
    pub const MINIMUM: i32 = 20;
    pub const MAXIMUM: i32 = 80;
    pub const STEP: i32 = 5;
    pub const DEFAULT: i32 = 45;
}

/// 字距（相对字号的百分比）。
pub mod character_spacing {
    pub const MINIMUM: i32 = 0;
    pub const MAXIMUM: i32 = 20;
    pub const STEP: i32 = 1;
    pub const DEFAULT: i32 = 0;
}

/// 行距（相对字号的百分比）。
pub mod line_gap {
    pub const MINIMUM: i32 = 0;
    pub const MAXIMUM: i32 = 24;
    pub const STEP: i32 = 2;
    pub const DEFAULT: i32 = 0;
}

/// 固定栏宽（DIP）。
pub mod fixed_width {
    pub const MINIMUM: i32 = 80;
    pub const MAXIMUM: i32 = 600;
    pub const STEP: i32 = 10;
    pub const DEFAULT: i32 = 240;
}

/// 曲目信息块宽度（DIP）。
pub mod track_info_width {
    pub const MINIMUM: f64 = 40.0;
    pub const MAXIMUM: f64 = 400.0;
}

/// 第二行来源顺序：列表顺序即优先级；`null` = 未配置，走默认顺序。
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LyricsSecondaryLineSettings {
    pub Order: Option<Vec<LyricsSecondaryLineMode>>,
}

impl LyricsSecondaryLineSettings {
    /// 去掉重复与非法项，保留用户给定的顺序，并保持"未配置"与"显式顺序"的区别。
    pub fn normalize(&mut self) {
        if let Some(order) = &mut self.Order {
            let mut seen: Vec<LyricsSecondaryLineMode> = Vec::with_capacity(order.len());
            for mode in order.iter().copied() {
                if matches!(mode, LyricsSecondaryLineMode::Unknown) || seen.contains(&mode) {
                    continue;
                }
                seen.push(mode);
            }
            *order = seen;
        }
    }
}

/// 歌词来源开关：`null` = 全启用；`[]` = 全关（不联网）；非空 = 仅这些 id。
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LyricsSourceSettings {
    pub EnabledSourceIds: Option<Vec<String>>,
}

impl LyricsSourceSettings {
    /// 去掉空白项与重复项，保留顺序；不设白名单（新增来源不会让旧设置文件失效）。
    pub fn normalize(&mut self) {
        if let Some(ids) = &mut self.EnabledSourceIds {
            let mut seen: Vec<String> = Vec::with_capacity(ids.len());
            for id in ids.iter() {
                let trimmed = id.trim();
                if trimmed.is_empty() || seen.iter().any(|existing| existing == trimmed) {
                    continue;
                }
                seen.push(trimmed.to_string());
            }
            *ids = seen;
        }
    }
}

fn null_as_empty<'de, D>(deserializer: D) -> Result<String, D::Error>
where
    D: Deserializer<'de>,
{
    Ok(Option::<String>::deserialize(deserializer)?.unwrap_or_default())
}

/// 全部用户设置。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AppSettings {
    pub LyricsEnabled: bool,
    pub TwoLineLyricsEnabled: bool,
    pub AllowBrowserAndVideoLyrics: bool,
    pub LyricsSecondaryLine: LyricsSecondaryLineSettings,
    pub LyricsSyllableHighlightEnabled: bool,
    pub LyricsCoverArtEnabled: bool,
    pub LyricsBarAlignment: LyricsBarAlignment,
    pub LyricsTextAlignment: LyricsTextAlignment,
    pub LyricsUnsungOpacityPercent: i32,
    pub LyricsCharacterSpacingPercent: i32,
    pub LyricsLineGapPercent: i32,
    pub LyricsFixedWidthEnabled: bool,
    pub LyricsFixedWidthDip: i32,
    pub LyricsInfoLineFilterEnabled: bool,
    pub LyricsSource: LyricsSourceSettings,
    #[serde(deserialize_with = "null_as_empty")]
    pub LyricsArtistSeparators: String,
    pub LyricsChineseConversion: LyricsChineseConversionMode,
    pub LyricsMatchStrictness: LyricsMatchStrictness,
    pub LyricsFontSize: f64,
    /// 死设置：只被序列化，从不参与布局（高度取任务栏高度）。
    pub LyricsBarHeight: f64,
    pub LyricsMaxWidthDip: f64,
    pub FontFamily: Option<String>,
    pub LyricsFontBold: bool,
    pub LyricsFontItalic: bool,
    pub LyricsProgressBarEnabled: bool,
    #[serde(deserialize_with = "null_as_empty")]
    pub LyricsTextColor: String,
    pub LyricsTextShadowEnabled: bool,
    pub LyricsFrameRate: LyricsFrameRate,
    pub TaskbarOffsetDip: f64,
    pub LyricsShowTrackInfoWhenNoLyrics: bool,
    pub LyricsMouseControlEnabled: bool,
    pub LyricsTrackInfoBlockEnabled: bool,
    pub LyricsTrackInfoWidthDip: f64,
    pub LyricsTrackInfoFontFamily: Option<String>,
    pub LyricsTrackInfoFontBold: bool,
    pub LyricsTrackInfoFontItalic: bool,
    pub LyricsTrackInfoFontScalePercent: f64,
    #[serde(deserialize_with = "null_as_empty")]
    pub LyricsTrackInfoTextColor: String,
    pub LyricsTrackInfoTextShadowEnabled: bool,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            LyricsEnabled: true,
            TwoLineLyricsEnabled: true,
            AllowBrowserAndVideoLyrics: true,
            LyricsSecondaryLine: LyricsSecondaryLineSettings::default(),
            LyricsSyllableHighlightEnabled: true,
            LyricsCoverArtEnabled: true,
            LyricsBarAlignment: LyricsBarAlignment::Center,
            LyricsTextAlignment: LyricsTextAlignment::Center,
            LyricsUnsungOpacityPercent: unsung_opacity::DEFAULT,
            LyricsCharacterSpacingPercent: character_spacing::DEFAULT,
            LyricsLineGapPercent: line_gap::DEFAULT,
            LyricsFixedWidthEnabled: false,
            LyricsFixedWidthDip: fixed_width::DEFAULT,
            LyricsInfoLineFilterEnabled: true,
            LyricsSource: LyricsSourceSettings::default(),
            LyricsArtistSeparators: "/".to_string(),
            LyricsChineseConversion: LyricsChineseConversionMode::None,
            LyricsMatchStrictness: LyricsMatchStrictness::Balanced,
            LyricsFontSize: 14.0,
            LyricsBarHeight: 40.0,
            LyricsMaxWidthDip: 640.0,
            FontFamily: None,
            LyricsFontBold: false,
            LyricsFontItalic: false,
            LyricsProgressBarEnabled: true,
            LyricsTextColor: "#FFFFFFFF".to_string(),
            LyricsTextShadowEnabled: true,
            LyricsFrameRate: LyricsFrameRate::Standard,
            TaskbarOffsetDip: 0.0,
            LyricsShowTrackInfoWhenNoLyrics: true,
            LyricsMouseControlEnabled: true,
            LyricsTrackInfoBlockEnabled: true,
            LyricsTrackInfoWidthDip: 0.0,
            LyricsTrackInfoFontFamily: None,
            LyricsTrackInfoFontBold: false,
            LyricsTrackInfoFontItalic: false,
            LyricsTrackInfoFontScalePercent: 100.0,
            LyricsTrackInfoTextColor: String::new(),
            LyricsTrackInfoTextShadowEnabled: false,
        }
    }
}

impl AppSettings {
    /// 归一化：把越界或不合理的取值收敛回合法区间。每次 Load 与每次 Apply 都要跑。
    pub fn normalize(&mut self) -> &mut Self {
        self.LyricsSecondaryLine.normalize();
        self.LyricsSource.normalize();
        self.LyricsUnsungOpacityPercent = snap(
            self.LyricsUnsungOpacityPercent,
            unsung_opacity::STEP,
            unsung_opacity::MINIMUM,
            unsung_opacity::MAXIMUM,
        );
        self.LyricsCharacterSpacingPercent = snap(
            self.LyricsCharacterSpacingPercent,
            character_spacing::STEP,
            character_spacing::MINIMUM,
            character_spacing::MAXIMUM,
        );
        self.LyricsLineGapPercent = snap(
            self.LyricsLineGapPercent,
            line_gap::STEP,
            line_gap::MINIMUM,
            line_gap::MAXIMUM,
        );
        self.LyricsFixedWidthDip = snap(
            self.LyricsFixedWidthDip,
            fixed_width::STEP,
            fixed_width::MINIMUM,
            fixed_width::MAXIMUM,
        );
        self.LyricsTextAlignment = self.LyricsTextAlignment.normalized();
        self.LyricsBarAlignment = self.LyricsBarAlignment.normalized();
        self.LyricsChineseConversion = self.LyricsChineseConversion.normalized();
        self.LyricsMatchStrictness = self.LyricsMatchStrictness.normalized();
        self.LyricsFrameRate = self.LyricsFrameRate.normalized();
        self.LyricsFontSize = clamp_or(self.LyricsFontSize, 8.0, 48.0, 14.0);
        self.LyricsTrackInfoWidthDip = normalize_manual_track_info_width(self.LyricsTrackInfoWidthDip);
        self.LyricsTrackInfoFontFamily = match &self.LyricsTrackInfoFontFamily {
            Some(family) if !family.trim().is_empty() => Some(family.trim().to_string()),
            _ => None,
        };
        self.LyricsTrackInfoFontScalePercent =
            clamp_or(self.LyricsTrackInfoFontScalePercent, 50.0, 200.0, 100.0);
        self.LyricsBarHeight = clamp_or(self.LyricsBarHeight, 24.0, 96.0, 40.0);
        self.LyricsMaxWidthDip = clamp_or(self.LyricsMaxWidthDip, 120.0, 2000.0, 640.0);
        self.TaskbarOffsetDip = clamp_or(self.TaskbarOffsetDip, 0.0, 2000.0, 0.0);
        self
    }
}

/// 吸附到步长网格并夹进区间；与 C# `Math.Round(…, AwayFromZero)` 一致。
fn snap(value: i32, step: i32, minimum: i32, maximum: i32) -> i32 {
    let snapped = ((value as f64) / step as f64).round() as i64 * step as i64;
    snapped.clamp(minimum as i64, maximum as i64) as i32
}

fn clamp_or(value: f64, minimum: f64, maximum: f64, fallback: f64) -> f64 {
    if value.is_finite() {
        value.clamp(minimum, maximum)
    } else {
        fallback
    }
}

/// 非有限值或 ≤0 都当作"自适应"（返回 0），其余夹到合法区间。
fn normalize_manual_track_info_width(value: f64) -> f64 {
    if !value.is_finite() || value <= 0.0 {
        return 0.0;
    }
    value.clamp(track_info_width::MINIMUM, track_info_width::MAXIMUM)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_json_preserves_nulls_uses_enum_names_and_drops_webview2_fields() {
        let old_json = r#"{
            "LyricsEnabled": true,
            "LyricsBarAlignment": 2,
            "LyricsRendererEngine": "WebView2",
            "DisableWebView2Gpu": true,
            "WebView2CompatibilityMode": true,
            "WebView2RendererTier": 3,
            "LyricsTrackInfoWidthDip": 20.0
        }"#;
        let mut parsed: AppSettings = serde_json::from_str(old_json).unwrap();
        parsed.normalize();
        assert_eq!(parsed.LyricsBarAlignment, LyricsBarAlignment::Right);
        assert!((parsed.LyricsTrackInfoWidthDip - track_info_width::MINIMUM).abs() < 1e-6);

        let serialized = serde_json::to_string_pretty(&parsed).unwrap();
        assert!(serialized.contains("\"LyricsBarAlignment\": \"Right\""));
        assert!(serialized.contains("\"FontFamily\": null"));
        assert!(!serialized.contains("DisableWebView2Gpu"));
        assert!(!serialized.contains("WebView2CompatibilityMode"));
    }
}
