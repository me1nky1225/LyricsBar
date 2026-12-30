//! 托盘图标与菜单：没有主窗口可承载菜单，托盘是用户唯一的操作入口。
//! 图标与菜单都用原生 `Shell_NotifyIconW` + `TrackPopupMenu`，不引第三方托盘库。

use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::Graphics::Gdi::{CreateBitmap, DeleteObject};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Shell::{
    Shell_NotifyIconW, NOTIFYICONDATAW, NIF_ICON, NIF_MESSAGE, NIF_SHOWTIP, NIF_TIP, NIM_ADD,
    NIM_DELETE,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreateIconFromResourceEx, CreateIconIndirect, CreatePopupMenu, CreateWindowExW,
    DefWindowProcW, DestroyMenu, DestroyWindow, GetCursorPos, HWND_MESSAGE, ICONINFO,
    IDI_APPLICATION, IMAGE_FLAGS, LoadIconW, MENU_ITEM_FLAGS, MF_CHECKED, MF_SEPARATOR,
    MF_STRING, MF_UNCHECKED, PostMessageW, RegisterClassExW, SetForegroundWindow, TrackPopupMenu,
    CS_HREDRAW, CS_VREDRAW, HICON, HMENU, TPM_BOTTOMALIGN, TPM_LEFTALIGN, TPM_RETURNCMD, WM_APP,
    WM_COMMAND, WM_LBUTTONUP, WM_NULL, WM_RBUTTONUP, WNDCLASSEXW, WS_EX_NOACTIVATE,
    WS_EX_TOOLWINDOW, WS_OVERLAPPED,
};

use crate::config::store as settings_store;
use crate::log;
use crate::util::WideStr;

const WM_APP_TRAY: u32 = WM_APP + 1;
const WM_CONTEXTMENU: u32 = 0x007B;

const CLASS_NAME: &str = "LyricsBarTrayWindow";
const ICON_ID: u32 = 1;
const TOOLTIP: &str = "LyricsBar — 任务栏歌词";

/// 托盘菜单命令。菜单顺序固定（见交接文档 §9.2）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrayCommand {
    ToggleLyrics,
    OpenSettings,
    Redock,
    ResetLyricsPosition,
    Rewind,
    Advance,
    OpenLog,
    Exit,
}

impl TrayCommand {
    const ALL: [TrayCommand; 8] = [
        TrayCommand::ToggleLyrics,
        TrayCommand::OpenSettings,
        TrayCommand::Redock,
        TrayCommand::ResetLyricsPosition,
        TrayCommand::Rewind,
        TrayCommand::Advance,
        TrayCommand::OpenLog,
        TrayCommand::Exit,
    ];

    fn id(self) -> usize {
        match self {
            TrayCommand::ToggleLyrics => 1000,
            TrayCommand::OpenSettings => 1001,
            TrayCommand::Redock => 1002,
            TrayCommand::ResetLyricsPosition => 1003,
            TrayCommand::Rewind => 1004,
            TrayCommand::Advance => 1005,
            TrayCommand::OpenLog => 1006,
            TrayCommand::Exit => 1007,
        }
    }

    fn from_id(id: usize) -> Option<Self> {
        Self::ALL.into_iter().find(|command| command.id() == id)
    }
}

pub struct TrayIcon {
    hwnd: HWND,
    icon: HICON,
}

impl TrayIcon {
    pub fn create() -> windows::core::Result<Self> {
        let hwnd = create_message_window()?;
        let icon = load_app_icon();
        let tray = Self { hwnd, icon };
        tray.add_icon()?;
        log::info(log::category::TRAY, "托盘图标已创建。");
        Ok(tray)
    }

    fn add_icon(&self) -> windows::core::Result<()> {
        let mut data = self.notify_data();
        data.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP | NIF_SHOWTIP;
        data.uCallbackMessage = WM_APP_TRAY;
        data.hIcon = self.icon;
        fill_wide(&mut data.szTip, TOOLTIP);
        unsafe { Shell_NotifyIconW(NIM_ADD, &data) }.ok()
    }

    fn notify_data(&self) -> NOTIFYICONDATAW {
        let mut data = NOTIFYICONDATAW::default();
        data.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
        data.hWnd = self.hwnd;
        data.uID = ICON_ID;
        data
    }

    pub fn destroy(&mut self) {
        let data = self.notify_data();
        unsafe {
            let _ = Shell_NotifyIconW(NIM_DELETE, &data);
            let _ = DestroyWindow(self.hwnd);
        }
    }
}

/// 每次右键重建并弹出托盘菜单；菜单在局部作用域建构并销毁，调用前不持有任何全局状态锁或借用，
/// 避免模态菜单循环期间 `WM_TIMER` / `WM_COMMAND` 重入造成自锁或拖死任务栏。
fn show_popup_menu(hwnd: HWND) {
    unsafe {
        let Ok(menu) = CreatePopupMenu() else {
            return;
        };
        if menu.is_invalid() {
            return;
        }

        let enabled = settings_store::current().LyricsEnabled;
        append(menu, "显示歌词", TrayCommand::ToggleLyrics, Some(enabled));
        append_separator(menu);
        append(menu, "设置…", TrayCommand::OpenSettings, None);
        append(menu, "重新停靠到任务栏", TrayCommand::Redock, None);
        append_separator(menu);
        append(
            menu,
            "歌词同步：回到本首歌开头",
            TrayCommand::ResetLyricsPosition,
            None,
        );
        append(menu, "歌词快退 10 秒", TrayCommand::Rewind, None);
        append(menu, "歌词快进 10 秒", TrayCommand::Advance, None);
        append(menu, "打开日志", TrayCommand::OpenLog, None);
        append_separator(menu);
        append(menu, "退出", TrayCommand::Exit, None);

        let mut point = POINT::default();
        if GetCursorPos(&mut point).is_err() {
            let _ = DestroyMenu(menu);
            return;
        }
        let _ = SetForegroundWindow(hwnd);
        let chosen = TrackPopupMenu(
            menu,
            TPM_LEFTALIGN | TPM_BOTTOMALIGN | TPM_RETURNCMD,
            point.x,
            point.y,
            None,
            hwnd,
            None,
        );
        let _ = PostMessageW(Some(hwnd), WM_NULL, WPARAM(0), LPARAM(0));
        let _ = DestroyMenu(menu);

        if let Some(command) = TrayCommand::from_id(chosen.0 as usize) {
            crate::app::on_tray_command(command);
        }
    }
}

fn append(menu: HMENU, text: &str, command: TrayCommand, checked: Option<bool>) {
    let wide = WideStr::new(text);
    let mut flags: MENU_ITEM_FLAGS = MF_STRING;
    match checked {
        Some(true) => flags |= MF_CHECKED,
        Some(false) => flags |= MF_UNCHECKED,
        None => {}
    }
    unsafe {
        let _ = AppendMenuW(menu, flags, command.id(), wide.as_pcwstr());
    }
}

fn append_separator(menu: HMENU) {
    unsafe {
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, windows::core::PCWSTR::null());
    }
}

fn fill_wide(target: &mut [u16], value: &str) {
    let encoded: Vec<u16> = value.encode_utf16().collect();
    let count = encoded.len().min(target.len().saturating_sub(1));
    target[..count].copy_from_slice(&encoded[..count]);
    if count < target.len() {
        target[count] = 0;
    }
}

fn create_message_window() -> windows::core::Result<HWND> {
    let class = WideStr::new(CLASS_NAME);
    let module = unsafe { GetModuleHandleW(None)? };
    let instance = HINSTANCE(module.0);
    let wc = WNDCLASSEXW {
        cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
        style: CS_HREDRAW | CS_VREDRAW,
        lpfnWndProc: Some(tray_wnd_proc),
        hInstance: instance,
        lpszClassName: class.as_pcwstr(),
        ..Default::default()
    };
    unsafe { RegisterClassExW(&wc) };

    unsafe {
        CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            class.as_pcwstr(),
            windows::core::PCWSTR::null(),
            WS_OVERLAPPED,
            0,
            0,
            0,
            0,
            Some(HWND_MESSAGE),
            None,
            Some(instance),
            None,
        )
    }
}

unsafe extern "system" fn tray_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_APP_TRAY => {
            let event = (lparam.0 & 0xFFFF) as u32;
            match event {
                WM_LBUTTONUP => crate::app::on_tray_command(TrayCommand::OpenSettings),
                WM_RBUTTONUP | WM_CONTEXTMENU => show_popup_menu(hwnd),
                _ => {}
            }
            LRESULT(0)
        }
        WM_COMMAND => {
            let id = wparam.0 & 0xFFFF;
            if let Some(command) = TrayCommand::from_id(id) {
                crate::app::on_tray_command(command);
            }
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

const ICON_BYTES: &[u8] = include_bytes!("../../resources/LyricsBar.ico");

/// 嵌入的应用图标：解析 .ico 目录后用 `CreateIconFromResourceEx` 直接从内存建图标，
/// 不依赖磁盘上的文件，也不引入资源编译器。
pub fn load_app_icon() -> HICON {
    if let Some(icon) = icon_from_ico(ICON_BYTES) {
        return icon;
    }
    log::warn(
        log::category::ICON,
        "嵌入的 LyricsBar.ico 无法解析，改用运行时绘制的 32×32 音符图标。",
    );
    create_runtime_note_icon()
        .unwrap_or_else(|| unsafe { LoadIconW(None, IDI_APPLICATION).unwrap_or_default() })
}

/// 运行时 32×32 ARGB 音符图标兜底（`LyricsBar.ico` 不可用时启用）。
fn create_runtime_note_icon() -> Option<HICON> {
    const W: i32 = 32;
    const H: i32 = 32;
    let mut pixels = vec![0u32; (W * H) as usize];

    let set_px = |buf: &mut [u32], x: i32, y: i32, argb: u32| {
        if (0..W).contains(&x) && (0..H).contains(&y) {
            buf[(y * W + x) as usize] = argb;
        }
    };

    for y in 2..30 {
        for x in 2..30 {
            let dx = if x < 8 { 8 - x } else if x > 23 { x - 23 } else { 0 };
            let dy = if y < 8 { 8 - y } else if y > 23 { y - 23 } else { 0 };
            if dx * dx + dy * dy <= 36 {
                set_px(&mut pixels, x, y, 0xFF1F6FEB);
            }
        }
    }
    for y in 8..22 {
        set_px(&mut pixels, 13, y, 0xFFFFFFFF);
        set_px(&mut pixels, 14, y, 0xFFFFFFFF);
        set_px(&mut pixels, 22, y - 2, 0xFFFFFFFF);
        set_px(&mut pixels, 23, y - 2, 0xFFFFFFFF);
    }
    for x in 13..24 {
        for y in 7..10 {
            set_px(&mut pixels, x, y, 0xFFFFFFFF);
        }
    }
    for dy in -3..=3 {
        for dx in -4..=3 {
            if dx * dx + dy * dy * 2 <= 14 {
                set_px(&mut pixels, 11 + dx, 22 + dy, 0xFFFFFFFF);
                set_px(&mut pixels, 20 + dx, 20 + dy, 0xFFFFFFFF);
            }
        }
    }

    let color_bmp = unsafe { CreateBitmap(W, H, 1, 32, Some(pixels.as_ptr() as *const _)) };
    if color_bmp.is_invalid() {
        return None;
    }
    let mask_bytes = vec![0u8; ((W * H) / 8) as usize];
    let mask_bmp = unsafe { CreateBitmap(W, H, 1, 1, Some(mask_bytes.as_ptr() as *const _)) };
    if mask_bmp.is_invalid() {
        unsafe {
            let _ = DeleteObject(color_bmp.into());
        }
        return None;
    }

    let ii = ICONINFO {
        fIcon: true.into(),
        xHotspot: 0,
        yHotspot: 0,
        hbmMask: mask_bmp,
        hbmColor: color_bmp,
    };
    let icon = unsafe { CreateIconIndirect(&ii) }.ok();
    unsafe {
        let _ = DeleteObject(color_bmp.into());
        let _ = DeleteObject(mask_bmp.into());
    }
    icon
}

fn icon_from_ico(bytes: &[u8]) -> Option<HICON> {
    if bytes.len() < 6 {
        return None;
    }
    let reserved = u16::from_le_bytes([bytes[0], bytes[1]]);
    let kind = u16::from_le_bytes([bytes[2], bytes[3]]);
    let count = u16::from_le_bytes([bytes[4], bytes[5]]) as usize;
    if reserved != 0 || kind != 1 || count == 0 {
        return None;
    }

    // 托盘只需要小图标：优先 32×32，其次尺寸最接近的那一张。
    let mut best: Option<(u32, usize, usize)> = None;
    for index in 0..count {
        let entry = 6 + index * 16;
        if entry + 16 > bytes.len() {
            break;
        }
        let width = match bytes[entry] {
            0 => 256,
            value => value as u32,
        };
        let size = u32::from_le_bytes([
            bytes[entry + 8],
            bytes[entry + 9],
            bytes[entry + 10],
            bytes[entry + 11],
        ]) as usize;
        let offset = u32::from_le_bytes([
            bytes[entry + 12],
            bytes[entry + 13],
            bytes[entry + 14],
            bytes[entry + 15],
        ]) as usize;
        if size == 0 || offset + size > bytes.len() {
            continue;
        }
        let distance = width.abs_diff(32);
        if best.is_none_or(|(best_distance, _, _)| distance < best_distance) {
            best = Some((distance, offset, size));
        }
    }

    let (_, offset, size) = best?;
    let image = &bytes[offset..offset + size];
    let icon = unsafe {
        CreateIconFromResourceEx(image, true, 0x0003_0000, 0, 0, IMAGE_FLAGS(0))
    }
    .ok()?;
    Some(icon)
}
