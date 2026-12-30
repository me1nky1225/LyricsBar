//! 歌词渲染器：封面块、曲目信息块、两行歌词与逐字擦亮，全部画在一块预乘 DIB 上再由宿主提交。
//!
//! 结构照着 C# 版 `LyricsNativeRenderer` 复刻：四个「行槽」、换行上滚的补间、逐字擦亮的渐变遮罩、
//! 超长行的水平滚动、手工截断的省略号。区别只有两处：
//! * 阴影与磨砂在 CPU 上对「自己画的那层」做（`effects`），因为 `ID2D1DCRenderTarget` 没有 `CreateEffect`；
//! * 动画由调用方按帧推进（`step`），渲染器自己不挂定时器，于是 `--render-preview` 能用固定步长复现上滚的中间帧。

pub mod color;
pub mod d2d;
pub mod effects;
pub mod geometry;
pub mod karaoke;
pub mod layout;
pub mod png;

use std::sync::Arc;

use windows::Win32::Graphics::Direct2D::{ID2D1Bitmap, ID2D1Brush, ID2D1RenderTarget};

use crate::media::CoverImage;

use color::{parse_css_color, parse_shadow, try_parse_css_color, Color, Shadow};
use d2d::{Devices, FontKey, PlainDib, RunSet, Surface, TextEngine};
use karaoke::{ease_out_cubic, resolve_scroll_offset, secondary_opacity, Anim, Ease, Scan};
use layout::{
    compute_blocks, compute_row_metrics, Blocks, RowMetrics, COVER_BASE_COLOR,
    COVER_CORNER_RADIUS_DIP, COVER_FALLBACK_FONT_SIZE_DIP, COVER_FALLBACK_TEXT_COLOR,
    CURRENT_LINE_REST_OPACITY, LEAVING_LINE_OPACITY, LEAVING_LINE_SCALE, LINE_TEXT_PADDING_BOTTOM_DIP,
    OVERLAY_BLUR_RADIUS, OVERLAY_FADE_MS, OVERLAY_FILM_COLOR, PAIR_ROLL_DURATION_MS,
    PRIMARY_OFFSET_Y_DIP, ROLL_DURATION_MS, SECONDARY_BASE_OPACITY, SECONDARY_OFFSET_Y_DIP,
    TRANSLATION_LINE_OPACITY, WORD_SCAN_FEATHER_EM,
};

/// 外观输入，与 C# 版 `LyricsWebStyle` 一一对应（宿主按设置拼出来下发）。
#[derive(Clone, Debug, PartialEq)]
pub struct LyricsStyle {
    pub font_family: String,
    pub font_size: f64,
    pub font_weight: i32,
    pub character_spacing_percent: f64,
    pub line_gap_percent: f64,
    /// `Left` / `Center` / `Right` / `Split`；空串按 `Center`。
    pub text_alignment: String,
    pub primary_color: String,
    pub secondary_color: String,
    pub translation_color: String,
    pub word_scan_base_color: String,
    pub word_scan_overlay_color: String,
    pub text_shadow: String,
    pub show_cover: bool,
    pub cover_size_dip: f64,
    pub font_italic: bool,
    pub track_info_font_family: String,
    pub track_info_font_weight: i32,
    pub track_info_font_italic: bool,
    pub track_info_font_scale_percent: f64,
    pub track_info_color: String,
    pub track_info_text_shadow: String,
}

/// 一帧目标画面，与 C# 版 `LyricsPresentationFrame` 一一对应。
#[derive(Clone, Debug, PartialEq)]
pub struct Frame {
    pub is_visible: bool,
    pub track_id: String,
    pub current_line_index: i32,
    pub current: String,
    pub next: String,
    pub current_translation: String,
    pub next_translation: String,
    pub translation_mode: bool,
    pub line_progress: f64,
    pub word_scan_progress: Option<f64>,
    pub is_playing: bool,
}

impl Frame {
    pub fn hidden() -> Self {
        Self {
            is_visible: false,
            track_id: String::new(),
            current_line_index: -1,
            current: String::new(),
            next: String::new(),
            current_translation: String::new(),
            next_translation: String::new(),
            translation_mode: false,
            line_progress: 0.0,
            word_scan_progress: None,
            is_playing: false,
        }
    }
}

/// 鼠标悬停时被磨砂的那一部分。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OverlayRegion {
    None,
    Info,
    Lyrics,
}

/// 悬停在歌词框上时出现的三枚控制按钮。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TransportButton {
    Previous,
    PlayPause,
    Next,
}

/// 悬停交互层绘制输入（由宿主提供；离屏预览传 `None` 保持与 C# 原生渲染对拍）。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OverlayUi {
    pub show_transport: bool,
    pub show_info_hint: bool,
    pub is_playing: bool,
    pub can_previous: bool,
    pub can_play_pause: bool,
    pub can_next: bool,
    pub hovered: Option<TransportButton>,
    pub pressed: Option<TransportButton>,
    pub bar_height_dip: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Align {
    Left,
    Center,
    Right,
}

/// 字体族 + 字重 + 斜体；字号单独放在 `FontKey` 里。
#[derive(Clone, Debug, PartialEq)]
struct FontSpec {
    family: String,
    bold: bool,
    italic: bool,
}

impl FontSpec {
    fn key(&self, size: f64) -> FontKey {
        FontKey {
            family: self.family.clone(),
            bold: self.bold,
            italic: self.italic,
            size,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
struct RunKey {
    text: String,
    font: FontSpec,
    font_size: f64,
    spacing: f64,
    available: f64,
}

struct Row {
    text: String,
    font_size: f64,
    brush: Color,
    opacity: f64,
    scale: f64,
    align: Align,
    offset_y: f64,
    scan: Scan,
    natural_width: f64,
    scrolling: bool,
    runs: Option<RunSet>,
    runs_key: Option<RunKey>,
}

impl Row {
    fn new() -> Self {
        Self {
            text: String::new(),
            font_size: 0.0,
            brush: Color::WHITE,
            opacity: 0.0,
            scale: 1.0,
            align: Align::Center,
            offset_y: 0.0,
            scan: Scan::default(),
            natural_width: 0.0,
            scrolling: false,
            runs: None,
            runs_key: None,
        }
    }

    fn configure(&mut self, text: &str, font_size: f64, brush: Color, opacity: f64, align: Align, offset_y: f64) {
        if self.text != text || (self.font_size - font_size).abs() > 0.001 {
            self.invalidate_runs();
        }

        self.text = text.to_string();
        self.font_size = font_size;
        self.brush = brush;
        self.opacity = opacity;
        self.align = align;
        self.offset_y = offset_y;
        self.scale = 1.0;
    }

    fn reset(&mut self) {
        self.text.clear();
        self.opacity = 0.0;
        self.scale = 1.0;
        self.scan.clear();
        self.natural_width = 0.0;
        self.scrolling = false;
        self.invalidate_runs();
    }

    fn invalidate_runs(&mut self) {
        self.runs = None;
        self.runs_key = None;
    }
}

/// 一次正在进行的换行上滚。
struct Roll {
    promoted_line_index: i32,
    promoted_row: usize,
    pair: bool,
    elapsed: f64,
    duration: f64,
    from_offset: f64,
    to_offset: f64,
    leaving_opacity: (f64, f64),
    leaving_scale: (f64, f64),
    promoted_opacity: (f64, f64),
    promoted_scale: (f64, f64),
}

/// 渲染一帧的输出：主 DIB（预乘 BGRA）与它对应的尺寸。
pub struct RenderOutput {
    pub width_px: u32,
    pub height_px: u32,
}

pub struct Renderer {
    devices: Devices,
    text: TextEngine,

    style: Option<LyricsStyle>,
    font: FontSpec,
    font_size: f64,
    character_spacing_percent: f64,
    line_gap_percent: f64,
    text_alignment: String,
    primary: Color,
    secondary: Color,
    translation: Color,
    scan_base: Color,
    scan_overlay: Color,
    text_shadow: Option<Shadow>,
    show_cover: bool,
    cover_size_dip: f64,
    track_info_font: Option<FontSpec>,
    track_info_scale: f64,
    track_info_brush: Option<Color>,
    track_info_shadow: Option<Shadow>,

    track_info_title: String,
    track_info_artist: String,
    track_info_width_dip: f64,

    cover_data_uri: String,
    cover_image_on_a: bool,
    cover_image_a: Option<Arc<CoverImage>>,
    cover_image_b: Option<Arc<CoverImage>>,
    cover_bitmap_a: Option<ID2D1Bitmap>,
    cover_bitmap_b: Option<ID2D1Bitmap>,
    cover_opacity_a: Anim,
    cover_opacity_b: Anim,
    cover_fallback_text: String,
    cover_fallback_color: Color,
    cover_fallback_opacity: Anim,

    overlay: OverlayRegion,
    overlay_film: Anim,
    blur_lyrics: Anim,
    blur_cover: Anim,
    blur_info: Anim,

    blocks: Blocks,
    metrics: RowMetrics,
    layout_valid: bool,
    width_dip: f64,
    content_height_dip: f64,

    rows: [Row; 4],
    track_offset: f64,
    secondary_opacity: f64,
    roll: Option<Roll>,
    pending_frame: Option<Frame>,
    last_frame: Frame,
    has_content: bool,
    delivery_paused: bool,

    pixels_per_dip: f64,
    main: Option<PlainDib>,
    cover_surface: Option<Surface>,
    info_surface: Option<Surface>,
    lyrics_surface: Option<Surface>,
    overlay_surface: Option<Surface>,
}

impl Renderer {
    pub fn new() -> windows::core::Result<Self> {
        let devices = Devices::new()?;
        let text = TextEngine::new(devices.dwrite.clone());

        Ok(Self {
            devices,
            text,
            style: None,
            font: FontSpec {
                family: "Segoe UI".to_string(),
                bold: false,
                italic: false,
            },
            font_size: 14.0,
            character_spacing_percent: 0.0,
            line_gap_percent: 0.0,
            text_alignment: "Center".to_string(),
            primary: Color::WHITE,
            secondary: Color::WHITE,
            translation: Color::WHITE,
            scan_base: Color::WHITE,
            scan_overlay: Color::WHITE,
            text_shadow: None,
            show_cover: false,
            cover_size_dip: 34.0,
            track_info_font: None,
            track_info_scale: 1.0,
            track_info_brush: None,
            track_info_shadow: None,
            track_info_title: String::new(),
            track_info_artist: String::new(),
            track_info_width_dip: 0.0,
            cover_data_uri: String::new(),
            cover_image_on_a: true,
            cover_image_a: None,
            cover_image_b: None,
            cover_bitmap_a: None,
            cover_bitmap_b: None,
            cover_opacity_a: Anim::settled(0.0),
            cover_opacity_b: Anim::settled(0.0),
            cover_fallback_text: String::new(),
            cover_fallback_color: Color::TRANSPARENT,
            cover_fallback_opacity: Anim::settled(1.0),
            overlay: OverlayRegion::None,
            overlay_film: Anim::settled(0.0),
            blur_lyrics: Anim::settled(0.0),
            blur_cover: Anim::settled(0.0),
            blur_info: Anim::settled(0.0),
            blocks: compute_blocks(0.0, 0.0, false, 34.0, 0.0),
            metrics: compute_row_metrics(0.0, 14.0, 0.0),
            layout_valid: false,
            width_dip: 0.0,
            content_height_dip: 0.0,
            rows: [Row::new(), Row::new(), Row::new(), Row::new()],
            track_offset: 0.0,
            secondary_opacity: SECONDARY_BASE_OPACITY,
            roll: None,
            pending_frame: None,
            last_frame: Frame::hidden(),
            has_content: false,
            delivery_paused: false,
            pixels_per_dip: 1.0,
            main: None,
            cover_surface: None,
            info_surface: None,
            lyrics_surface: None,
            overlay_surface: None,
        })
    }

    // ---------------------------------------------------------------- 外观与内容下发

    /// 下发外观；与当前外观完全相同时短路。
    pub fn apply_style(&mut self, style: &LyricsStyle) {
        if self.style.as_ref() == Some(style) {
            return;
        }

        self.style = Some(style.clone());
        self.font_size = style.font_size;
        self.character_spacing_percent = style.character_spacing_percent;
        self.line_gap_percent = style.line_gap_percent;
        self.text_alignment = if style.text_alignment.trim().is_empty() {
            "Center".to_string()
        } else {
            style.text_alignment.clone()
        };
        self.cover_size_dip = if style.cover_size_dip > 0.0 { style.cover_size_dip } else { 34.0 };
        // 字体族为空时退回系统消息字体（与 C# 的 SystemFonts.MessageFontFamily 同义）。
        let family = if style.font_family.trim().is_empty() {
            "Segoe UI".to_string()
        } else {
            style.font_family.trim().to_string()
        };
        self.font = FontSpec {
            family,
            bold: style.font_weight >= 600,
            italic: style.font_italic,
        };

        self.primary = parse_css_color(Some(&style.primary_color), Color::WHITE);
        self.secondary = parse_css_color(Some(&style.secondary_color), Color::WHITE);
        self.translation = parse_css_color(Some(&style.translation_color), Color::WHITE);
        self.scan_base = parse_css_color(Some(&style.word_scan_base_color), Color::WHITE);
        self.scan_overlay = parse_css_color(Some(&style.word_scan_overlay_color), Color::WHITE);

        // 曲目信息块自己的字体与颜色：空串 / 0 表示"跟随歌词"，于是没配过这项时画面与从前完全一致。
        self.track_info_font = if style.track_info_font_family.trim().is_empty() {
            None
        } else {
            Some(FontSpec {
                family: style.track_info_font_family.trim().to_string(),
                bold: style.track_info_font_weight >= 600,
                italic: style.track_info_font_italic,
            })
        };
        self.track_info_scale = if style.track_info_font_scale_percent.is_finite()
            && style.track_info_font_scale_percent > 0.0
        {
            (style.track_info_font_scale_percent.clamp(50.0, 200.0)) / 100.0
        } else {
            1.0
        };
        self.track_info_brush = try_parse_css_color(Some(&style.track_info_color));

        self.text_shadow = parse_shadow(Some(&style.text_shadow));
        self.track_info_shadow = parse_shadow(Some(&style.track_info_text_shadow));

        // 外观里也带着封面开关：收起时要把封面从布局里摘掉，否则左边会空出一条。
        self.show_cover = style.show_cover;

        for row in &mut self.rows {
            row.invalidate_runs();
        }

        self.layout_valid = false;
    }

    /// 下发封面占位（首字母 + 色块）。预览场景使用。
    pub fn set_cover(&mut self, data_uri: &str, fallback_text: &str, fallback_color: &str) {
        self.cover_fallback_text = fallback_text.chars().take(1).collect();
        self.cover_fallback_color = parse_css_color(Some(fallback_color), Color::TRANSPARENT);

        if data_uri == self.cover_data_uri && self.cover_image_a.is_none() && self.cover_image_b.is_none() {
            return;
        }

        self.cover_data_uri = data_uri.to_string();
        self.fade_cover_image(None);
    }

    /// 下发解码后的位图封面（或 `None` 退回首字母色块），带 440ms 双图交叉淡入淡出。
    pub fn set_cover_image(
        &mut self,
        image: Option<Arc<CoverImage>>,
        fallback_text: &str,
        fallback_color: &str,
    ) {
        self.cover_fallback_text = fallback_text.chars().take(1).collect();
        self.cover_fallback_color = parse_css_color(Some(fallback_color), Color::TRANSPARENT);

        let current = if self.cover_image_on_a {
            &self.cover_image_b
        } else {
            &self.cover_image_a
        };
        let same = match (current, &image) {
            (None, None) => !self.cover_opacity_a.is_running() && !self.cover_opacity_b.is_running(),
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            _ => false,
        };
        if same {
            return;
        }

        self.cover_data_uri.clear();
        self.fade_cover_image(image);
    }

    fn fade_cover_image(&mut self, image: Option<Arc<CoverImage>>) {
        let has_bitmap = image.is_some();
        match image {
            None => {
                self.cover_opacity_a.retarget(0.0, layout::COVER_FADE_MS, Ease::Linear);
                self.cover_opacity_b.retarget(0.0, layout::COVER_FADE_MS, Ease::Linear);
            }
            Some(img) => {
                if self.cover_image_on_a {
                    self.cover_image_b = Some(img);
                    self.cover_bitmap_b = None;
                    self.cover_opacity_b.retarget(1.0, layout::COVER_FADE_MS, Ease::Linear);
                    self.cover_opacity_a.retarget(0.0, layout::COVER_FADE_MS, Ease::Linear);
                } else {
                    self.cover_image_a = Some(img);
                    self.cover_bitmap_a = None;
                    self.cover_opacity_a.retarget(1.0, layout::COVER_FADE_MS, Ease::Linear);
                    self.cover_opacity_b.retarget(0.0, layout::COVER_FADE_MS, Ease::Linear);
                }
                self.cover_image_on_a = !self.cover_image_on_a;
            }
        }
        self.cover_fallback_opacity
            .retarget(if has_bitmap { 0.0 } else { 1.0 }, layout::COVER_FADE_MS, Ease::Linear);
    }

    /// 下发曲目信息块；宽度为 0 表示收起。
    pub fn set_track_info(&mut self, title: &str, artist: &str, width_dip: f64) {
        let width = if width_dip.is_finite() && width_dip > 0.0 { width_dip } else { 0.0 };
        if self.track_info_title == title
            && self.track_info_artist == artist
            && (width - self.track_info_width_dip).abs() <= 0.5
        {
            return;
        }

        self.track_info_title = title.to_string();
        self.track_info_artist = artist.to_string();
        self.track_info_width_dip = width;
        self.layout_valid = false;
    }

    /// 悬停磨砂作用在哪一块上。
    pub fn set_overlay(&mut self, region: OverlayRegion) {
        if self.overlay == region {
            return;
        }

        self.overlay = region;
        let blur_lyrics = region == OverlayRegion::Lyrics;
        let blur_info = region == OverlayRegion::Info;

        self.overlay_film
            .retarget(if blur_lyrics { 1.0 } else { 0.0 }, OVERLAY_FADE_MS, Ease::Linear);
        self.blur_lyrics.retarget(
            if blur_lyrics { OVERLAY_BLUR_RADIUS } else { 0.0 },
            OVERLAY_FADE_MS,
            Ease::Linear,
        );
        self.blur_cover.retarget(
            if blur_info { OVERLAY_BLUR_RADIUS } else { 0.0 },
            OVERLAY_FADE_MS,
            Ease::Linear,
        );
        self.blur_info.retarget(
            if blur_info { OVERLAY_BLUR_RADIUS } else { 0.0 },
            OVERLAY_FADE_MS,
            Ease::Linear,
        );
    }

    /// 呈现一帧歌词。
    pub fn present(&mut self, frame: &Frame, animate_transition: bool) {
        if self.delivery_paused {
            self.pending_frame = Some(frame.clone());
            return;
        }

        self.present_core(frame, animate_transition);
    }

    // ---------------------------------------------------------------- 帧处理

    fn present_core(&mut self, frame: &Frame, animate_transition: bool) {
        if !frame.is_visible {
            // 不可见帧把两行清空，不留上一首的残影。
            self.roll = None;
            self.track_offset = 0.0;
            self.secondary_opacity = SECONDARY_BASE_OPACITY;
            self.pending_frame = None;
            self.has_content = false;
            self.last_frame = frame.clone();
            for row in &mut self.rows {
                row.reset();
            }
            return;
        }

        if let Some(roll) = &self.roll {
            // 上滚途中来的新帧只更新"升格行"的逐字进度，其余排队到收尾后再落地。
            if frame.current_line_index == roll.promoted_line_index {
                let row = roll.promoted_row;
                self.rows[row].scan.set_target(frame.word_scan_progress);
            }

            self.pending_frame = Some(frame.clone());
            return;
        }

        let same_line = self.has_content
            && self.last_frame.current_line_index == frame.current_line_index
            && self.last_frame.track_id == frame.track_id;

        if !self.has_content || !animate_transition || same_line {
            self.apply_in_place(frame);
        } else {
            self.start_roll(frame);
        }

        self.has_content = true;
        self.last_frame = frame.clone();
    }

    fn apply_in_place(&mut self, frame: &Frame) {
        self.track_offset = 0.0;
        self.secondary_opacity = SECONDARY_BASE_OPACITY;

        let primary_align = self.primary_alignment();
        let secondary_align = self.secondary_alignment();
        let current_size = self.metrics.current_font_size;
        let next_size = self.metrics.next_font_size;

        self.rows[0].configure(
            &frame.current,
            current_size,
            self.primary,
            CURRENT_LINE_REST_OPACITY,
            primary_align,
            PRIMARY_OFFSET_Y_DIP,
        );
        self.rows[0].scan.set_target(frame.word_scan_progress);

        if frame.translation_mode {
            self.rows[1].configure(
                &frame.current_translation,
                next_size,
                self.translation,
                TRANSLATION_LINE_OPACITY,
                secondary_align,
                SECONDARY_OFFSET_Y_DIP,
            );
        } else {
            let opacity = secondary_opacity(self.secondary_opacity, frame.line_progress);
            self.secondary_opacity = opacity;
            self.rows[1].configure(
                &frame.next,
                next_size,
                self.secondary,
                opacity,
                secondary_align,
                SECONDARY_OFFSET_Y_DIP,
            );
        }

        self.rows[1].scan.set_target(None);
        self.rows[2].reset();
        self.rows[3].reset();
    }

    fn start_roll(&mut self, frame: &Frame) {
        let pair = frame.translation_mode;
        let pitch = if pair { self.metrics.line_pitch * 2.0 } else { self.metrics.line_pitch };
        let duration = if pair { PAIR_ROLL_DURATION_MS } else { ROLL_DURATION_MS };

        let primary_align = self.primary_alignment();
        let secondary_align = self.secondary_alignment();
        let current_size = self.metrics.current_font_size;
        let next_size = self.metrics.next_font_size;

        let promoted_row = if pair { 2 } else { 1 };
        let leaving_opacity_from = self.rows[0].opacity;
        let leaving_scale_from = self.rows[0].scale;
        let promoted_opacity_from;
        let promoted_scale_from;

        if pair {
            // 译文对：新的一组（主行 + 译文）从下面滚进来，旧的一组整体滚出上方。这一路只动整轨位移。
            self.rows[2].configure(
                &frame.current,
                current_size,
                self.primary,
                CURRENT_LINE_REST_OPACITY,
                primary_align,
                PRIMARY_OFFSET_Y_DIP,
            );
            self.rows[2].scan.set_target(frame.word_scan_progress);
            self.rows[3].configure(
                &frame.current_translation,
                next_size,
                self.translation,
                TRANSLATION_LINE_OPACITY,
                secondary_align,
                SECONDARY_OFFSET_Y_DIP,
            );
            self.rows[3].scan.set_target(None);
            promoted_opacity_from = self.rows[2].opacity;
            promoted_scale_from = self.rows[2].scale;
        } else {
            // 单行：升格行占第二行的位置，新的一句接在第三行；升格行从第二行字号放大到主行字号并淡入。
            promoted_opacity_from = self.secondary_opacity;
            promoted_scale_from = if current_size > 0.0 { next_size / current_size } else { 1.0 };
            self.rows[1].configure(
                &frame.current,
                current_size,
                self.primary,
                promoted_opacity_from,
                primary_align,
                PRIMARY_OFFSET_Y_DIP,
            );
            self.rows[1].scale = promoted_scale_from;
            self.rows[1].scan.set_target(frame.word_scan_progress);

            self.rows[2].configure(
                &frame.next,
                next_size,
                self.secondary,
                SECONDARY_BASE_OPACITY,
                secondary_align,
                SECONDARY_OFFSET_Y_DIP,
            );
            self.rows[2].scan.set_target(None);
        }

        self.roll = Some(Roll {
            promoted_line_index: frame.current_line_index,
            promoted_row,
            pair,
            elapsed: 0.0,
            duration,
            from_offset: self.track_offset,
            to_offset: -pitch,
            leaving_opacity: (leaving_opacity_from, LEAVING_LINE_OPACITY),
            leaving_scale: (leaving_scale_from, LEAVING_LINE_SCALE),
            promoted_opacity: (promoted_opacity_from, CURRENT_LINE_REST_OPACITY),
            promoted_scale: (promoted_scale_from, 1.0),
        });
    }

    fn finish_roll(&mut self, start_frame: &Frame) {
        let queued = self.pending_frame.take();

        // 收尾必须落"最新一帧"：起滚那一帧是换行瞬间的快照，它的逐字进度≈0，拿它落地会让这一行的擦亮从 0 重扫。
        let landed = match &queued {
            Some(latest)
                if latest.current_line_index == start_frame.current_line_index
                    && latest.track_id == start_frame.track_id =>
            {
                latest.clone()
            }
            _ => start_frame.clone(),
        };

        self.roll = None;
        self.track_offset = 0.0;
        self.apply_in_place(&landed);
        self.last_frame = landed.clone();

        // 排队帧属于"再下一句"时才需要接着滚；同一句的排队帧已经落地了，不能再滚一次。
        if let Some(next) = queued {
            if next.current_line_index != landed.current_line_index || next.track_id != landed.track_id {
                self.present_core(&next, true);
            }
        }
    }

    fn primary_alignment(&self) -> Align {
        match self.text_alignment.as_str() {
            "Right" => Align::Right,
            "Center" => Align::Center,
            _ => Align::Left,
        }
    }

    fn secondary_alignment(&self) -> Align {
        match self.text_alignment.as_str() {
            "Right" => Align::Right,
            "Center" => Align::Center,
            "Split" => Align::Right,
            _ => Align::Left,
        }
    }

    // ---------------------------------------------------------------- 动画推进

    /// 推进 `dt_ms` 毫秒；返回 `true` 表示画面还需要重绘。
    pub fn step(&mut self, dt_ms: f64) -> bool {
        let dt = dt_ms.clamp(0.0, 120.0);
        let dpr = self.pixels_per_dip.max(1.0);
        let mut active = false;

        if let Some(roll) = &mut self.roll {
            roll.elapsed += dt;
            let progress = (roll.elapsed / roll.duration).clamp(0.0, 1.0);
            let eased = ease_out_cubic(progress);
            let from = roll.from_offset;
            let to = roll.to_offset;
            self.track_offset = ((from + (to - from) * eased) * dpr).round() / dpr;

            if !roll.pair {
                let leaving_opacity = roll.leaving_opacity;
                let leaving_scale = roll.leaving_scale;
                let promoted_opacity = roll.promoted_opacity;
                let promoted_scale = roll.promoted_scale;
                let promoted_row = roll.promoted_row;

                self.rows[0].opacity = leaving_opacity.0 + (leaving_opacity.1 - leaving_opacity.0) * eased;
                self.rows[0].scale = leaving_scale.0 + (leaving_scale.1 - leaving_scale.0) * eased;
                self.rows[promoted_row].opacity =
                    promoted_opacity.0 + (promoted_opacity.1 - promoted_opacity.0) * eased;
                self.rows[promoted_row].scale =
                    promoted_scale.0 + (promoted_scale.1 - promoted_scale.0) * eased;
            }

            active = true;

            if progress >= 1.0 {
                let start_frame = self.last_frame.clone();
                self.finish_roll(&start_frame);
            }
        }

        for row in &mut self.rows {
            if row.scan.step(dt) {
                active = true;
            }
        }

        if self.overlay_film.step(dt) {
            active = true;
        }
        if self.blur_lyrics.step(dt) {
            active = true;
        }
        if self.blur_cover.step(dt) {
            active = true;
        }
        if self.blur_info.step(dt) {
            active = true;
        }
        if self.cover_fallback_opacity.step(dt) {
            active = true;
        }
        if self.cover_opacity_a.step(dt) {
            active = true;
        } else if self.cover_opacity_a.value() <= 0.001 && self.cover_image_a.is_some() {
            self.cover_image_a = None;
            self.cover_bitmap_a = None;
        }
        if self.cover_opacity_b.step(dt) {
            active = true;
        } else if self.cover_opacity_b.value() <= 0.001 && self.cover_image_b.is_some() {
            self.cover_image_b = None;
            self.cover_bitmap_b = None;
        }

        active
    }

    /// 是否还有动画在跑（宿主据此决定帧定时器要不要继续）。
    pub fn is_animating(&self) -> bool {
        self.roll.is_some()
            || self.rows.iter().any(|row| row.scan.is_smoothing())
            || self.overlay_film.is_running()
            || self.blur_lyrics.is_running()
            || self.blur_cover.is_running()
            || self.blur_info.is_running()
            || self.cover_fallback_opacity.is_running()
            || self.cover_opacity_a.is_running()
            || self.cover_opacity_b.is_running()
    }

    // ---------------------------------------------------------------- 布局

    fn ensure_layout(&mut self, width_dip: f64, content_height_dip: f64) {
        if self.layout_valid
            && (width_dip - self.width_dip).abs() < 0.01
            && (content_height_dip - self.content_height_dip).abs() < 0.01
        {
            return;
        }

        self.width_dip = width_dip;
        self.content_height_dip = content_height_dip;
        self.blocks = compute_blocks(
            width_dip,
            content_height_dip,
            self.show_cover,
            self.cover_size_dip,
            self.track_info_width_dip,
        );
        self.metrics = compute_row_metrics(
            self.blocks.text_area_height,
            self.font_size,
            self.line_gap_percent,
        );
        self.layout_valid = true;

        for row in &mut self.rows {
            row.invalidate_runs();
        }

        // 行高与字号刚被重算，行的字号也必须跟着换；上滚途中不重新落帧，那会把整条轨道的位移清掉。
        if self.has_content && self.roll.is_none() {
            let frame = self.last_frame.clone();
            self.apply_in_place(&frame);
        }
    }

    /// 按指定的字体族、字号与字重量一段文本的宽度（DIP）。曲目信息块可以有自己的字体与字号比例，
    /// 量宽必须用块真正会用的那一套，否则预留的宽度与排版出来的宽度会差一截。
    pub fn measure_text_width_with(
        &mut self,
        text: &str,
        family: &str,
        size: f64,
        bold: bool,
        italic: bool,
    ) -> f64 {
        let key = FontKey {
            family: family.to_string(),
            bold,
            italic,
            size,
        };
        self.text.measure_width(text, &key)
    }

    // ---------------------------------------------------------------- 绘制

    /// 把当前状态画进主 DIB（不画悬停按钮/提示层；`--render-preview` 走这里）。
    pub fn render(
        &mut self,
        width_dip: f64,
        height_dip: f64,
        pixels_per_dip: f64,
        progress: Option<f64>,
        background: Option<Color>,
    ) -> windows::core::Result<RenderOutput> {
        self.render_with_overlay(width_dip, height_dip, pixels_per_dip, progress, background, None)
    }

    /// 把当前状态与悬停交互层（三按钮 / 「鼠标滚轮上下曲」提示）画进主 DIB。
    pub fn render_with_overlay(
        &mut self,
        width_dip: f64,
        height_dip: f64,
        pixels_per_dip: f64,
        progress: Option<f64>,
        background: Option<Color>,
        overlay_ui: Option<OverlayUi>,
    ) -> windows::core::Result<RenderOutput> {
        self.pixels_per_dip = pixels_per_dip.max(1.0);
        let progress_height = if progress.is_some() { 2.0 } else { 0.0 };
        let content_height = (height_dip - progress_height).max(1.0);
        self.ensure_layout(width_dip, content_height);

        let width_px = ((width_dip * self.pixels_per_dip).round() as u32).max(1);
        let height_px = ((height_dip * self.pixels_per_dip).round() as u32).max(1);
        self.ensure_main(width_px, height_px)?;

        if let Some(color) = background {
            let main = self.main.as_mut().expect("主 DIB 已就绪");
            effects::fill_all(main.pixels_mut(), color.to_premultiplied_bgra());
        } else if let Some(main) = self.main.as_mut() {
            main.pixels_mut().fill(0);
        }

        if let Some(cover) = self.blocks.cover {
            self.render_cover(cover.left, cover.top, cover.size)?;
        }

        if let Some(info) = self.blocks.track_info {
            self.render_track_info(info.left, info.width, info.height)?;
        }

        self.render_lyrics(self.blocks.pane_left, self.blocks.pane_width, self.blocks.pane_height)?;

        if let Some(ui) = overlay_ui {
            if ui.show_transport || ui.show_info_hint {
                self.render_overlay_ui(width_dip, content_height, &ui)?;
            }
        }

        if let Some(ratio) = progress {
            let strip = (2.0 * self.pixels_per_dip).round().max(1.0) as i32;
            let main = self.main.as_mut().expect("主 DIB 已就绪");
            let (main_width, main_height) = (main.width() as usize, main.height() as usize);
            let top = main_height as i32 - strip;
            let full = Color::argb(0x33, 0xFF, 0xFF, 0xFF).to_premultiplied_bgra();
            let filled = Color::WHITE.to_premultiplied_bgra();

            effects::fill_rect_over(
                main.pixels_mut(),
                main_width,
                main_height,
                0,
                top,
                main_width as i32,
                strip,
                full,
                1.0,
            );
            effects::fill_rect_over(
                main.pixels_mut(),
                main_width,
                main_height,
                0,
                top,
                ((main_width as f64) * ratio.clamp(0.0, 1.0)).round() as i32,
                strip,
                filled,
                1.0,
            );
        }

        Ok(RenderOutput { width_px, height_px })
    }

    /// 主 DIB 的像素（预乘 BGRA），供 `UpdateLayeredWindow` 或预览落盘使用。
    pub fn pixels(&self) -> &[u8] {
        self.main.as_ref().expect("主 DIB 已就绪").pixels()
    }

    pub fn main_dib(&self) -> &PlainDib {
        self.main.as_ref().expect("主 DIB 已就绪")
    }

    fn ensure_main(&mut self, width_px: u32, height_px: u32) -> windows::core::Result<()> {
        let matches = self
            .main
            .as_ref()
            .map(|dib| dib.width() == width_px && dib.height() == height_px)
            .unwrap_or(false);
        if !matches {
            self.main = Some(PlainDib::new(width_px, height_px)?);
        }

        Ok(())
    }

    fn ensure_surface(
        slot: &mut Option<Surface>,
        devices: &Devices,
        width_px: u32,
        height_px: u32,
        pixels_per_dip: f64,
    ) -> windows::core::Result<bool> {
        let matches = slot
            .as_ref()
            .map(|surface| surface.dib().width() == width_px && surface.dib().height() == height_px)
            .unwrap_or(false);
        if !matches {
            *slot = Some(Surface::new(devices, width_px, height_px, pixels_per_dip)?);
            return Ok(true);
        }

        Ok(false)
    }

    fn render_cover(&mut self, left_dip: f64, top_dip: f64, size_dip: f64) -> windows::core::Result<()> {
        let size_px = ((size_dip * self.pixels_per_dip).round() as u32).max(1);
        let recreated = Self::ensure_surface(
            &mut self.cover_surface,
            &self.devices,
            size_px,
            size_px,
            self.pixels_per_dip,
        )?;
        if recreated {
            self.cover_bitmap_a = None;
            self.cover_bitmap_b = None;
        }

        let target = self.cover_surface.as_ref().expect("封面层已就绪").target().clone();
        if self.cover_bitmap_a.is_none() {
            if let Some(img) = &self.cover_image_a {
                self.cover_bitmap_a = d2d::create_bitmap(&target, img.width, img.height, &img.pixels).ok();
            }
        }
        if self.cover_bitmap_b.is_none() {
            if let Some(img) = &self.cover_image_b {
                self.cover_bitmap_b = d2d::create_bitmap(&target, img.width, img.height, &img.pixels).ok();
            }
        }

        let surface = self.cover_surface.as_ref().expect("封面层已就绪");
        let target = surface.target();
        surface.begin();
        unsafe { target.Clear(None) };

        let bounds = d2d::rect_f(0.0, 0.0, size_dip, size_dip);
        let geometry = d2d::rounded_rectangle_geometry(&self.devices, bounds, COVER_CORNER_RADIUS_DIP as f32)?;
        d2d::push_geometry_mask_layer(target, bounds, &geometry)?;

        let base = d2d::solid_brush(target, Color::rgb(COVER_BASE_COLOR.0, COVER_BASE_COLOR.1, COVER_BASE_COLOR.2).to_d2d())?;
        d2d::fill_rectangle(target, bounds, &base);

        let fallback_opacity = self.cover_fallback_opacity.value();
        if fallback_opacity > 0.001 {
            let fallback = d2d::solid_brush(target, self.cover_fallback_color.with_alpha_scale(fallback_opacity).to_d2d())?;
            d2d::fill_rectangle(target, bounds, &fallback);

            if !self.cover_fallback_text.is_empty() {
                let key = FontKey {
                    family: self.font.family.clone(),
                    bold: true,
                    italic: false,
                    size: COVER_FALLBACK_FONT_SIZE_DIP,
                };
                let layout = self.text.layout(&self.cover_fallback_text, &key)?;
                let color = Color::argb(
                    COVER_FALLBACK_TEXT_COLOR.0,
                    COVER_FALLBACK_TEXT_COLOR.1,
                    COVER_FALLBACK_TEXT_COLOR.2,
                    COVER_FALLBACK_TEXT_COLOR.3,
                );
                let brush = d2d::solid_brush(target, color.with_alpha_scale(fallback_opacity).to_d2d())?;
                let x = ((size_dip - layout.width) / 2.0).max(0.0);
                let y = ((size_dip - layout.height) / 2.0).max(0.0);
                d2d::draw_layout(target, &layout.layout, x, y, &brush);
            }
        }

        let opacity_a = self.cover_opacity_a.value();
        if opacity_a > 0.001 {
            if let Some(bitmap) = &self.cover_bitmap_a {
                d2d::draw_bitmap(target, bitmap, bounds, opacity_a);
            }
        }
        let opacity_b = self.cover_opacity_b.value();
        if opacity_b > 0.001 {
            if let Some(bitmap) = &self.cover_bitmap_b {
                d2d::draw_bitmap(target, bitmap, bounds, opacity_b);
            }
        }

        unsafe { target.PopLayer() };
        surface.end()?;

        composite_layer(
            self.main.as_mut().expect("主 DIB 已就绪"),
            self.pixels_per_dip,
            surface.dib().pixels(),
            size_px,
            size_px,
            left_dip,
            top_dip,
            None,
            self.blur_cover.value(),
            None,
        );

        Ok(())
    }

    fn render_track_info(&mut self, left_dip: f64, width_dip: f64, height_dip: f64) -> windows::core::Result<()> {
        let width_px = ((width_dip * self.pixels_per_dip).round() as u32).max(1);
        let height_px = ((height_dip * self.pixels_per_dip).round() as u32).max(1);
        Self::ensure_surface(
            &mut self.info_surface,
            &self.devices,
            width_px,
            height_px,
            self.pixels_per_dip,
        )?;

        let font = self.track_info_font.clone().unwrap_or_else(|| self.font.clone());
        let title_key = font.key(self.metrics.current_font_size * self.track_info_scale);
        let artist_key = font.key(self.metrics.next_font_size * self.track_info_scale);

        let title_runs = self.text.build_runs(&self.track_info_title, &title_key, 0.0, width_dip, true)?;
        let artist_runs = if self.track_info_artist.is_empty() {
            RunSet::default()
        } else {
            self.text.build_runs(&self.track_info_artist, &artist_key, 0.0, width_dip, true)?
        };

        let gap = if self.track_info_artist.is_empty() { 0.0 } else { self.metrics.row_gap };
        let total = title_runs.height + gap + artist_runs.height;
        let mut y = ((height_dip - total) / 2.0).max(0.0);

        let surface = self.info_surface.as_ref().expect("曲目信息层已就绪");
        let target = surface.target();
        surface.begin();
        unsafe { target.Clear(None) };

        let align = self.primary_alignment();
        let title_color = self.track_info_brush.unwrap_or(self.primary);
        let artist_color = self.track_info_brush.unwrap_or(self.secondary);

        if !title_runs.runs.is_empty() {
            let brush = d2d::solid_brush(target, title_color.with_alpha_scale(0.98).to_d2d())?;
            let x = align_offset(align, width_dip, title_runs.width);
            for run in &title_runs.runs {
                d2d::draw_layout(target, &run.layout, x + run.x, y, &brush);
            }
        }

        y += title_runs.height + gap;

        if !artist_runs.runs.is_empty() {
            let brush = d2d::solid_brush(target, artist_color.with_alpha_scale(0.72).to_d2d())?;
            let x = align_offset(align, width_dip, artist_runs.width);
            for run in &artist_runs.runs {
                d2d::draw_layout(target, &run.layout, x + run.x, y, &brush);
            }
        }

        surface.end()?;

        composite_layer(
            self.main.as_mut().expect("主 DIB 已就绪"),
            self.pixels_per_dip,
            surface.dib().pixels(),
            width_px,
            height_px,
            left_dip,
            0.0,
            self.track_info_shadow,
            self.blur_info.value(),
            None,
        );

        Ok(())
    }

    fn render_lyrics(&mut self, left_dip: f64, width_dip: f64, height_dip: f64) -> windows::core::Result<()> {
        if width_dip <= 0.0 || height_dip <= 0.0 {
            return Ok(());
        }

        let width_px = ((width_dip * self.pixels_per_dip).round() as u32).max(1);
        let height_px = ((height_dip * self.pixels_per_dip).round() as u32).max(1);
        Self::ensure_surface(
            &mut self.lyrics_surface,
            &self.devices,
            width_px,
            height_px,
            self.pixels_per_dip,
        )?;

        for index in 0..self.rows.len() {
            self.ensure_runs(index);
        }

        let surface = self.lyrics_surface.as_ref().expect("歌词层已就绪");
        let target = surface.target();
        surface.begin();
        unsafe { target.Clear(None) };

        let available_width = self.blocks.text_area_width;
        let available_height = self.blocks.text_area_height;
        if available_width > 0.0 && available_height > 0.0 {
            let base = windows_numerics::Matrix3x2::translation(
                layout::PANE_PADDING_LEFT_DIP as f32,
                layout::PANE_PADDING_TOP_DIP as f32,
            );

            unsafe {
                target.SetTransform(&base);
                target.PushAxisAlignedClip(
                    &d2d::rect_f(0.0, 0.0, available_width, available_height),
                    windows::Win32::Graphics::Direct2D::D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                );
            }

            for index in 0..self.rows.len() {
                let top = index as f64 * self.metrics.line_pitch + self.track_offset + self.rows[index].offset_y;
                if top > available_height || top + self.metrics.row_height < 0.0 {
                    continue;
                }

                self.draw_row(target, index, top)?;
            }

            unsafe {
                target.PopAxisAlignedClip();
                target.SetTransform(&windows_numerics::Matrix3x2::identity());
            }
        }

        surface.end()?;

        let film = self.overlay_film.value();
        composite_layer(
            self.main.as_mut().expect("主 DIB 已就绪"),
            self.pixels_per_dip,
            surface.dib().pixels(),
            width_px,
            height_px,
            left_dip,
            0.0,
            self.text_shadow,
            self.blur_lyrics.value(),
            (film > 0.001).then_some(film),
        );

        Ok(())
    }

    /// 绘制悬停交互层：歌词区三按钮（34×34 DIP，Segoe MDL2 Assets）或信息区「鼠标滚轮上下曲」胶囊提示。
    fn render_overlay_ui(
        &mut self,
        width_dip: f64,
        content_height_dip: f64,
        ui: &OverlayUi,
    ) -> windows::core::Result<()> {
        let width_px = ((width_dip * self.pixels_per_dip).round() as u32).max(1);
        let height_px = ((content_height_dip * self.pixels_per_dip).round() as u32).max(1);
        Self::ensure_surface(
            &mut self.overlay_surface,
            &self.devices,
            width_px,
            height_px,
            self.pixels_per_dip,
        )?;

        let glyph_key = FontKey {
            family: "Segoe MDL2 Assets".to_string(),
            bold: false,
            italic: false,
            size: 14.0,
        };
        let hint_size = (ui.bar_height_dip * 0.32).clamp(10.0, 14.0);
        let hint_key = FontKey {
            family: self.font.family.clone(),
            bold: false,
            italic: false,
            size: hint_size,
        };

        let btns = if ui.show_transport {
            let (cluster_left, _) =
                layout::transport_cluster_x_range(self.blocks.pane_left, self.blocks.pane_width);
            let btn_h = layout::TRANSPORT_BUTTON_SIZE_DIP.min(content_height_dip);
            let btn_top = ((content_height_dip - btn_h) / 2.0).max(0.0);
            let items = [
                (TransportButton::Previous, "\u{E892}", ui.can_previous),
                (
                    TransportButton::PlayPause,
                    if ui.is_playing { "\u{E769}" } else { "\u{E768}" },
                    ui.can_play_pause,
                ),
                (TransportButton::Next, "\u{E893}", ui.can_next),
            ];
            let mut layouts = Vec::with_capacity(3);
            for (idx, (kind, glyph, enabled)) in items.into_iter().enumerate() {
                let bx = cluster_left + idx as f64 * layout::TRANSPORT_BUTTON_SIZE_DIP;
                let text_layout = self.text.layout(glyph, &glyph_key)?;
                layouts.push((kind, bx, btn_top, btn_h, enabled, text_layout));
            }
            Some(layouts)
        } else {
            None
        };

        let hint = if ui.show_info_hint && self.blocks.pane_left > layout::LAYOUT_PADDING_INLINE_DIP + 1.0 {
            let info_left = layout::LAYOUT_PADDING_INLINE_DIP;
            let info_w = (self.blocks.pane_left - layout::LAYOUT_PADDING_INLINE_DIP).max(0.0);
            let text_layout = self.text.layout("鼠标滚轮上下曲", &hint_key)?;
            Some((info_left, info_w, text_layout))
        } else {
            None
        };

        let surface = self.overlay_surface.as_ref().expect("交互层已就绪");
        let target = surface.target();
        surface.begin();
        unsafe { target.Clear(None) };

        if let Some(buttons) = btns {
            let hover_bg = d2d::solid_brush(target, Color::argb(0x33, 0xFF, 0xFF, 0xFF).to_d2d())?;
            let press_bg = d2d::solid_brush(target, Color::argb(0x66, 0xFF, 0xFF, 0xFF).to_d2d())?;
            let fg_enabled = d2d::solid_brush(target, Color::WHITE.to_d2d())?;
            let fg_disabled = d2d::solid_brush(target, Color::argb(0x59, 0xFF, 0xFF, 0xFF).to_d2d())?;

            for (kind, bx, btn_top, btn_h, enabled, text_layout) in buttons {
                let bounds = d2d::rect_f(
                    bx,
                    btn_top,
                    bx + layout::TRANSPORT_BUTTON_SIZE_DIP,
                    btn_top + btn_h,
                );
                if enabled {
                    if ui.pressed == Some(kind) {
                        d2d::fill_rounded_rectangle(target, bounds, 3.0, &press_bg);
                    } else if ui.hovered == Some(kind) {
                        d2d::fill_rounded_rectangle(target, bounds, 3.0, &hover_bg);
                    }
                }
                let tx = bx + ((layout::TRANSPORT_BUTTON_SIZE_DIP - text_layout.width) / 2.0).max(0.0);
                let ty = btn_top + ((btn_h - text_layout.height) / 2.0).max(0.0);
                let fg = if enabled { &fg_enabled } else { &fg_disabled };
                d2d::draw_layout(target, &text_layout.layout, tx, ty, fg);
            }
        }

        if let Some((info_left, info_w, text_layout)) = hint {
            let pill_w = (text_layout.width + 12.0).min((info_w - 2.0).max(0.0));
            let pill_h = (text_layout.height + 4.0).min((content_height_dip - 6.0).max(0.0));
            if pill_w > 4.0 && pill_h > 4.0 {
                let px = info_left + ((info_w - pill_w) / 2.0).max(0.0);
                let py = ((content_height_dip - pill_h) / 2.0).max(0.0);
                let bounds = d2d::rect_f(px, py, px + pill_w, py + pill_h);
                let pill_bg = d2d::solid_brush(target, Color::argb(0x59, 0x00, 0x00, 0x00).to_d2d())?;
                d2d::fill_rounded_rectangle(target, bounds, 3.0, &pill_bg);

                unsafe {
                    target.PushAxisAlignedClip(
                        &bounds,
                        windows::Win32::Graphics::Direct2D::D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                    );
                }
                let fg = d2d::solid_brush(target, Color::WHITE.to_d2d())?;
                let tx = px + (pill_w - text_layout.width) / 2.0;
                let ty = py + (pill_h - text_layout.height) / 2.0;
                d2d::draw_layout(target, &text_layout.layout, tx, ty, &fg);
                unsafe { target.PopAxisAlignedClip() };
            }
        }

        surface.end()?;

        composite_layer(
            self.main.as_mut().expect("主 DIB 已就绪"),
            self.pixels_per_dip,
            surface.dib().pixels(),
            width_px,
            height_px,
            0.0,
            0.0,
            None,
            0.0,
            None,
        );

        Ok(())
    }

    /// 取这一行要画的文本段，并决定它是否走水平滚动。
    fn ensure_runs(&mut self, index: usize) {
        let available = self.blocks.text_area_width;
        let row = &mut self.rows[index];
        if row.text.is_empty() {
            row.runs = None;
            row.runs_key = None;
            row.scrolling = false;
            row.natural_width = 0.0;
            return;
        }

        let key = RunKey {
            text: row.text.clone(),
            font: self.font.clone(),
            font_size: row.font_size,
            spacing: self.character_spacing_percent,
            available,
        };
        if row.runs.is_some() && row.runs_key.as_ref() == Some(&key) {
            return;
        }

        let font_key = self.font.key(row.font_size);
        let spacing_px = ((self.character_spacing_percent / 100.0) * row.font_size).max(0.0);
        let text = row.text.clone();
        let scanning = row.scan.target().is_some();

        let natural = match self.text.build_runs(&text, &font_key, spacing_px, available, false) {
            Ok(runs) => runs,
            Err(_) => return,
        };
        let natural_width = natural.width;

        let scrolling = scanning && available > 0.0 && natural_width > available + 0.5;
        let chosen = if scrolling || available <= 0.0 || natural_width <= available {
            natural
        } else {
            match self.text.build_runs(&text, &font_key, spacing_px, available, true) {
                Ok(runs) => runs,
                Err(_) => return,
            }
        };

        let row = &mut self.rows[index];
        // 自然宽度永远记"没截断的那一版"，否则下一帧会误判成放得下。
        row.natural_width = natural_width;
        row.scrolling = scrolling;
        row.runs = Some(chosen);
        row.runs_key = Some(key);
    }

    fn draw_row(&self, target: &ID2D1RenderTarget, index: usize, top: f64) -> windows::core::Result<()> {
        let available = self.blocks.text_area_width.max(0.0);
        let row_height = self.metrics.row_height;
        let pixels_per_dip = self.pixels_per_dip;

        let (text_width, runs_height, scrolling, align, scale, opacity, font_size, scan_target, scan_display, natural_width, has_runs) = {
            let row = &self.rows[index];
            match &row.runs {
                Some(runs) if !runs.runs.is_empty() => (
                    runs.width,
                    runs.height,
                    row.scrolling,
                    row.align,
                    row.scale,
                    row.opacity,
                    row.font_size,
                    row.scan.target(),
                    row.scan.display(),
                    row.natural_width,
                    true,
                ),
                _ => (0.0, 0.0, false, row.align, row.scale, row.opacity, row.font_size, None, 0.0, 0.0, false),
            }
        };

        if !has_runs {
            return Ok(());
        }

        // 水平滚动的位移在绘制这一帧时现算：它只依赖扫描头与这一行的自然宽度。
        let scroll = if scrolling {
            let raw = resolve_scroll_offset(natural_width, available, scan_target, scan_display);
            (raw * pixels_per_dip.max(1.0)).round() / pixels_per_dip.max(1.0)
        } else {
            0.0
        };

        let origin_x = if scrolling {
            -scroll
        } else {
            match align {
                Align::Right => (available - text_width).max(0.0),
                Align::Center => ((available - text_width) / 2.0).max(0.0),
                Align::Left => 0.0,
            }
        };
        let origin_y = top + ((row_height - (runs_height + LINE_TEXT_PADDING_BOTTOM_DIP)) / 2.0).max(0.0);

        // 缩放要叠在歌词框内边距的平移之上（与 C# 版在已有布局偏移上再压一层 ScaleTransform 同义），
        // 直接换掉平移会让被缩放的行整体往左上飘走。
        let base_transform = windows_numerics::Matrix3x2::translation(
            layout::PANE_PADDING_LEFT_DIP as f32,
            layout::PANE_PADDING_TOP_DIP as f32,
        );
        let scaled = (scale - 1.0).abs() > 0.0001;
        if scaled {
            let origin_for_scale = match align {
                Align::Right => available,
                Align::Center => available / 2.0,
                Align::Left => 0.0,
            };
            let transform =
                d2d::scale_around(scale, origin_for_scale, top + row_height / 2.0) * base_transform;
            unsafe { target.SetTransform(&transform) };
        }

        let opacity = opacity.clamp(0.0, 1.0);
        let bounds = d2d::rect_f(0.0, 0.0, available, self.blocks.text_area_height);

        if scan_target.is_some() {
            let display = scan_display.clamp(0.0, 1.0);
            let feather_px = WORD_SCAN_FEATHER_EM * font_size;
            let span = text_width.max(1.0);
            let feather = (feather_px / span).min(display.min(1.0 - display));

            let base = d2d::solid_brush(target, self.scan_base.with_alpha_scale(opacity).to_d2d())?;
            self.draw_runs(target, index, origin_x, origin_y, &base);

            let mask = d2d::alpha_gradient_brush(
                target,
                windows_numerics::Vector2::new(origin_x as f32, origin_y as f32),
                windows_numerics::Vector2::new((origin_x + span) as f32, origin_y as f32),
                &[
                    (0.0, 1.0),
                    ((display - feather).clamp(0.0, 1.0) as f32, 1.0),
                    ((display + feather).clamp(0.0, 1.0) as f32, 0.0),
                    (1.0, 0.0),
                ],
            )?;
            d2d::push_opacity_mask_layer(target, bounds, &mask)?;

            let overlay = d2d::solid_brush(target, self.scan_overlay.with_alpha_scale(opacity).to_d2d())?;
            self.draw_runs(target, index, origin_x, origin_y, &overlay);
            unsafe { target.PopLayer() };
        } else {
            let brush = d2d::solid_brush(target, self.rows[index].brush.with_alpha_scale(opacity).to_d2d())?;
            self.draw_runs(target, index, origin_x, origin_y, &brush);
        }

        if scaled {
            unsafe { target.SetTransform(&base_transform) };
        }

        Ok(())
    }

    fn draw_runs(&self, target: &ID2D1RenderTarget, index: usize, origin_x: f64, origin_y: f64, brush: &ID2D1Brush) {
        let row = &self.rows[index];
        if let Some(runs) = &row.runs {
            for run in &runs.runs {
                d2d::draw_layout(target, &run.layout, origin_x + run.x, origin_y, brush);
            }
        }
    }
}

fn align_offset(align: Align, available: f64, text_width: f64) -> f64 {
    match align {
        Align::Right => (available - text_width).max(0.0),
        Align::Center => ((available - text_width) / 2.0).max(0.0),
        Align::Left => 0.0,
    }
}

/// 把一层（阴影 → 内容 → 磨砂 → 白膜）合成到主 DIB 上。
#[allow(clippy::too_many_arguments)]
fn composite_layer(
    main: &mut PlainDib,
    pixels_per_dip: f64,
    layer: &[u8],
    width_px: u32,
    height_px: u32,
    left_dip: f64,
    top_dip: f64,
    shadow: Option<Shadow>,
    blur_radius: f64,
    film: Option<f64>,
) {
    let (width, height) = (width_px as usize, height_px as usize);

    let mut composed: Vec<u8> = match shadow {
        // 阴影的模糊半径按 WPF `DropShadowEffect` 的习惯取一半作 sigma。
        Some(shadow) => {
            let mut buffer =
                effects::shadow(layer, width, height, shadow.blur / 2.0, shadow.color.a as f64 / 255.0);
            effects::composite(&mut buffer, width, height, layer, width, height, 0, 0, 1.0);
            buffer
        }
        None => layer.to_vec(),
    };

    if blur_radius > 0.05 {
        let radius = effects::box_radius_for_sigma(blur_radius / 2.0);
        if radius > 0 {
            composed = effects::blur(&composed, width, height, radius, 3);
        }
    }

    if let Some(opacity) = film {
        let color = Color::argb(
            OVERLAY_FILM_COLOR.0,
            OVERLAY_FILM_COLOR.1,
            OVERLAY_FILM_COLOR.2,
            OVERLAY_FILM_COLOR.3,
        )
        .to_premultiplied_bgra();
        effects::fill_rect_over(&mut composed, width, height, 0, 0, width as i32, height as i32, color, opacity);
    }

    let (main_width, main_height) = (main.width() as usize, main.height() as usize);
    let offset_x = (left_dip * pixels_per_dip).round() as i32;
    let offset_y = (top_dip * pixels_per_dip).round() as i32;
    effects::composite(
        main.pixels_mut(),
        main_width,
        main_height,
        &composed,
        width,
        height,
        offset_x,
        offset_y,
        1.0,
    );
}
