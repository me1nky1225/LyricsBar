//! 停靠几何：高度、宽度、左边界的换算规则（交接文档 §6.3）。
//! 物理像素与 DIP 的换算只在这里做一次，调用方不要自己混用。

use crate::config::settings::{AppSettings, LyricsBarAlignment};

/// 栏高（DIP）：跟随任务栏高度，不看死设置 `LyricsBarHeight`。
pub fn height_dip(taskbar_height_px: i32, dpi_scale: f64) -> f64 {
    (taskbar_height_px as f64 / dpi_scale).max(16.0)
}

/// 封面边长（DIP）。
pub fn cover_size(height_dip: f64) -> f64 {
    (height_dip - 12.0).clamp(16.0, 48.0)
}

/// 自动栏宽（DIP）：内容宽夹到 `[120, LyricsMaxWidthDip]`；固定栏宽时直接取设置值。
pub fn bar_width_dip(settings: &AppSettings, content_width_dip: f64) -> f64 {
    if settings.LyricsFixedWidthEnabled {
        return settings.LyricsFixedWidthDip as f64;
    }
    content_width_dip.clamp(120.0, settings.LyricsMaxWidthDip)
}

/// 左边界（物理像素，相对任务栏客户区）。
pub fn dock_left(
    alignment: LyricsBarAlignment,
    offset_dip: f64,
    dpi_scale: f64,
    taskbar_width_px: i32,
    bar_width_px: i32,
) -> i32 {
    let offset_px = (offset_dip * dpi_scale).round() as i32;
    let available = (taskbar_width_px - bar_width_px).max(0);
    let left = match alignment {
        LyricsBarAlignment::Left => offset_px,
        LyricsBarAlignment::Right => available - offset_px,
        _ => available / 2 + offset_px,
    };
    left.clamp(0, available)
}
