//! 任务栏停靠：找到 Explorer 任务栏、把顶层窗口变成它的子窗口、摆放几何。
//! 依赖 Explorer 的内部窗口类名与父子关系（非公开接口），因此顺序是契约。

use windows::core::BOOL;
use windows::Win32::Foundation::{HWND, LPARAM, RECT};
use windows::Win32::Graphics::Gdi::{
    EnumDisplaySettingsW, GetMonitorInfoW, MonitorFromWindow, DEVMODEW, ENUM_CURRENT_SETTINGS,
    HMONITOR, MONITORINFO, MONITORINFOEXW, MONITOR_FROM_FLAGS,
};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::WindowsAndMessaging::{
    EnumThreadWindows, EnumWindows, FindWindowW, GetClassNameW, GetWindowLongPtrW,
    GetWindowRect, GetWindowThreadProcessId, IsWindow, SetParent, SetWindowLongPtrW,
    SetWindowPos, GWL_STYLE, SWP_HIDEWINDOW, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER,
    SWP_SHOWWINDOW, WS_CHILD, WS_POPUP,
};

use crate::util::{wide_to_string, WideStr};

const PRIMARY_TASKBAR_CLASS: &str = "Shell_TrayWnd";
const SECONDARY_TASKBAR_CLASS: &str = "Shell_SecondaryTrayWnd";

/// 一块可停靠的任务栏。
#[derive(Clone, Debug)]
pub struct TaskbarTarget {
    pub handle: HWND,
    pub monitor_device_id: String,
    pub is_primary: bool,
    /// 物理像素。
    pub width: i32,
    /// 物理像素。
    pub height: i32,
    pub dpi_scale: f64,
}

impl TaskbarTarget {
    /// 竖向任务栏（停靠在屏幕左右侧）——本项目只支持横向。
    pub fn is_vertical(&self) -> bool {
        self.height > self.width
    }

    pub fn dpi_scale(&self) -> f64 {
        self.dpi_scale
    }

    pub fn display_name(&self) -> String {
        format!(
            "{} · {} · {}×{}{}",
            if self.is_primary {
                "主显示器"
            } else {
                "副显示器"
            },
            self.monitor_device_id,
            self.width,
            self.height,
            if self.is_vertical() {
                "（竖向，暂不支持）"
            } else {
                ""
            }
        )
    }
}

struct EnumContext {
    primary: HWND,
    class: String,
    found: Vec<HWND>,
}

unsafe extern "system" fn collect_secondary(hwnd: HWND, lparam: LPARAM) -> BOOL {
    let context = &mut *(lparam.0 as *mut EnumContext);
    if hwnd != context.primary && class_name_of(hwnd) == context.class {
        context.found.push(hwnd);
    }
    BOOL(1)
}

unsafe fn class_name_of(hwnd: HWND) -> String {
    let mut buffer = [0u16; 256];
    let written = GetClassNameW(hwnd, &mut buffer);
    if written <= 0 {
        return String::new();
    }
    wide_to_string(&buffer[..written as usize])
}

/// 枚举所有可停靠的任务栏：先主任务栏，再按"主任务栏线程 → 全部窗口"找副任务栏。
pub fn enumerate_taskbars() -> Vec<TaskbarTarget> {
    let mut result = Vec::new();
    let primary_class = WideStr::new(PRIMARY_TASKBAR_CLASS);
    let primary = unsafe { FindWindowW(primary_class.as_pcwstr(), None) }
        .unwrap_or(HWND(std::ptr::null_mut()));

    if !primary.is_invalid() {
        if let Some(target) = describe(primary, true) {
            result.push(target);
        }
    }

    let mut context = EnumContext {
        primary,
        class: SECONDARY_TASKBAR_CLASS.to_string(),
        found: Vec::new(),
    };
    let lparam = LPARAM(&mut context as *mut EnumContext as isize);
    unsafe {
        if !primary.is_invalid() {
            let thread_id = GetWindowThreadProcessId(primary, None);
            let _ = EnumThreadWindows(thread_id, Some(collect_secondary), lparam);
        }
        let _ = EnumWindows(Some(collect_secondary), lparam);
    }

    let mut seen: Vec<HWND> = Vec::new();
    for hwnd in context.found {
        if seen.contains(&hwnd) {
            continue;
        }
        seen.push(hwnd);
        if let Some(target) = describe(hwnd, false) {
            result.push(target);
        }
    }

    result
}

fn describe(hwnd: HWND, is_primary: bool) -> Option<TaskbarTarget> {
    let rect = taskbar_rect(hwnd)?;
    Some(TaskbarTarget {
        handle: hwnd,
        monitor_device_id: monitor_device_id_of(hwnd),
        is_primary,
        width: rect.right - rect.left,
        height: rect.bottom - rect.top,
        dpi_scale: dpi_scale(hwnd),
    })
}

/// 任务栏的物理像素矩形。
pub fn taskbar_rect(handle: HWND) -> Option<RECT> {
    if handle.is_invalid() {
        return None;
    }
    let mut rect = RECT::default();
    unsafe { GetWindowRect(handle, &mut rect) }.ok()?;
    Some(rect)
}

/// 任务栏所在显示器的 DPI 缩放；句柄无效时返回 1。
pub fn dpi_scale(handle: HWND) -> f64 {
    if handle.is_invalid() {
        return 1.0;
    }
    let dpi = unsafe { GetDpiForWindow(handle) };
    if dpi == 0 {
        1.0
    } else {
        dpi as f64 / 96.0
    }
}

/// 把顶层窗口变成任务栏的子窗口。必须先换 `WS_CHILD` 再 `SetParent`：
/// 顺序反了会得到一个带标题栏的顶层窗口。
pub fn dock(window: HWND, taskbar: HWND) {
    if window.is_invalid() || taskbar.is_invalid() {
        return;
    }
    unsafe {
        let style = GetWindowLongPtrW(window, GWL_STYLE) as u32;
        let style = (style & !WS_POPUP.0) | WS_CHILD.0;
        SetWindowLongPtrW(window, GWL_STYLE, style as isize);
        let _ = SetParent(window, Some(taskbar));
    }
}

/// 解除停靠：先隐藏并摘掉父窗口，再恢复顶层窗口样式。
pub fn undock(window: HWND) {
    if window.is_invalid() {
        return;
    }
    unsafe {
        let _ = SetWindowPos(
            window,
            None,
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_HIDEWINDOW,
        );
        let _ = SetParent(window, None);
        let style = GetWindowLongPtrW(window, GWL_STYLE) as u32;
        let style = (style & !WS_CHILD.0) | WS_POPUP.0;
        SetWindowLongPtrW(window, GWL_STYLE, style as isize);
    }
}

/// 把已停靠窗口放到任务栏客户区中的指定位置与尺寸（物理像素，相对父窗口客户区），不改变 Z 序、不抢焦点。
pub fn set_position(window: HWND, x: i32, y: i32, width: i32, height: i32) {
    if window.is_invalid() {
        return;
    }
    unsafe {
        let _ = SetWindowPos(
            window,
            None,
            x,
            y,
            width.max(1),
            height.max(1),
            SWP_NOZORDER | SWP_NOACTIVATE,
        );
    }
}

/// 显示或隐藏已停靠窗口，不改变几何与 Z 序。
pub fn set_visible(window: HWND, visible: bool) {
    if window.is_invalid() {
        return;
    }
    let flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE;
    let flags = if visible {
        flags | SWP_SHOWWINDOW
    } else {
        flags | SWP_HIDEWINDOW
    };
    unsafe {
        let _ = SetWindowPos(window, None, 0, 0, 0, 0, flags);
    }
}

fn monitor_device_id_of(hwnd: HWND) -> String {
    let monitor: HMONITOR = unsafe { MonitorFromWindow(hwnd, MONITOR_FROM_FLAGS(2)) };
    if monitor.0.is_null() {
        return "unknown".to_string();
    }

    let mut info = MONITORINFOEXW::default();
    info.monitorInfo.cbSize = std::mem::size_of::<MONITORINFOEXW>() as u32;
    let ok = unsafe { GetMonitorInfoW(monitor, &mut info.monitorInfo as *mut MONITORINFO) };
    if ok.as_bool() {
        wide_to_string(&info.szDevice)
    } else {
        "unknown".to_string()
    }
}

/// 仅描述已知任务栏句柄的最新尺寸与 DPI（不触发 `EnumWindows` 全系统枚举）。
pub fn describe_taskbar(handle: HWND, is_primary: bool) -> Option<TaskbarTarget> {
    if !is_window_alive(handle) {
        return None;
    }
    let rect = taskbar_rect(handle)?;
    Some(TaskbarTarget {
        handle,
        monitor_device_id: monitor_device_id_of(handle),
        is_primary,
        width: (rect.right - rect.left).max(0),
        height: (rect.bottom - rect.top).max(0),
        dpi_scale: dpi_scale(handle),
    })
}

/// 判断句柄是否仍然有效（用于 2 秒任务栏存活巡检）。
pub fn is_window_alive(window: HWND) -> bool {
    !window.is_invalid() && unsafe { IsWindow(Some(window)) }.as_bool()
}

/// 查询当前主显示器的刷新率（Hz），查不到时兜底 60。
pub fn current_display_hz() -> u32 {
    let mut dm = DEVMODEW {
        dmSize: std::mem::size_of::<DEVMODEW>() as u16,
        ..Default::default()
    };
    let ok = unsafe { EnumDisplaySettingsW(None, ENUM_CURRENT_SETTINGS, &mut dm) };
    if ok.as_bool() && dm.dmDisplayFrequency > 1 {
        dm.dmDisplayFrequency
    } else {
        60
    }
}
