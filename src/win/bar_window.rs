//! 歌词栏窗口：创建、停靠、几何、消息分发。
//! 创建顺序是契约（交接文档 §6.1）：先 `WS_POPUP` 建窗 → 换 `WS_CHILD` → `SetParent` → 停靠成功后才显示。

use windows::Win32::Foundation::{
    COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, POINT, SIZE, WPARAM,
};
use windows::Win32::Graphics::Gdi::{
    ValidateRect, AC_SRC_ALPHA, AC_SRC_OVER, BLENDFUNCTION,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, GetWindowLongPtrW, KillTimer,
    RegisterClassExW, SetTimer, SetWindowLongPtrW, SetWindowPos, ShowWindow, UpdateLayeredWindow,
    CS_HREDRAW, CS_VREDRAW, GWL_EXSTYLE, SWP_NOACTIVATE, SWP_NOZORDER, SW_SHOWNOACTIVATE,
    ULW_ALPHA, WNDCLASSEXW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_POPUP,
};

use super::dock::{self, TaskbarTarget};
use crate::config::store as settings_store;
use crate::log;
use crate::render::d2d::PlainDib;
use crate::render::geometry;
use crate::util::WideStr;

const CLASS_NAME: &str = "LyricsBarTaskbarWindow";
/// `--no-dock` 时使用的普通顶层窗口尺寸与位置（物理像素）。
const NO_DOCK_LEFT_PX: i32 = 100;
const NO_DOCK_TOP_PX: i32 = 100;
const NO_DOCK_WIDTH_PX: i32 = 900;
const NO_DOCK_HEIGHT_PX: i32 = 64;
/// 帧定时器的 ID；只有它会触发重绘。
pub const FRAME_TIMER_ID: usize = 1;
/// 任务栏存活与 DPI 自检定时器（2 秒）。
pub const WATCHDOG_TIMER_ID: usize = 2;
/// 闲置工作集裁剪定时器（30 秒）。
pub const TRIMMER_TIMER_ID: usize = 3;

const WATCHDOG_INTERVAL_MS: u32 = 2000;

/// 渲染要用的尺寸：整条栏的 DIP 尺寸与每 DIP 的物理像素数。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BarMetrics {
    pub width_dip: f64,
    pub height_dip: f64,
    pub pixels_per_dip: f64,
}

pub struct BarWindow {
    hwnd: HWND,
    target: Option<TaskbarTarget>,
    applied_geometry: Option<(i32, i32, i32, i32)>,
}

impl BarWindow {
    /// 创建歌词栏窗口。`target` 为 `None` 时走 `--no-dock`：不 `SetParent`，以 900×64 普通顶层窗口运行。
    pub fn create(target: Option<TaskbarTarget>) -> windows::core::Result<Self> {
        register_class()?;

        let class = WideStr::new(CLASS_NAME);
        let module = unsafe { GetModuleHandleW(None)? };
        let instance = HINSTANCE(module.0);
        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_LAYERED,
                class.as_pcwstr(),
                windows::core::PCWSTR::null(),
                WS_POPUP,
                0,
                0,
                1,
                1,
                None,
                None,
                Some(instance),
                None,
            )
        }?;

        let mut window = Self {
            hwnd,
            target,
            applied_geometry: None,
        };
        match &window.target {
            Some(target) => {
                dock::dock(window.hwnd, target.handle);
                log::info(
                    log::category::TASKBAR,
                    format!(
                        "已停靠到任务栏 {}（{}×{}）",
                        target.monitor_device_id, target.width, target.height
                    ),
                );
                window.relayout(0.0);
            }
            None => {
                log::info(
                    log::category::TASKBAR,
                    "--no-dock：以普通顶层窗口运行，不停靠到任务栏。",
                );
                unsafe {
                    let _ = SetWindowPos(
                        window.hwnd,
                        None,
                        NO_DOCK_LEFT_PX,
                        NO_DOCK_TOP_PX,
                        NO_DOCK_WIDTH_PX,
                        NO_DOCK_HEIGHT_PX,
                        SWP_NOZORDER | SWP_NOACTIVATE,
                    );
                }
            }
        }

        // 停靠成功之后才显示：先隐藏再显示等价于 C# 版 Opacity 0 → 1 的防闪一帧。
        unsafe { let _ = ShowWindow(window.hwnd, SW_SHOWNOACTIVATE); };
        Ok(window)
    }

    pub fn hwnd(&self) -> HWND {
        self.hwnd
    }

    pub fn taskbar(&self) -> Option<&TaskbarTarget> {
        self.target.as_ref()
    }

    pub fn update_target_metrics(&mut self, fresh: TaskbarTarget) -> bool {
        let Some(cur) = self.target.as_mut() else {
            return false;
        };
        if cur.handle != fresh.handle {
            return false;
        }
        let changed = cur.width != fresh.width
            || cur.height != fresh.height
            || (cur.dpi_scale - fresh.dpi_scale).abs() > 0.01;
        if changed {
            *cur = fresh;
            self.applied_geometry = None;
        }
        changed
    }

    /// 重新停靠：窗口先解挂再挂到新的任务栏上。
    pub fn redock(&mut self, target: Option<TaskbarTarget>) {
        dock::undock(self.hwnd);
        self.target = target;
        self.applied_geometry = None;
        match &self.target {
            Some(target) => {
                dock::dock(self.hwnd, target.handle);
                log::info(
                    log::category::TASKBAR,
                    format!(
                        "已停靠到任务栏 {}（{}×{}）",
                        target.monitor_device_id, target.width, target.height
                    ),
                );
                self.relayout(0.0);
            }
            None => unsafe {
                let _ = SetWindowPos(
                    self.hwnd,
                    None,
                    NO_DOCK_LEFT_PX,
                    NO_DOCK_TOP_PX,
                    NO_DOCK_WIDTH_PX,
                    NO_DOCK_HEIGHT_PX,
                    SWP_NOZORDER | SWP_NOACTIVATE,
                );
            },
        }
        unsafe { let _ = ShowWindow(self.hwnd, SW_SHOWNOACTIVATE); };
    }

    /// 每 DIP 的物理像素数：停靠时取任务栏的缩放，`--no-dock` 时取窗口自己的。
    pub fn pixels_per_dip(&self) -> f64 {
        match &self.target {
            Some(target) => target.dpi_scale,
            None => dock::dpi_scale(self.hwnd),
        }
    }

    /// 栏高（DIP）：跟随任务栏高度，不看死设置 `LyricsBarHeight`。封面边长跟着它走，量宽之前就要用。
    pub fn height_dip(&self) -> f64 {
        match &self.target {
            Some(target) => geometry::height_dip(target.height, target.dpi_scale),
            None => NO_DOCK_HEIGHT_PX as f64 / self.pixels_per_dip(),
        }
    }

    pub fn width_dip(&self) -> f64 {
        let dpi = self.pixels_per_dip().max(1.0);
        match self.applied_geometry {
            Some((_, _, w_px, _)) => w_px as f64 / dpi,
            None => match &self.target {
                Some(_) => 0.0,
                None => NO_DOCK_WIDTH_PX as f64 / dpi,
            },
        }
    }

    /// 按当前设置与内容宽度重算几何并提交（物理像素，相对任务栏客户区），返回渲染要用的尺寸。
    /// 几何没变时既不 `SetWindowPos` 也不写日志——这条路径每帧都会走。
    pub fn relayout(&mut self, content_width_dip: f64) -> BarMetrics {
        let settings = settings_store::current();
        let dpi = self.pixels_per_dip();
        let height_dip = self.height_dip();
        let width_dip = geometry::bar_width_dip(&settings, content_width_dip);
        let width_px = (width_dip * dpi).round().max(1.0) as i32;
        let height_px = (height_dip * dpi).round().max(1.0) as i32;

        let (left, top) = match &self.target {
            Some(target) => (
                geometry::dock_left(
                    settings.LyricsBarAlignment,
                    settings.TaskbarOffsetDip,
                    dpi,
                    target.width,
                    width_px,
                ),
                0,
            ),
            None => (NO_DOCK_LEFT_PX, NO_DOCK_TOP_PX),
        };

        let next = (left, top, width_px, height_px);
        if self.applied_geometry != Some(next) {
            self.applied_geometry = Some(next);
            dock::set_position(self.hwnd, left, top, width_px, height_px);
            log::info(
                log::category::TASKBAR,
                format!(
                    "歌词栏位置: {}，左边界 {}px，宽度 {}px",
                    settings.LyricsBarAlignment.name(),
                    left,
                    width_px
                ),
            );
        }

        BarMetrics {
            width_dip,
            height_dip,
            pixels_per_dip: dpi,
        }
    }

    /// 把渲染器的主 DIB 交给 `UpdateLayeredWindow(ULW_ALPHA)`：整窗按预乘 alpha 提交，不经过 `WM_PAINT`。
    pub fn commit(
        &self,
        dib: &PlainDib,
        width_px: u32,
        height_px: u32,
    ) -> windows::core::Result<()> {
        let size = SIZE {
            cx: width_px as i32,
            cy: height_px as i32,
        };
        let origin = POINT::default();
        let blend = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            BlendFlags: 0,
            SourceConstantAlpha: 255,
            AlphaFormat: AC_SRC_ALPHA as u8,
        };

        unsafe {
            UpdateLayeredWindow(
                self.hwnd,
                None,
                None,
                Some(&size),
                Some(dib.hdc()),
                Some(&origin),
                COLORREF(0),
                Some(&blend),
                ULW_ALPHA,
            )
        }
    }

    /// 启动帧定时器；间隔来自设置里的帧率档位。
    pub fn start_frame_timer(&self, interval_ms: u32) {
        unsafe { SetTimer(Some(self.hwnd), FRAME_TIMER_ID, interval_ms.max(1), None) };
    }

    pub fn stop_frame_timer(&self) {
        unsafe {
            let _ = KillTimer(Some(self.hwnd), FRAME_TIMER_ID);
        }
    }

    pub fn start_background_timers(&self) {
        unsafe {
            SetTimer(Some(self.hwnd), WATCHDOG_TIMER_ID, WATCHDOG_INTERVAL_MS, None);
            SetTimer(
                Some(self.hwnd),
                TRIMMER_TIMER_ID,
                crate::app::trimmer::SURVEY_INTERVAL_MS,
                None,
            );
        }
    }

    pub fn stop_background_timers(&self) {
        unsafe {
            let _ = KillTimer(Some(self.hwnd), WATCHDOG_TIMER_ID);
            let _ = KillTimer(Some(self.hwnd), TRIMMER_TIMER_ID);
        }
    }

    /// 鼠标操作开关：只切 `WS_EX_TRANSPARENT`，其它 ex-style 保持不变。
    pub fn set_mouse_control(&self, enabled: bool) {
        unsafe {
            let current = GetWindowLongPtrW(self.hwnd, GWL_EXSTYLE) as u32;
            let transparent = windows::Win32::UI::WindowsAndMessaging::WS_EX_TRANSPARENT.0;
            let updated = if enabled {
                current & !transparent
            } else {
                current | transparent
            };
            if updated != current {
                SetWindowLongPtrW(self.hwnd, GWL_EXSTYLE, updated as isize);
            }
        }
    }

    pub fn destroy(&self) {
        self.stop_frame_timer();
        self.stop_background_timers();
        dock::undock(self.hwnd);
        unsafe {
            let _ = DestroyWindow(self.hwnd);
        }
    }
}

fn register_class() -> windows::core::Result<()> {
    let class = WideStr::new(CLASS_NAME);
    let module = unsafe { GetModuleHandleW(None)? };
    let wc = WNDCLASSEXW {
        cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
        style: CS_HREDRAW | CS_VREDRAW,
        lpfnWndProc: Some(bar_wnd_proc),
        hInstance: HINSTANCE(module.0),
        lpszClassName: class.as_pcwstr(),
        ..Default::default()
    };
    unsafe { RegisterClassExW(&wc) };
    Ok(())
}

unsafe extern "system" fn bar_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    // 界面线程异常只记日志、不退出：歌词栏崩掉不该让用户看到一个错误对话框就结束进程。
    // 异常内容由全局 panic hook 记录（它能区分界面线程与后台线程），这里只负责不把展开抛过 FFI 边界。
    let handled = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        crate::app::on_bar_message(hwnd, msg, wparam, lparam)
    }));
    match handled {
        Ok(Some(result)) => result,
        Ok(None) => DefWindowProcW(hwnd, msg, wparam, lparam),
        Err(_) => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

/// 默认的 `WM_PAINT` 处理：分层窗口的正文由 `UpdateLayeredWindow` 提交，这里只需要把区域标成已画。
pub unsafe fn validate_paint(hwnd: HWND) {
    let _ = ValidateRect(Some(hwnd), None);
}
