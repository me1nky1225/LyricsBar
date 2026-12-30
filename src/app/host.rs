//! M2/M3 宿主：SMTC + 网易云歌词呈现、按需重绘、悬停分区、三按钮控制、滚轮切歌、单击激活与点击穿透。

use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

use windows::core::PCWSTR;
use windows::Win32::Graphics::Gdi::{EnumDisplaySettingsW, DEVMODEW, ENUM_CURRENT_SETTINGS};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    ReleaseCapture, SetCapture, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT,
};

use crate::config::settings::{AppSettings, LyricsFrameRate};
use crate::config::store as settings_store;
use crate::log;
use crate::lyrics::presentation::{self, LyricLineCursor};
use crate::media::smtc::TransportCommand;
use crate::media::{activate, MediaSnapshot};
use crate::render::layout::{
    self, COVER_GAP_DIP, LAYOUT_PADDING_INLINE_DIP, TRACK_INFO_AUTO_MAXIMUM_DIP,
    TRACK_INFO_GAP_DIP, TRANSPORT_BUTTON_SIZE_DIP, WEB_LYRICS_HORIZONTAL_INSET_DIP,
};
use crate::render::{geometry, Frame, OverlayRegion, OverlayUi, Renderer, TransportButton};
use crate::win::bar_window::BarWindow;
use crate::win::dock;

use super::style;

const POSITION_EPSILON_SECONDS: f64 = 0.05;
const SCAN_REGRESSION_TOLERANCE: f64 = 0.05;
const SKIP_COOLDOWN: Duration = Duration::from_millis(400);

pub struct Host {
    renderer: Renderer,
    line_cursor: LyricLineCursor,
    last_frame: Frame,
    last_refreshed: MediaSnapshot,
    last_tick: Option<Instant>,
    applied_interval_ms: u32,
    timer_running: bool,
    visible: bool,
    applied_interactive: Option<bool>,

    // 悬停与点击状态（物理像素由事件入口转 DIP 后统一处理）
    pointer_inside: bool,
    pointer_dip_x: Option<f64>,
    overlay_region: OverlayRegion,
    hovered_button: Option<TransportButton>,
    pressed_button: Option<TransportButton>,
    press_outside_transport: bool,
    tracking_leave: bool,
    applied_info_width_dip: f64,
    last_skip_at: Option<Instant>,

    last_logged_track_key: String,
    last_logged_line_index: i32,
    last_scan_line_index: i32,
    last_scan_progress: Option<f64>,
    scan_regression_logged: bool,
}

impl Host {
    pub fn new() -> windows::core::Result<Self> {
        Ok(Self {
            renderer: Renderer::new()?,
            line_cursor: LyricLineCursor::new(),
            last_frame: Frame::hidden(),
            last_refreshed: MediaSnapshot::disconnected(),
            last_tick: None,
            applied_interval_ms: 0,
            timer_running: false,
            visible: false,
            applied_interactive: None,
            pointer_inside: false,
            pointer_dip_x: None,
            overlay_region: OverlayRegion::None,
            hovered_button: None,
            pressed_button: None,
            press_outside_transport: false,
            tracking_leave: false,
            applied_info_width_dip: 0.0,
            last_skip_at: None,
            last_logged_track_key: String::new(),
            last_logged_line_index: i32::MIN,
            last_scan_line_index: i32::MIN,
            last_scan_progress: None,
            scan_regression_logged: false,
        })
    }

    /// 初始帧同步：此时通常尚未连接媒体会话，确保窗口按真实状态隐藏并停掉空闲定时器。
    pub fn start(&mut self, bar: &mut BarWindow) {
        self.tick(bar, &MediaSnapshot::disconnected());
    }

    /// 快照更新：帧定时器在跑时由下一拍带走；定时器停着时只对画面真变化补一次按需重绘。
    pub fn on_snapshot_updated(&mut self, bar: &mut BarWindow, snapshot: &MediaSnapshot) {
        if self.timer_running {
            return;
        }
        if !has_visible_change(snapshot, &self.last_refreshed) {
            return;
        }
        self.tick(bar, snapshot);
    }

    pub fn is_hovering_enabled_button(&self) -> bool {
        let Some(btn) = self.hovered_button else {
            return false;
        };
        let snap = &self.last_refreshed;
        match btn {
            TransportButton::Previous => snap.can_skip_previous,
            TransportButton::PlayPause => snap.can_play_pause,
            TransportButton::Next => snap.can_skip_next,
        }
    }

    pub fn on_mouse_move(&mut self, bar: &mut BarWindow, snapshot: &MediaSnapshot, x_px: i32, y_px: i32) {
        let settings = settings_store::current();
        if !settings.LyricsMouseControlEnabled || !self.visible {
            return;
        }

        let dpr = bar.pixels_per_dip().max(1.0);
        let max_w_px = bar.width_dip() * dpr;
        let max_h_px = bar.height_dip() * dpr;
        let inside = x_px >= 0
            && y_px >= 0
            && (x_px as f64) <= max_w_px
            && (y_px as f64) <= max_h_px;

        if inside && !self.tracking_leave {
            let mut tme = TRACKMOUSEEVENT {
                cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: TME_LEAVE,
                hwndTrack: bar.hwnd(),
                dwHoverTime: 0,
            };
            unsafe {
                if TrackMouseEvent(&mut tme).is_ok() {
                    self.tracking_leave = true;
                }
            }
        }

        let was_inside = self.pointer_inside;
        let prev_region = self.overlay_region;
        let prev_hovered = self.hovered_button;

        self.pointer_inside = inside;
        self.pointer_dip_x = inside.then_some(x_px as f64 / dpr);
        self.refresh_hover_state(&settings, bar);

        if self.pointer_inside != was_inside
            || self.overlay_region != prev_region
            || self.hovered_button != prev_hovered
        {
            self.tick(bar, snapshot);
        }
    }

    pub fn on_mouse_leave(&mut self, bar: &mut BarWindow, snapshot: &MediaSnapshot) {
        self.tracking_leave = false;
        self.press_outside_transport = false;
        if !self.pointer_inside
            && self.overlay_region == OverlayRegion::None
            && self.hovered_button.is_none()
            && self.pressed_button.is_none()
        {
            return;
        }
        self.clear_pointer_state();
        self.tick(bar, snapshot);
    }

    pub fn on_cancel_mode(&mut self, bar: &mut BarWindow, snapshot: &MediaSnapshot) {
        unsafe {
            let _ = ReleaseCapture();
        }
        if !self.pointer_inside
            && self.overlay_region == OverlayRegion::None
            && self.hovered_button.is_none()
            && self.pressed_button.is_none()
            && !self.press_outside_transport
        {
            return;
        }
        self.clear_pointer_state();
        self.tick(bar, snapshot);
    }

    pub fn on_left_down(&mut self, bar: &mut BarWindow, snapshot: &MediaSnapshot, x_px: i32, y_px: i32) {
        self.on_mouse_move(bar, snapshot, x_px, y_px);
        let settings = settings_store::current();
        if !settings.LyricsMouseControlEnabled || !self.visible || !self.pointer_inside {
            return;
        }

        if let Some(btn) = self.hovered_button {
            if self.button_enabled(snapshot, btn) {
                self.pressed_button = Some(btn);
                self.press_outside_transport = false;
                unsafe { SetCapture(bar.hwnd()) };
                self.tick(bar, snapshot);
            }
            return;
        }

        if !self.is_over_transport_cluster(bar, &settings) {
            self.press_outside_transport = true;
        }
    }

    pub fn on_left_up(
        &mut self,
        bar: &mut BarWindow,
        snapshot: &MediaSnapshot,
        x_px: i32,
        y_px: i32,
    ) -> Option<TransportCommand> {
        let was_pressed = self.pressed_button.take();
        if was_pressed.is_some() {
            unsafe {
                let _ = ReleaseCapture();
            }
        }
        self.on_mouse_move(bar, snapshot, x_px, y_px);

        let settings = settings_store::current();
        let mut command_to_run = None;

        if let Some(btn) = was_pressed {
            if self.hovered_button == Some(btn) && self.button_enabled(snapshot, btn) {
                command_to_run = self.try_transport_for_button(snapshot, btn);
            }
            self.press_outside_transport = false;
            self.tick(bar, snapshot);
            return command_to_run;
        }

        let opens_player = self.press_outside_transport
            && self.pointer_inside
            && !self.is_over_transport_cluster(bar, &settings)
            && self.visible
            && settings.LyricsMouseControlEnabled;
        self.press_outside_transport = false;
        if opens_player {
            self.request_open_player(snapshot);
        }
        None
    }

    pub fn on_mouse_wheel(
        &mut self,
        snapshot: &MediaSnapshot,
        delta: i16,
    ) -> Option<TransportCommand> {
        if delta == 0 || !self.visible {
            return None;
        }
        log::info(log::category::TRANSPORT, format!("收到滚轮事件（delta {delta}）。"));
        self.try_skip(snapshot, delta > 0, "滚轮")
    }

    fn clear_pointer_state(&mut self) {
        self.pointer_inside = false;
        self.pointer_dip_x = None;
        self.overlay_region = OverlayRegion::None;
        self.hovered_button = None;
        self.pressed_button = None;
        self.press_outside_transport = false;
        self.tracking_leave = false;
        self.renderer.set_overlay(OverlayRegion::None);
    }

    fn refresh_hover_state(&mut self, settings: &AppSettings, bar: &BarWindow) {
        if !self.pointer_inside || !self.visible || !settings.LyricsMouseControlEnabled {
            self.overlay_region = OverlayRegion::None;
            self.hovered_button = None;
            self.renderer.set_overlay(OverlayRegion::None);
            return;
        }

        let Some(x_dip) = self.pointer_dip_x else {
            self.overlay_region = OverlayRegion::None;
            self.hovered_button = None;
            self.renderer.set_overlay(OverlayRegion::None);
            return;
        };

        let cover_size = geometry::cover_size(bar.height_dip());
        let info_part_w = layout::resolve_info_part_width_dip(
            settings.LyricsCoverArtEnabled,
            cover_size,
            COVER_GAP_DIP,
            self.applied_info_width_dip,
            TRACK_INFO_GAP_DIP,
        );

        let region = if info_part_w <= 0.0 || !info_part_w.is_finite() {
            OverlayRegion::Lyrics
        } else if (x_dip - LAYOUT_PADDING_INLINE_DIP) <= info_part_w {
            OverlayRegion::Info
        } else {
            OverlayRegion::Lyrics
        };

        self.overlay_region = region;
        self.renderer.set_overlay(region);

        if region == OverlayRegion::Lyrics {
            let pane_left = LAYOUT_PADDING_INLINE_DIP + info_part_w;
            let pane_width = (bar.width_dip() - pane_left - LAYOUT_PADDING_INLINE_DIP).max(0.0);
            let (c_left, c_right) = layout::transport_cluster_x_range(pane_left, pane_width);
            if x_dip >= c_left && x_dip <= c_right {
                let idx = ((x_dip - c_left) / TRANSPORT_BUTTON_SIZE_DIP).floor() as i32;
                self.hovered_button = match idx {
                    0 => Some(TransportButton::Previous),
                    1 => Some(TransportButton::PlayPause),
                    2 => Some(TransportButton::Next),
                    _ => None,
                };
            } else {
                self.hovered_button = None;
            }
        } else {
            self.hovered_button = None;
        }
    }

    fn is_over_transport_cluster(&self, bar: &BarWindow, settings: &AppSettings) -> bool {
        if self.overlay_region != OverlayRegion::Lyrics {
            return false;
        }
        let Some(x_dip) = self.pointer_dip_x else {
            return false;
        };
        let cover_size = geometry::cover_size(bar.height_dip());
        let info_part_w = layout::resolve_info_part_width_dip(
            settings.LyricsCoverArtEnabled,
            cover_size,
            COVER_GAP_DIP,
            self.applied_info_width_dip,
            TRACK_INFO_GAP_DIP,
        );
        let pane_left = LAYOUT_PADDING_INLINE_DIP + info_part_w;
        let pane_width = (bar.width_dip() - pane_left - LAYOUT_PADDING_INLINE_DIP).max(0.0);
        let (c_left, c_right) = layout::transport_cluster_x_range(pane_left, pane_width);
        x_dip >= c_left && x_dip <= c_right
    }

    fn button_enabled(&self, snapshot: &MediaSnapshot, btn: TransportButton) -> bool {
        match btn {
            TransportButton::Previous => snapshot.can_skip_previous,
            TransportButton::PlayPause => snapshot.can_play_pause,
            TransportButton::Next => snapshot.can_skip_next,
        }
    }

    fn try_begin_transport(&mut self, source: &str) -> bool {
        if !self.visible {
            return false;
        }
        if !settings_store::current().LyricsMouseControlEnabled {
            log::info(
                log::category::TRANSPORT,
                format!("忽略{source}控制请求：设置里的「鼠标操作」已关闭。"),
            );
            return false;
        }
        let now = Instant::now();
        if let Some(last) = self.last_skip_at {
            if now.duration_since(last) < SKIP_COOLDOWN {
                return false;
            }
        }
        self.last_skip_at = Some(now);
        true
    }

    fn try_skip(
        &mut self,
        snapshot: &MediaSnapshot,
        previous: bool,
        source: &str,
    ) -> Option<TransportCommand> {
        if !self.try_begin_transport(source) {
            return None;
        }
        let allowed = if previous {
            snapshot.can_skip_previous
        } else {
            snapshot.can_skip_next
        };
        if !allowed {
            log::info(
                log::category::TRANSPORT,
                format!("忽略{source}切歌请求：当前播放器未提供该控制。"),
            );
            return None;
        }
        Some(if previous {
            TransportCommand::SkipPrevious
        } else {
            TransportCommand::SkipNext
        })
    }

    fn try_transport_for_button(
        &mut self,
        snapshot: &MediaSnapshot,
        btn: TransportButton,
    ) -> Option<TransportCommand> {
        match btn {
            TransportButton::Previous => self.try_skip(snapshot, true, "按钮"),
            TransportButton::Next => self.try_skip(snapshot, false, "按钮"),
            TransportButton::PlayPause => {
                if !self.try_begin_transport("按钮") {
                    return None;
                }
                if !snapshot.can_play_pause {
                    log::info(
                        log::category::TRANSPORT,
                        "忽略按钮播放/暂停请求：当前播放器未提供该控制。",
                    );
                    return None;
                }
                Some(TransportCommand::TogglePlayPause)
            }
        }
    }

    fn request_open_player(&self, snapshot: &MediaSnapshot) {
        if snapshot.source_id.trim().is_empty() {
            log::info(
                log::category::TRANSPORT,
                "单击歌词栏：没有正在播放的会话，不打开任何东西。",
            );
            return;
        }
        let source_id = snapshot.source_id.clone();
        let source_name = snapshot.source_name.clone();
        log::info(
            log::category::TRANSPORT,
            format!("单击歌词栏，尝试打开播放器（{source_name}，{source_id}）。"),
        );
        std::thread::Builder::new()
            .name("activate-player".to_string())
            .spawn(move || {
                if !activate::try_activate(&source_id) {
                    log::info(
                        log::category::TRANSPORT,
                        "单击歌词栏：没能把播放器叫到前台（托盘菜单和按钮不受影响）。",
                    );
                }
            })
            .ok();
    }

    /// 一帧：投影 → 下发外观/封面/曲目信息/歌词帧 → 推进动画 → 量宽重排 → 渲染提交 → 点击穿透与定时器启停。
    pub fn tick(&mut self, bar: &mut BarWindow, snapshot: &MediaSnapshot) {
        let settings = settings_store::current();
        self.last_refreshed = snapshot.clone();

        let now_sys = SystemTime::now();
        let frame = presentation::project(snapshot, &settings, now_sys, Some(&mut self.line_cursor));

        let now = Instant::now();
        let dt = self
            .last_tick
            .map_or(0.0, |last| now.duration_since(last).as_secs_f64() * 1000.0);
        self.last_tick = Some(now);

        let cover_size = geometry::cover_size(bar.height_dip());
        self.renderer.apply_style(&style::build(&settings, cover_size));

        let (info_title, info_artist) = presentation::resolve_track_info_lines(snapshot);
        let info_width = self.track_info_width(&settings, &info_title, &info_artist);
        self.applied_info_width_dip = info_width;
        self.renderer
            .set_track_info(&info_title, &info_artist, info_width);
        self.renderer.set_cover_image(
            snapshot.cover.clone(),
            &snapshot.title,
            &style::cover_fallback_color(&snapshot.title),
        );

        let became_visible = frame.is_visible && !self.visible;
        if frame.is_visible != self.visible {
            self.visible = frame.is_visible;
            dock::set_visible(bar.hwnd(), self.visible);
            log::info(
                log::category::LYRICS,
                if self.visible {
                    format!(
                        "歌词栏显示: 「{}」（行下标 {}）",
                        frame.current, frame.current_line_index
                    )
                } else {
                    "歌词栏隐藏（没有可呈现的歌词行）。".to_string()
                },
            );
        }

        // 切 WS_EX_TRANSPARENT 同一帧清掉指针状态，防止下次恢复鼠标控制时用陈旧悬停态弹出按钮。
        let interactive = settings.LyricsMouseControlEnabled && self.visible;
        if self.applied_interactive != Some(interactive) {
            self.applied_interactive = Some(interactive);
            bar.set_mouse_control(interactive);
            if !interactive {
                self.clear_pointer_state();
            }
        }

        if frame.is_visible {
            if frame != self.last_frame || became_visible {
                self.renderer.present(&frame, true);
            }
        } else if self.last_frame.is_visible {
            self.renderer.present(&frame, false);
        }
        self.last_frame = frame.clone();

        self.log_line_change(snapshot, &frame, now_sys);
        self.log_scan_regression(snapshot, &frame, now_sys);

        self.renderer.step(dt);

        if frame.is_visible {
            let content_width = self.content_width(&settings, &frame, cover_size, info_width);
            let metrics = bar.relayout(content_width);
            let duration = presentation::resolve_duration(snapshot);
            let progress = if settings.LyricsProgressBarEnabled && duration > 0.0 {
                let pos = snapshot.extrapolated_position(now_sys);
                Some((pos / duration).clamp(0.0, 1.0))
            } else {
                None
            };

            let show_transport =
                interactive && self.pointer_inside && self.overlay_region == OverlayRegion::Lyrics;
            let show_info_hint =
                interactive && self.pointer_inside && self.overlay_region == OverlayRegion::Info;
            let overlay_ui = (show_transport || show_info_hint).then_some(OverlayUi {
                show_transport,
                show_info_hint,
                is_playing: snapshot.is_playing,
                can_previous: snapshot.can_skip_previous,
                can_play_pause: snapshot.can_play_pause,
                can_next: snapshot.can_skip_next,
                hovered: self.hovered_button,
                pressed: self.pressed_button,
                bar_height_dip: metrics.height_dip,
            });

            match self.renderer.render_with_overlay(
                metrics.width_dip,
                metrics.height_dip,
                metrics.pixels_per_dip,
                progress,
                None,
                overlay_ui,
            ) {
                Ok(output) => {
                    if let Err(error) =
                        bar.commit(self.renderer.main_dib(), output.width_px, output.height_px)
                    {
                        log::error(
                            log::category::TASKBAR,
                            format!("提交歌词栏画面失败: {error}"),
                        );
                    }
                }
                Err(error) => {
                    log::error(log::category::LYRICS, format!("渲染歌词栏画面失败: {error}"));
                }
            }
        }

        self.update_timer_policy(bar, &settings, snapshot, &frame);
    }

    fn update_timer_policy(
        &mut self,
        bar: &BarWindow,
        settings: &AppSettings,
        snapshot: &MediaSnapshot,
        frame: &Frame,
    ) {
        let loaded_lines = snapshot
            .lyrics
            .as_ref()
            .map_or(0, |r| r.document.lines.len());
        let should_run = presentation::should_run_timer(
            frame.is_visible,
            snapshot.is_playing,
            settings.LyricsEnabled,
            snapshot.is_connected,
            loaded_lines,
            self.renderer.is_animating(),
        );

        let interval = frame_interval_ms(settings.LyricsFrameRate);
        if should_run {
            if !self.timer_running || interval != self.applied_interval_ms {
                self.applied_interval_ms = interval;
                self.timer_running = true;
                bar.start_frame_timer(interval);
            }
        } else if self.timer_running {
            self.timer_running = false;
            bar.stop_frame_timer();
        }
    }

    fn log_line_change(&mut self, snapshot: &MediaSnapshot, frame: &Frame, now: SystemTime) {
        let track_key = snapshot.track_key();
        if track_key != self.last_logged_track_key {
            self.last_logged_track_key = track_key;
            self.last_logged_line_index = i32::MIN;
        }

        let index = frame.current_line_index;
        if index < 0 || index == self.last_logged_line_index {
            return;
        }
        self.last_logged_line_index = index;

        let pos = snapshot.extrapolated_position(now);
        let preview = if frame.current.chars().count() > 40 {
            let truncated: String = frame.current.chars().take(40).collect();
            format!("{truncated}…")
        } else {
            frame.current.clone()
        };

        let lyrics_desc = match &snapshot.lyrics {
            None => "未取到".to_string(),
            Some(l) => format!(
                "{}/{}/{}（分 {}）",
                l.source,
                l.document.source_format,
                l.document.sync_type.name(),
                l.match_score
            ),
        };
        let words_desc = match &snapshot.lyrics {
            Some(l) if (index as usize) < l.document.lines.len() => {
                let line = &l.document.lines[index as usize];
                let chars: usize = line.words.iter().map(|w| w.text.chars().count()).sum();
                format!("逐字 {} 段/{} 字", line.words.len(), chars)
            }
            _ => "逐字 ? 段".to_string(),
        };

        log::info(
            log::category::LYRICS,
            format!(
                "行切换: 第 {} 行「{}」（播放位置 {:.2} 秒，来源 {}，歌词 {}，本行 {}）",
                index + 1,
                preview,
                pos,
                snapshot.source_name,
                lyrics_desc,
                words_desc
            ),
        );
    }

    fn log_scan_regression(&mut self, snapshot: &MediaSnapshot, frame: &Frame, now: SystemTime) {
        let Some(value) = frame.word_scan_progress else {
            self.last_scan_progress = None;
            self.scan_regression_logged = false;
            return;
        };
        let index = frame.current_line_index;
        if index < 0 {
            self.last_scan_progress = None;
            self.scan_regression_logged = false;
            return;
        }

        if index != self.last_scan_line_index {
            self.last_scan_line_index = index;
            self.last_scan_progress = Some(value);
            self.scan_regression_logged = false;
            return;
        }

        if !self.scan_regression_logged {
            if let Some(prev) = self.last_scan_progress {
                if value < prev - SCAN_REGRESSION_TOLERANCE {
                    self.scan_regression_logged = true;
                    let pos = snapshot.extrapolated_position(now);
                    log::warn(
                        log::category::LYRICS,
                        format!(
                            "擦亮倒退: 行下标 {index}，进度 {prev:.3} → {value:.3}（播放位置 {pos:.2} 秒）。同一行内进度不该回退，说明画面上的扫描头会跳回开头。"
                        ),
                    );
                }
            }
        }
        self.last_scan_progress = Some(value);
    }

    /// 自动栏宽的内容宽（DIP），与 C# 版 `MeasureBarWidthDip` 同源。
    fn content_width(
        &mut self,
        settings: &AppSettings,
        frame: &Frame,
        cover_size_dip: f64,
        info_width_dip: f64,
    ) -> f64 {
        if settings.LyricsFixedWidthEnabled {
            return settings.LyricsFixedWidthDip as f64;
        }

        let family = style::font_family(settings);
        let primary = self.measure(settings, &frame.current, settings.LyricsFontSize, &family);
        let secondary_text = if frame.next.is_empty() {
            &frame.current_translation
        } else {
            &frame.next
        };
        let secondary = self.measure(settings, secondary_text, settings.LyricsFontSize, &family);

        let cover_footprint = if settings.LyricsCoverArtEnabled {
            cover_size_dip + COVER_GAP_DIP
        } else {
            0.0
        };
        let info_footprint = if info_width_dip > 0.0 {
            info_width_dip + TRACK_INFO_GAP_DIP
        } else {
            0.0
        };

        primary.max(secondary) + WEB_LYRICS_HORIZONTAL_INSET_DIP + cover_footprint + info_footprint
    }

    /// 曲目信息块的宽度（DIP），与 C# 版 `ResolveTrackInfoWidthDip` 同源；0 表示收起。
    fn track_info_width(&mut self, settings: &AppSettings, title: &str, artist: &str) -> f64 {
        if !settings.LyricsTrackInfoBlockEnabled || (title.is_empty() && artist.is_empty()) {
            return 0.0;
        }

        if settings.LyricsTrackInfoWidthDip > 0.0 {
            return settings.LyricsTrackInfoWidthDip;
        }

        let scale = settings.LyricsTrackInfoFontScalePercent / 100.0;
        let family = style::track_info_font_family(settings);
        let artist_size = (settings.LyricsFontSize * 0.92).max(9.0) * scale;
        let title_width = self.measure(settings, title, settings.LyricsFontSize * scale, &family);
        let artist_width = self.measure(settings, artist, artist_size, &family);

        title_width
            .max(artist_width)
            .min(TRACK_INFO_AUTO_MAXIMUM_DIP)
    }

    fn measure(&mut self, settings: &AppSettings, text: &str, font_size: f64, family: &str) -> f64 {
        if text.is_empty() {
            return 0.0;
        }

        let mut width = self
            .renderer
            .measure_text_width_with(text, family, font_size, false, false);
        let percent = settings.LyricsCharacterSpacingPercent as f64;
        if percent > 0.0 {
            width += text.chars().count() as f64 * font_size * percent / 100.0;
        }
        width
    }
}

fn has_visible_change(next: &MediaSnapshot, prev: &MediaSnapshot) -> bool {
    let same_lyrics = match (&next.lyrics, &prev.lyrics) {
        (None, None) => true,
        (Some(a), Some(b)) => Arc::ptr_eq(a, b),
        _ => false,
    };
    let same_cover = match (&next.cover, &prev.cover) {
        (None, None) => true,
        (Some(a), Some(b)) => Arc::ptr_eq(a, b),
        _ => false,
    };

    next.is_connected != prev.is_connected
        || next.is_playing != prev.is_playing
        || next.lyrics_lookup_completed != prev.lyrics_lookup_completed
        || !same_lyrics
        || !same_cover
        || (next.position - prev.position).abs() > POSITION_EPSILON_SECONDS
        || next.title != prev.title
        || next.artist != prev.artist
        || next.source_id != prev.source_id
        || next.can_skip_next != prev.can_skip_next
        || next.can_skip_previous != prev.can_skip_previous
        || next.can_play_pause != prev.can_play_pause
}

/// 帧率档位 → 帧定时器间隔（毫秒），与 C# 版 `LyricsFrameRatePolicy` 同源。
pub fn frame_interval_ms(level: LyricsFrameRate) -> u32 {
    let fps = match level {
        LyricsFrameRate::Eco => 12.0,
        LyricsFrameRate::Smooth => 30.0,
        LyricsFrameRate::HighRefresh => 60.0,
        LyricsFrameRate::Max => display_refresh_hz(),
        _ => 20.0,
    };

    (1000.0 / fps).round().max(1.0) as u32
}

fn display_refresh_hz() -> f64 {
    let mut mode: DEVMODEW = unsafe { std::mem::zeroed() };
    mode.dmSize = std::mem::size_of::<DEVMODEW>() as u16;
    let ok = unsafe { EnumDisplaySettingsW(PCWSTR::null(), ENUM_CURRENT_SETTINGS, &mut mode) };

    let hz = mode.dmDisplayFrequency as f64;
    if ok.as_bool() && hz >= 24.0 {
        hz
    } else {
        60.0
    }
}
