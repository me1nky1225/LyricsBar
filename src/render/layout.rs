//! 排版常量与行模型度量，逐条对应 C# 版 `LyricsNativeRenderer` 的常量区与 `ComputeRowMetrics` / `RecomputeLayout`。
//! 这里全是纯算术，不碰 Direct2D，方便单测与对拍。

/// `--layout-padding-inline`：整条栏左右各留的内边距（DIP）。
pub const LAYOUT_PADDING_INLINE_DIP: f64 = 4.0;
/// `--lyrics-pane-padding-*`：歌词框自己的内边距（DIP）。
pub const PANE_PADDING_TOP_DIP: f64 = 3.0;
pub const PANE_PADDING_RIGHT_DIP: f64 = 4.0;
pub const PANE_PADDING_LEFT_DIP: f64 = 2.0;
/// `--cover-gap`：封面与右边内容之间的固定间距（DIP）。
pub const COVER_GAP_DIP: f64 = 8.0;
/// 曲目信息块与歌词框之间的间距（DIP）。
pub const TRACK_INFO_GAP_DIP: f64 = 8.0;
/// `--primary-offset-y` / `--secondary-offset-y`：两行各自向下微移（DIP）。
pub const PRIMARY_OFFSET_Y_DIP: f64 = 1.0;
pub const SECONDARY_OFFSET_Y_DIP: f64 = 2.0;
/// `viewportDescenderBufferPx`：给下行字母留的余量（DIP）。
pub const DESCENDER_BUFFER_DIP: f64 = 2.0;
/// `--line-text-padding-bottom`：行文本自身底部留白（DIP）。
pub const LINE_TEXT_PADDING_BOTTOM_DIP: f64 = 2.0;

/// `currentLineRestOpacity` / `leavingLineOpacity`。
pub const CURRENT_LINE_REST_OPACITY: f64 = 0.98;
pub const LEAVING_LINE_OPACITY: f64 = 0.16;

/// `secondaryOpacity` 的静止基准与随行内进度的微调区间。
pub const SECONDARY_BASE_OPACITY: f64 = 0.72;
pub const SECONDARY_OPACITY_FLOOR: f64 = 0.58;
pub const SECONDARY_OPACITY_SWING: f64 = 0.16;
pub const SECONDARY_OPACITY_SMOOTHING: f64 = 0.28;

/// 离开行收尾时的缩放。
pub const LEAVING_LINE_SCALE: f64 = 0.972;

/// `--cover-radius` / `--cover-fallback-font-size`。
pub const COVER_CORNER_RADIUS_DIP: f64 = 6.0;
pub const COVER_FALLBACK_FONT_SIZE_DIP: f64 = 13.0;

/// `--word-scan-feather-width`：擦亮头部的软边宽度（em）。
pub const WORD_SCAN_FEATHER_EM: f64 = 0.12;
/// 水平滚动时扫描头停在可视宽度的 65% 处。
pub const HORIZONTAL_SCROLL_ANCHOR_RATIO: f64 = 0.65;

/// 字号夹取的下限与第二行字号比例。
pub const MINIMUM_FONT_SIZE_DIP: f64 = 11.2;
pub const NEXT_FONT_SIZE_RATIO: f64 = 0.92;
pub const MINIMUM_NEXT_FONT_SIZE_DIP: f64 = 9.0;

/// 封面色块的底色（`.cover { background: #1f2937 }`）。
pub const COVER_BASE_COLOR: (u8, u8, u8) = (0x1F, 0x29, 0x37);
/// 占位字母的颜色（`#F5FFFFFF`）。
pub const COVER_FALLBACK_TEXT_COLOR: (u8, u8, u8, u8) = (0xF5, 0xFF, 0xFF, 0xFF);
/// 悬停白膜的底色（`rgba(255,255,255,0.12)`）。
pub const OVERLAY_FILM_COLOR: (u8, u8, u8, u8) = (0x1F, 0xFF, 0xFF, 0xFF);
/// 悬停时歌词内容的模糊半径（`filter: blur(7px)`）。
pub const OVERLAY_BLUR_RADIUS: f64 = 7.0;
/// 译文行的默认不透明度。
pub const TRANSLATION_LINE_OPACITY: f64 = 1.0;

/// 自动栏宽里留给歌词框左右内边距的横向余量（DIP）。
pub const WEB_LYRICS_HORIZONTAL_INSET_DIP: f64 = 16.0;
/// 曲目信息块自动宽度的上限（DIP）。
pub const TRACK_INFO_AUTO_MAXIMUM_DIP: f64 = 160.0;

/// 换行上滚与各类淡入淡出的时长（毫秒）。
pub const ROLL_DURATION_MS: f64 = 560.0;
pub const PAIR_ROLL_DURATION_MS: f64 = 760.0;
pub const WORD_SCAN_SMOOTHING_MS: f64 = 90.0;
pub const COVER_FADE_MS: f64 = 440.0;
pub const OVERLAY_FADE_MS: f64 = 140.0;

/// 逐字擦亮的平滑只在"向前小步推进"时生效；倒退或大跳直接落位。
pub const SCAN_SMOOTHING_MAX_JUMP: f64 = 0.35;
pub const SCAN_SMOOTHING_BACKWARD_TOLERANCE: f64 = 0.02;
pub const SCAN_CONVERGE_EPSILON: f64 = 0.0015;

/// 行高、行距与两档字号。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RowMetrics {
    pub row_height: f64,
    pub row_gap: f64,
    pub line_pitch: f64,
    pub current_font_size: f64,
    pub next_font_size: f64,
}

/// 行高 / 行距 / 字号，与 `spacing.js:resolveRowMetrics` 及 `app.js:updateMetrics` 同源。
pub fn compute_row_metrics(text_area_height: f64, font_size: f64, line_gap_percent: f64) -> RowMetrics {
    let host = (text_area_height - DESCENDER_BUFFER_DIP).max(2.0);

    let base_row_height = (host / 2.0).floor().max(1.0);
    let base_size_max = MINIMUM_FONT_SIZE_DIP.max(base_row_height * NEXT_FONT_SIZE_RATIO);
    let base_size = font_size.min(base_size_max);
    let minimum_row_height = base_size / NEXT_FONT_SIZE_RATIO;

    let requested_gap = if line_gap_percent > 0.0 {
        (line_gap_percent / 100.0) * base_size
    } else {
        0.0
    };

    let base_extra = (host - 2.0 * (host / 2.0).floor()).max(0.0);
    let max_extra = base_extra.max(host - 2.0 * minimum_row_height);
    let extra = if requested_gap <= 0.0 {
        base_extra
    } else {
        (base_extra + 2.0 * requested_gap).min(max_extra)
    };

    let row_height = ((host - extra) / 2.0).max(1.0);
    let row_gap = extra;
    let line_pitch = row_height + row_gap;

    let current_size_max = MINIMUM_FONT_SIZE_DIP.max(row_height * NEXT_FONT_SIZE_RATIO);
    let current_font_size = font_size.min(current_size_max);
    let next_font_size = MINIMUM_NEXT_FONT_SIZE_DIP.max(current_font_size * NEXT_FONT_SIZE_RATIO);

    RowMetrics {
        row_height,
        row_gap,
        line_pitch,
        current_font_size,
        next_font_size,
    }
}

/// 封面块的位置与边长（DIP，相对栏左上角）。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CoverBlock {
    pub left: f64,
    pub top: f64,
    pub size: f64,
}

/// 曲目信息块的位置与尺寸（DIP，相对栏左上角）。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TrackInfoBlock {
    pub left: f64,
    pub width: f64,
    pub height: f64,
}

/// 栏内各块的落点。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Blocks {
    pub pane_left: f64,
    pub pane_width: f64,
    pub pane_height: f64,
    pub text_area_left: f64,
    pub text_area_top: f64,
    pub text_area_width: f64,
    pub text_area_height: f64,
    pub cover: Option<CoverBlock>,
    pub track_info: Option<TrackInfoBlock>,
}

/// 悬停分区宽度（封面 + 曲目信息），对应 C# `LyricsHoverRegionPolicy.ResolveInfoPartWidthDip`。
pub fn resolve_info_part_width_dip(
    cover_enabled: bool,
    cover_size_dip: f64,
    cover_gap_dip: f64,
    track_info_width_dip: f64,
    track_info_gap_dip: f64,
) -> f64 {
    let cover = if cover_enabled && cover_size_dip.is_finite() && cover_size_dip > 0.0 {
        cover_size_dip + cover_gap_dip.max(0.0)
    } else {
        0.0
    };
    let track_info = if track_info_width_dip.is_finite() && track_info_width_dip > 0.0 {
        track_info_width_dip + track_info_gap_dip.max(0.0)
    } else {
        0.0
    };
    cover + track_info
}

pub const TRANSPORT_BUTTON_SIZE_DIP: f64 = 34.0;
pub const TRANSPORT_CLUSTER_WIDTH_DIP: f64 = TRANSPORT_BUTTON_SIZE_DIP * 3.0;

/// 三按钮簇在歌词框内的横向范围 `[left, right]`（DIP）。
pub fn transport_cluster_x_range(pane_left: f64, pane_width: f64) -> (f64, f64) {
    let left = pane_left + (pane_width - TRANSPORT_CLUSTER_WIDTH_DIP) / 2.0;
    (left, left + TRANSPORT_CLUSTER_WIDTH_DIP)
}

/// 计算栏内各块的落点。封面与曲目信息块的宽度都是宿主量好下发的，这里只负责摆放。
pub fn compute_blocks(
    width: f64,
    height: f64,
    show_cover: bool,
    cover_size: f64,
    track_info_width: f64,
) -> Blocks {
    let cover_footprint = if show_cover { cover_size + COVER_GAP_DIP } else { 0.0 };
    let info_footprint = if track_info_width > 0.0 {
        track_info_width + TRACK_INFO_GAP_DIP
    } else {
        0.0
    };

    let pane_left = LAYOUT_PADDING_INLINE_DIP + cover_footprint + info_footprint;
    let pane_width = (width - pane_left - LAYOUT_PADDING_INLINE_DIP).max(0.0);
    let pane_height = height.max(0.0);

    let text_area_width = (pane_width - PANE_PADDING_LEFT_DIP - PANE_PADDING_RIGHT_DIP).max(0.0);
    let text_area_height = (pane_height - PANE_PADDING_TOP_DIP).max(0.0);

    let cover = show_cover.then(|| CoverBlock {
        left: LAYOUT_PADDING_INLINE_DIP,
        top: ((height - cover_size) / 2.0).max(0.0),
        size: cover_size,
    });

    let track_info = (track_info_width > 0.0).then(|| TrackInfoBlock {
        left: LAYOUT_PADDING_INLINE_DIP + cover_footprint,
        width: track_info_width,
        height,
    });

    Blocks {
        pane_left,
        pane_width,
        pane_height,
        text_area_left: pane_left + PANE_PADDING_LEFT_DIP,
        text_area_top: PANE_PADDING_TOP_DIP,
        text_area_width,
        text_area_height,
        cover,
        track_info,
    }
}
