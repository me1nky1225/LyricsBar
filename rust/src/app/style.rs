//! 设置 → 渲染外观：逐条对应 C# 版 `TaskbarLyricsWindow` 的 `BuildStyle` / `WithOpacity` /
//! `ResolveFontFamily` / `CoverFallbackColor`。宿主每帧按当前设置拼一份下发，外观没变时渲染器会直接跳过。

use std::ffi::c_void;

use once_cell::sync::OnceCell;
use windows::Win32::UI::WindowsAndMessaging::{
    SystemParametersInfoW, NONCLIENTMETRICSW, SPI_GETNONCLIENTMETRICS,
    SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS,
};

use crate::config::settings::AppSettings;
use crate::render::LyricsStyle;
use crate::util::wide_to_string;

/// 第二行歌词的不透明度（C# 版写死的 0.68）。
const SECONDARY_OPACITY: f64 = 0.68;
/// 文字阴影：与 C# 版 `DropShadowEffect` 的默认参数同义。
const TEXT_SHADOW: &str = "0 0 3px rgba(0, 0, 0, 0.85)";
/// 读不到系统消息字体时的兜底字体族。
const FALLBACK_FONT_FAMILY: &str = "Segoe UI";

/// 按当前设置拼一份外观。`cover_size_dip` 跟着栏高走，由宿主量出来传进来。
pub fn build(settings: &AppSettings, cover_size_dip: f64) -> LyricsStyle {
    let primary = settings.LyricsTextColor.clone();
    let secondary = with_opacity(&primary, SECONDARY_OPACITY);
    let unsung = with_opacity(&primary, settings.LyricsUnsungOpacityPercent as f64 / 100.0);
    let shadow = if settings.LyricsTextShadowEnabled { TEXT_SHADOW } else { "none" };

    LyricsStyle {
        font_family: font_family(settings),
        font_size: settings.LyricsFontSize,
        // 加粗走字重而不是另加一个字重字段：700 是 OpenType 的 Bold，渲染器按 >=600 当粗体。
        font_weight: if settings.LyricsFontBold { 700 } else { 400 },
        character_spacing_percent: settings.LyricsCharacterSpacingPercent as f64,
        line_gap_percent: settings.LyricsLineGapPercent as f64,
        text_alignment: settings.LyricsTextAlignment.name().to_string(),
        primary_color: primary.clone(),
        secondary_color: secondary.clone(),
        translation_color: secondary,
        word_scan_base_color: unsung,
        word_scan_overlay_color: primary,
        text_shadow: shadow.to_string(),
        show_cover: settings.LyricsCoverArtEnabled,
        cover_size_dip,
        font_italic: settings.LyricsFontItalic,
        // 空串 / 0 表示"跟随歌词"，渲染器据此退回歌词那一套。
        track_info_font_family: settings
            .LyricsTrackInfoFontFamily
            .clone()
            .unwrap_or_default()
            .trim()
            .to_string(),
        track_info_font_weight: if settings.LyricsTrackInfoFontBold { 700 } else { 400 },
        track_info_font_italic: settings.LyricsTrackInfoFontItalic,
        track_info_font_scale_percent: settings.LyricsTrackInfoFontScalePercent,
        track_info_color: settings.LyricsTrackInfoTextColor.trim().to_string(),
        // 曲目信息的阴影与歌词各管各的：一个是压着壁纸走、一个是压在封面旁边，需求经常相反。
        track_info_text_shadow: if settings.LyricsTrackInfoTextShadowEnabled {
            TEXT_SHADOW.to_string()
        } else {
            "none".to_string()
        },
    }
}

/// 歌词字体族：设置里没配就跟随系统消息字体（等价于 WPF 的 `SystemFonts.MessageFontFamily`）。
pub fn font_family(settings: &AppSettings) -> String {
    match &settings.FontFamily {
        Some(family) if !family.trim().is_empty() => family.trim().to_string(),
        _ => message_font_family().to_string(),
    }
}

/// 曲目信息块真正会用的字体族：块自己配了就用它，否则跟随歌词。
pub fn track_info_font_family(settings: &AppSettings) -> String {
    match &settings.LyricsTrackInfoFontFamily {
        Some(family) if !family.trim().is_empty() => family.trim().to_string(),
        _ => font_family(settings),
    }
}

/// 给 `#AARRGGBB` / `#RRGGBB` 颜色叠加不透明度，产出 `rgba(...)`。
/// 解析不了时退回白色，绝不返回空串——空颜色会让整行歌词不可见。
pub fn with_opacity(hex: &str, opacity: f64) -> String {
    let trimmed = hex.trim().trim_start_matches('#');
    let text = if trimmed.len() == 6 {
        format!("FF{trimmed}")
    } else {
        trimmed.to_string()
    };

    let parsed = if text.len() == 8 {
        u32::from_str_radix(&text, 16).ok()
    } else {
        None
    };
    let Some(value) = parsed else {
        return format!("rgba(255, 255, 255, {})", format_alpha(opacity));
    };

    let alpha = ((value >> 24) & 0xFF) as f64 / 255.0 * opacity;
    format!(
        "rgba({}, {}, {}, {})",
        (value >> 16) & 0xFF,
        (value >> 8) & 0xFF,
        value & 0xFF,
        format_alpha(alpha)
    )
}

/// 没有封面时占位色块的底色：按曲名算一个固定的色相，让同一首歌每次回来都是同一个颜色。
pub fn cover_fallback_color(title: &str) -> String {
    let mut hash: u32 = 17;
    for unit in title.encode_utf16() {
        hash = hash.wrapping_mul(31).wrapping_add(unit as u32);
    }

    format!("hsl({}, 42%, 36%)", hash % 360)
}

/// 与 C# 的 `0.###` 一致：最多三位小数，去掉尾随的零。
fn format_alpha(alpha: f64) -> String {
    let text = format!("{:.3}", alpha.clamp(0.0, 1.0));
    text.trim_end_matches('0').trim_end_matches('.').to_string()
}

fn message_font_family() -> &'static str {
    static FAMILY: OnceCell<String> = OnceCell::new();
    FAMILY.get_or_init(|| {
        let mut metrics = NONCLIENTMETRICSW {
            cbSize: std::mem::size_of::<NONCLIENTMETRICSW>() as u32,
            ..Default::default()
        };
        let read = unsafe {
            SystemParametersInfoW(
                SPI_GETNONCLIENTMETRICS,
                metrics.cbSize,
                Some(&mut metrics as *mut NONCLIENTMETRICSW as *mut c_void),
                SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
            )
        };
        if read.is_err() {
            return FALLBACK_FONT_FAMILY.to_string();
        }

        let family = wide_to_string(&metrics.lfMessageFont.lfFaceName);
        if family.trim().is_empty() {
            FALLBACK_FONT_FAMILY.to_string()
        } else {
            family
        }
    })
}
