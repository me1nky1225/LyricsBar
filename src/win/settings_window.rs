//! 原生 Win32 设置窗口：6 个分组导航页 + 9 色板预览 + 全部滑块/下拉/来源/自启即时生效与原子落盘。
//! 移除了 4 个旧 WebView2 设置项；全原生控件零 WebView2/CEF 进程开销。

use std::cell::RefCell;
use std::collections::HashMap;
use std::ffi::c_void;

use windows::Win32::Foundation::{COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    CreateFontW, CreateSolidBrush, DeleteObject, FillRect, FrameRect, SetBkMode, SetTextColor,
    CLEARTYPE_QUALITY, CLIP_DEFAULT_PRECIS, DEFAULT_CHARSET, DEFAULT_PITCH, FF_DONTCARE, FW_BOLD,
    FW_NORMAL, HBRUSH, HDC, HFONT, OUT_DEFAULT_PRECIS, TRANSPARENT,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::{
    InitCommonControlsEx, DRAWITEMSTRUCT, ICC_BAR_CLASSES, ICC_STANDARD_CLASSES,
    INITCOMMONCONTROLSEX,
};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, GetClientRect, GetWindowTextLengthW,
    GetWindowTextW, LoadCursorW, RegisterClassExW, SendMessageW, SetForegroundWindow, SetWindowPos,
    SetWindowTextW, ShowWindow, CS_HREDRAW, CS_VREDRAW, HMENU, IDC_ARROW, SWP_NOACTIVATE,
    SWP_NOZORDER, SW_HIDE, SW_RESTORE, SW_SHOW, SW_SHOWNORMAL, WM_CLOSE, WM_COMMAND, WM_CTLCOLORBTN,
    WM_CTLCOLORSTATIC, WM_DESTROY, WM_DRAWITEM, WM_HSCROLL, WM_SETFONT, WNDCLASSEXW, WS_BORDER,
    WS_CHILD, WS_CLIPCHILDREN, WS_EX_CONTROLPARENT, WS_OVERLAPPEDWINDOW, WS_TABSTOP, WS_VISIBLE,
    WS_VSCROLL,
};

use crate::config::settings::{
    fixed_width, track_info_width, AppSettings, LyricsBarAlignment, LyricsChineseConversionMode,
    LyricsFrameRate, LyricsMatchStrictness, LyricsSecondaryLineMode, LyricsSecondaryLineSettings,
    LyricsSourceSettings, LyricsTextAlignment,
};
use crate::config::{startup, store as settings_store};
use crate::log;
use crate::lyrics::{kugou, lrclib, netease, qq, soda};
use crate::util::WideStr;
use crate::win::{dock, tray};

const CLASS_NAME: &str = "LyricsBarSettingsWindow";
const SYSTEM_DEFAULT_FONT_LABEL: &str = "系统默认";
const FOLLOW_LYRIC_FONT_LABEL: &str = "跟随歌词字体";

const FONT_CANDIDATES: &[&str] = &[
    "Microsoft YaHei UI",
    "Microsoft YaHei",
    "微软雅黑",
    "DengXian",
    "等线",
    "SimSun",
    "宋体",
    "KaiTi",
    "楷体",
    "SimHei",
    "黑体",
    "Segoe UI",
    "Arial",
    "Times New Roman",
    "Consolas",
];

const COLOR_PRESETS: &[(&str, &str)] = &[
    ("纯白", "#FFFFFF"),
    ("暖白", "#FFF3E0"),
    ("淡金", "#FFE082"),
    ("天蓝", "#90CAF9"),
    ("湖绿", "#80CBC4"),
    ("樱粉", "#F8BBD0"),
    ("浅紫", "#CE93D8"),
    ("浅灰", "#E0E0E0"),
    ("深灰", "#9E9E9E"),
];

const SOURCE_ITEMS: &[(&str, &str)] = &[
    (netease::SOURCE_NETEASE, "网易云（歌曲 ID 精确）"),
    (netease::SOURCE_NETEASE_SEARCH, "网易云搜索"),
    (lrclib::SOURCE_LRCLIB, "LRCLIB"),
    (qq::SOURCE_QQ, "QQ 音乐"),
    (kugou::SOURCE_KUGOU, "酷狗音乐"),
    (soda::SOURCE_SODA, "汽水音乐"),
];

const NAV_LABELS: &[&str] = &[
    "显示",
    "字体与颜色",
    "曲目信息",
    "宽度与位置",
    "歌词源",
    "高级与操作",
];

// Win32 控件消息常量
const WM_USER: u32 = 0x0400;
const BM_GETCHECK: u32 = 0x00F0;
const BM_SETCHECK: u32 = 0x00F1;
const BST_UNCHECKED: usize = 0;
const BST_CHECKED: usize = 1;
const BS_PUSHBUTTON: u32 = 0x0000;
const BS_AUTOCHECKBOX: u32 = 0x0003;
const BS_OWNERDRAW: u32 = 0x000B;
const BN_CLICKED: u32 = 0;

const CBS_DROPDOWN: u32 = 0x0002;
const CBS_DROPDOWNLIST: u32 = 0x0003;
const CBS_AUTOHSCROLL: u32 = 0x0040;
const CB_ADDSTRING: u32 = 0x0143;
const CB_SETCURSEL: u32 = 0x014E;
const CB_GETCURSEL: u32 = 0x0147;
const CBN_SELCHANGE: u32 = 1;
const CBN_KILLFOCUS: u32 = 4;

const ES_AUTOHSCROLL: u32 = 0x0080;
const EN_CHANGE: u32 = 0x0300;
const EN_KILLFOCUS: u32 = 0x0200;

const TBM_GETPOS: u32 = WM_USER;
const TBM_SETPOS: u32 = WM_USER + 5;
const TBM_SETRANGE: u32 = WM_USER + 6;
const TBM_SETTICFREQ: u32 = WM_USER + 20;

// 控件 ID 表
const ID_NAV_BASE: u16 = 100; // 100..105

const ID_CHK_ENABLED: u16 = 200;
const ID_CHK_TWO_LINE: u16 = 201;
const ID_CMB_SECONDARY: u16 = 202;
const ID_CHK_SYLLABLE: u16 = 203;
const ID_CHK_PROGRESS: u16 = 204;
const ID_CHK_MOUSE_CTRL: u16 = 205;
const ID_CHK_NO_LYRICS_INFO: u16 = 206;
const ID_CMB_CONVERSION: u16 = 207;

const ID_CMB_FONT_FAMILY: u16 = 300;
const ID_SLD_FONT_SIZE: u16 = 301;
const ID_LBL_FONT_SIZE: u16 = 302;
const ID_CHK_FONT_BOLD: u16 = 303;
const ID_CHK_FONT_ITALIC: u16 = 304;
const ID_CMB_TEXT_ALIGN: u16 = 305;
const ID_SLD_CHAR_SPACING: u16 = 306;
const ID_LBL_CHAR_SPACING: u16 = 307;
const ID_SLD_LINE_GAP: u16 = 308;
const ID_LBL_LINE_GAP: u16 = 309;
const ID_CHK_SHADOW: u16 = 310;
const ID_SLD_UNSUNG: u16 = 311;
const ID_LBL_UNSUNG: u16 = 312;
const ID_EDT_COLOR: u16 = 313;
const ID_PRV_COLOR: u16 = 314;
const ID_LYRIC_SWATCH_BASE: u16 = 320; // 320..328

const ID_CHK_COVER: u16 = 400;
const ID_CHK_TRACK_BLOCK: u16 = 401;
const ID_SLD_TRACK_WIDTH: u16 = 402;
const ID_LBL_TRACK_WIDTH: u16 = 403;
const ID_CMB_TRACK_FONT: u16 = 404;
const ID_SLD_TRACK_SCALE: u16 = 405;
const ID_LBL_TRACK_SCALE: u16 = 406;
const ID_CHK_TRACK_BOLD: u16 = 407;
const ID_CHK_TRACK_ITALIC: u16 = 408;
const ID_CHK_TRACK_SHADOW: u16 = 409;
const ID_EDT_TRACK_COLOR: u16 = 410;
const ID_PRV_TRACK_COLOR: u16 = 411;
const ID_TRACK_SWATCH_BASE: u16 = 420; // 420..428

const ID_CHK_FIXED_WIDTH: u16 = 500;
const ID_SLD_FIXED_WIDTH: u16 = 501;
const ID_LBL_FIXED_WIDTH: u16 = 502;
const ID_SLD_MAX_WIDTH: u16 = 503;
const ID_LBL_MAX_WIDTH: u16 = 504;
const ID_CMB_BAR_ALIGN: u16 = 505;
const ID_SLD_OFFSET: u16 = 506;
const ID_LBL_OFFSET: u16 = 507;

const ID_CHK_SOURCE_BASE: u16 = 600; // 600..605
const ID_CMB_STRICTNESS: u16 = 610;
const ID_CHK_INFO_FILTER: u16 = 611;
const ID_CHK_ALLOW_BROWSER: u16 = 612;
const ID_EDT_SEPARATORS: u16 = 613;

const ID_CMB_FRAME_RATE: u16 = 700;
const ID_CHK_STARTUP: u16 = 701;
const ID_BTN_REDOCK: u16 = 702;
const ID_BTN_OPEN_FOLDER: u16 = 703;

const ID_BTN_RESET: u16 = 800;
const ID_LBL_STATUS: u16 = 801;
const ID_BTN_CLOSE: u16 = 802;

struct SettingsWindowState {
    hwnd: HWND,
    dpi_scale: f64,
    font_regular: HFONT,
    font_bold: HFONT,
    bg_brush: HBRUSH,
    card_brush: HBRUSH,
    current_page: usize,
    loading: bool,
    reverting_startup: bool,
    controls: HashMap<u16, HWND>,
    page_controls: [Vec<HWND>; 6],
}

impl SettingsWindowState {
    fn ctrl(&self, id: u16) -> HWND {
        self.controls.get(&id).copied().unwrap_or_default()
    }
}

thread_local! {
    static ACTIVE_SETTINGS: RefCell<Option<SettingsWindowState>> = const { RefCell::new(None) };
}

/// 打开或激活唯一的设置窗口（只在 UI 线程调用）。
pub fn open_or_activate() {
    let existing = ACTIVE_SETTINGS.with(|cell| {
        cell.borrow()
            .as_ref()
            .map(|s| s.hwnd)
            .filter(|&h| !h.is_invalid() && dock::is_window_alive(h))
    });

    if let Some(hwnd) = existing {
        unsafe {
            let _ = ShowWindow(hwnd, SW_RESTORE);
            let _ = SetForegroundWindow(hwnd);
        }
        return;
    }

    if let Err(err) = create_window() {
        log::error(
            log::category::SETTINGS,
            format!("打开设置窗口失败: {err}"),
        );
    }
}

/// 退出前若设置窗还开着，主动销毁以免悬空。
pub fn close_if_open() {
    let hwnd = ACTIVE_SETTINGS.with(|cell| {
        cell.borrow()
            .as_ref()
            .map(|s| s.hwnd)
            .filter(|&h| !h.is_invalid())
    });
    if let Some(h) = hwnd {
        unsafe {
            let _ = DestroyWindow(h);
        }
    }
}

fn create_window() -> windows::core::Result<()> {
    let icc = INITCOMMONCONTROLSEX {
        dwSize: std::mem::size_of::<INITCOMMONCONTROLSEX>() as u32,
        dwICC: ICC_BAR_CLASSES | ICC_STANDARD_CLASSES,
    };
    unsafe {
        let _ = InitCommonControlsEx(&icc);
    }

    let module = unsafe { GetModuleHandleW(None)? };
    let instance = HINSTANCE(module.0);
    let class = WideStr::new(CLASS_NAME);
    let bg_brush = unsafe { CreateSolidBrush(COLORREF(0x00F3F3F3)) };

    let wc = WNDCLASSEXW {
        cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
        style: CS_HREDRAW | CS_VREDRAW,
        lpfnWndProc: Some(settings_wnd_proc),
        hInstance: instance,
        hIcon: tray::load_app_icon(),
        hCursor: unsafe { LoadCursorW(None, IDC_ARROW).unwrap_or_default() },
        hbrBackground: bg_brush,
        lpszClassName: class.as_pcwstr(),
        ..Default::default()
    };
    unsafe { RegisterClassExW(&wc) };

    let title = WideStr::new("LyricsBar 设置");
    let hwnd = unsafe {
        CreateWindowExW(
            WS_EX_CONTROLPARENT,
            class.as_pcwstr(),
            title.as_pcwstr(),
            WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN,
            120,
            100,
            780,
            580,
            None,
            None,
            Some(instance),
            None,
        )
    }?;

    let dpi_scale = dock::dpi_scale(hwnd).max(1.0);
    let w_px = (780.0 * dpi_scale).round() as i32;
    let h_px = (580.0 * dpi_scale).round() as i32;
    unsafe {
        let _ = SetWindowPos(hwnd, None, 0, 0, w_px, h_px, SWP_NOZORDER | SWP_NOACTIVATE);
    }

    let font_regular = create_ui_font(dpi_scale, false);
    let font_bold = create_ui_font(dpi_scale, true);
    let card_brush = unsafe { CreateSolidBrush(COLORREF(0x00FFFFFF)) };

    let mut state = SettingsWindowState {
        hwnd,
        dpi_scale,
        font_regular,
        font_bold,
        bg_brush,
        card_brush,
        current_page: 0,
        loading: true,
        reverting_startup: false,
        controls: HashMap::new(),
        page_controls: Default::default(),
    };

    build_all_controls(&mut state, instance);

    ACTIVE_SETTINGS.with(|cell| {
        *cell.borrow_mut() = Some(state);
    });

    load_from_settings();
    switch_page(0);

    unsafe {
        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = SetForegroundWindow(hwnd);
    }
    Ok(())
}

fn create_ui_font(dpi: f64, bold: bool) -> HFONT {
    let height = -(14.0 * dpi).round() as i32;
    let face = WideStr::new("Microsoft YaHei UI");
    let mut name_buf = [0u16; 32];
    let slice = face.as_slice();
    let copy_len = slice.len().min(31);
    name_buf[..copy_len].copy_from_slice(&slice[..copy_len]);
    unsafe {
        CreateFontW(
            height,
            0,
            0,
            0,
            if bold { FW_BOLD.0 } else { FW_NORMAL.0 } as i32,
            0,
            0,
            0,
            DEFAULT_CHARSET,
            OUT_DEFAULT_PRECIS,
            CLIP_DEFAULT_PRECIS,
            CLEARTYPE_QUALITY,
            (DEFAULT_PITCH.0 | FF_DONTCARE.0) as u32,
            face.as_pcwstr(),
        )
    }
}

fn build_all_controls(st: &mut SettingsWindowState, instance: HINSTANCE) {
    let s = st.dpi_scale;
    let sc = |dip: i32| (dip as f64 * s).round() as i32;

    // 左侧导航栏（6 项）
    for (i, label) in NAV_LABELS.iter().enumerate() {
        let btn = spawn_ctrl(
            st,
            instance,
            "BUTTON",
            label,
            BS_PUSHBUTTON | WS_TABSTOP.0,
            16,
            16 + i as i32 * 40,
            124,
            32,
            ID_NAV_BASE + i as u16,
            true,
        );
        let _ = btn;
    }

    // 底部操作条
    spawn_ctrl(
        st,
        instance,
        "BUTTON",
        "恢复默认设置",
        BS_PUSHBUTTON | WS_TABSTOP.0,
        16,
        502,
        124,
        30,
        ID_BTN_RESET,
        false,
    );
    spawn_ctrl(
        st,
        instance,
        "STATIC",
        "所有改动即时生效并自动保存。",
        0,
        156,
        508,
        490,
        22,
        ID_LBL_STATUS,
        false,
    );
    spawn_ctrl(
        st,
        instance,
        "BUTTON",
        "关闭",
        BS_PUSHBUTTON | WS_TABSTOP.0,
        660,
        502,
        88,
        30,
        ID_BTN_CLOSE,
        false,
    );

    let x0 = 158;
    let w_full = 580;

    // === Page 0: 显示 ===
    let mut p0 = Vec::new();
    let mut y = 20;
    p0.push(add_header(st, instance, "显示与同步", x0, y));
    y += 32;
    p0.push(add_check(st, instance, "启用任务栏歌词", x0, y, w_full, ID_CHK_ENABLED));
    y += 34;
    p0.push(add_check(st, instance, "双行歌词显示", x0, y, w_full, ID_CHK_TWO_LINE));
    y += 36;
    p0.push(add_label(st, instance, "第二行显示优先级：", x0, y + 4, 160));
    let cmb_sec = add_combo(
        st,
        instance,
        x0 + 165,
        y,
        280,
        ID_CMB_SECONDARY,
        false,
        &["翻译优先（翻译 → 音译 → 下一句）", "音译优先（音译 → 翻译 → 下一句）", "下一句优先（下一句 → 翻译 → 音译）"],
    );
    p0.push(cmb_sec);
    y += 40;
    p0.push(add_check(st, instance, "逐字歌词擦亮高亮", x0, y, w_full, ID_CHK_SYLLABLE));
    y += 34;
    p0.push(add_check(st, instance, "歌词栏底部显示播放进度细条", x0, y, w_full, ID_CHK_PROGRESS));
    y += 34;
    p0.push(add_check(
        st,
        instance,
        "鼠标控制（悬停显示播控按钮 / 滚轮上下曲 / 单击激活播放器）",
        x0,
        y,
        w_full,
        ID_CHK_MOUSE_CTRL,
    ));
    y += 34;
    p0.push(add_check(
        st,
        instance,
        "无歌词时显示当前曲名与歌手",
        x0,
        y,
        w_full,
        ID_CHK_NO_LYRICS_INFO,
    ));
    y += 38;
    p0.push(add_label(st, instance, "中文简繁转换：", x0, y + 4, 160));
    p0.push(add_combo(
        st,
        instance,
        x0 + 165,
        y,
        200,
        ID_CMB_CONVERSION,
        false,
        &["不转换", "简体 → 繁体", "繁体 → 简体"],
    ));
    st.page_controls[0] = p0;

    // === Page 1: 字体与颜色 ===
    let mut p1 = Vec::new();
    y = 20;
    p1.push(add_header(st, instance, "歌词排版与颜色", x0, y));
    y += 30;
    p1.push(add_label(st, instance, "歌词字体：", x0, y + 4, 120));
    let mut font_items = vec![SYSTEM_DEFAULT_FONT_LABEL];
    font_items.extend_from_slice(FONT_CANDIDATES);
    p1.push(add_combo(
        st,
        instance,
        x0 + 125,
        y,
        240,
        ID_CMB_FONT_FAMILY,
        true,
        &font_items,
    ));
    p1.push(add_check(st, instance, "粗体", x0 + 380, y + 2, 75, ID_CHK_FONT_BOLD));
    p1.push(add_check(st, instance, "斜体", x0 + 460, y + 2, 75, ID_CHK_FONT_ITALIC));
    y += 38;

    let (l, sld, v) = add_slider_row(st, instance, "字号 (8–48)：", x0, y, 8, 48, 2, ID_SLD_FONT_SIZE, ID_LBL_FONT_SIZE);
    p1.extend([l, sld, v]);
    y += 36;

    p1.push(add_label(st, instance, "文本水平对齐：", x0, y + 4, 145));
    p1.push(add_combo(
        st,
        instance,
        x0 + 150,
        y,
        180,
        ID_CMB_TEXT_ALIGN,
        false,
        &["居中", "左对齐", "右对齐", "双行分散（一左一右）"],
    ));
    p1.push(add_check(st, instance, "歌词文字阴影", x0 + 350, y + 2, 160, ID_CHK_SHADOW));
    y += 38;

    let (l, sld, v) = add_slider_row(st, instance, "字距百分比 (%)：", x0, y, 75, 150, 5, ID_SLD_CHAR_SPACING, ID_LBL_CHAR_SPACING);
    p1.extend([l, sld, v]);
    y += 36;

    let (l, sld, v) = add_slider_row(st, instance, "双行间距 (%)：", x0, y, -10, 60, 5, ID_SLD_LINE_GAP, ID_LBL_LINE_GAP);
    p1.extend([l, sld, v]);
    y += 36;

    let (l, sld, v) = add_slider_row(st, instance, "未唱部分不透明度：", x0, y, 25, 95, 5, ID_SLD_UNSUNG, ID_LBL_UNSUNG);
    p1.extend([l, sld, v]);
    y += 40;

    p1.push(add_label(st, instance, "歌词文字颜色：", x0, y + 4, 145));
    p1.push(add_edit(st, instance, x0 + 150, y, 120, ID_EDT_COLOR));
    p1.push(spawn_ctrl(
        st,
        instance,
        "BUTTON",
        "",
        BS_OWNERDRAW,
        x0 + 280,
        y,
        28,
        24,
        ID_PRV_COLOR,
        false,
    ));
    y += 34;
    p1.push(add_label(st, instance, "常用颜色预设：", x0, y + 4, 145));
    for (idx, _) in COLOR_PRESETS.iter().enumerate() {
        p1.push(spawn_ctrl(
            st,
            instance,
            "BUTTON",
            "",
            BS_OWNERDRAW | WS_TABSTOP.0,
            x0 + 150 + idx as i32 * 30,
            y,
            24,
            24,
            ID_LYRIC_SWATCH_BASE + idx as u16,
            false,
        ));
    }
    st.page_controls[1] = p1;

    // === Page 2: 曲目信息 ===
    let mut p2 = Vec::new();
    y = 20;
    p2.push(add_header(st, instance, "封面与曲目信息块", x0, y));
    y += 30;
    p2.push(add_check(st, instance, "显示专辑封面", x0, y, 220, ID_CHK_COVER));
    p2.push(add_check(st, instance, "封面旁显示曲名与歌手", x0 + 230, y, 260, ID_CHK_TRACK_BLOCK));
    y += 36;

    let (l, sld, v) = add_slider_row(
        st,
        instance,
        "信息块宽度 (0=自适应)：",
        x0,
        y,
        0,
        track_info_width::MAXIMUM as i32,
        40,
        ID_SLD_TRACK_WIDTH,
        ID_LBL_TRACK_WIDTH,
    );
    p2.extend([l, sld, v]);
    y += 38;

    p2.push(add_label(st, instance, "曲目信息字体：", x0, y + 4, 130));
    let mut tf_items = vec![FOLLOW_LYRIC_FONT_LABEL];
    tf_items.extend_from_slice(FONT_CANDIDATES);
    p2.push(add_combo(
        st,
        instance,
        x0 + 135,
        y,
        220,
        ID_CMB_TRACK_FONT,
        false,
        &tf_items,
    ));
    p2.push(add_check(st, instance, "粗体", x0 + 370, y + 2, 70, ID_CHK_TRACK_BOLD));
    p2.push(add_check(st, instance, "斜体", x0 + 445, y + 2, 70, ID_CHK_TRACK_ITALIC));
    y += 38;

    let (l, sld, v) = add_slider_row(st, instance, "字号相对比例 (%)：", x0, y, 50, 200, 10, ID_SLD_TRACK_SCALE, ID_LBL_TRACK_SCALE);
    p2.extend([l, sld, v]);
    y += 36;

    p2.push(add_check(st, instance, "曲目信息文字阴影", x0, y, 260, ID_CHK_TRACK_SHADOW));
    y += 36;

    p2.push(add_label(st, instance, "信息颜色（空=跟随）：", x0, y + 4, 155));
    p2.push(add_edit(st, instance, x0 + 160, y, 120, ID_EDT_TRACK_COLOR));
    p2.push(spawn_ctrl(
        st,
        instance,
        "BUTTON",
        "",
        BS_OWNERDRAW,
        x0 + 290,
        y,
        28,
        24,
        ID_PRV_TRACK_COLOR,
        false,
    ));
    y += 34;
    p2.push(add_label(st, instance, "常用颜色预设：", x0, y + 4, 155));
    for (idx, _) in COLOR_PRESETS.iter().enumerate() {
        p2.push(spawn_ctrl(
            st,
            instance,
            "BUTTON",
            "",
            BS_OWNERDRAW | WS_TABSTOP.0,
            x0 + 160 + idx as i32 * 30,
            y,
            24,
            24,
            ID_TRACK_SWATCH_BASE + idx as u16,
            false,
        ));
    }
    st.page_controls[2] = p2;

    // === Page 3: 宽度与位置 ===
    let mut p3 = Vec::new();
    y = 20;
    p3.push(add_header(st, instance, "歌词栏尺寸与任务栏停靠", x0, y));
    y += 32;
    p3.push(add_check(st, instance, "使用固定宽度（关闭则按内容自适应）", x0, y, w_full, ID_CHK_FIXED_WIDTH));
    y += 38;

    let (l, sld, v) = add_slider_row(
        st,
        instance,
        "固定宽度 (DIP)：",
        x0,
        y,
        fixed_width::MINIMUM,
        fixed_width::MAXIMUM,
        100,
        ID_SLD_FIXED_WIDTH,
        ID_LBL_FIXED_WIDTH,
    );
    p3.extend([l, sld, v]);
    y += 38;

    let (l, sld, v) = add_slider_row(
        st,
        instance,
        "自适应最大宽度 (DIP)：",
        x0,
        y,
        120,
        2000,
        200,
        ID_SLD_MAX_WIDTH,
        ID_LBL_MAX_WIDTH,
    );
    p3.extend([l, sld, v]);
    y += 40;

    p3.push(add_label(st, instance, "任务栏停靠对齐：", x0, y + 4, 160));
    p3.push(add_combo(
        st,
        instance,
        x0 + 165,
        y,
        180,
        ID_CMB_BAR_ALIGN,
        false,
        &["靠左", "居中", "靠右"],
    ));
    y += 40;

    let (l, sld, v) = add_slider_row(
        st,
        instance,
        "停靠边缘偏移 (DIP)：",
        x0,
        y,
        0,
        2000,
        200,
        ID_SLD_OFFSET,
        ID_LBL_OFFSET,
    );
    p3.extend([l, sld, v]);
    st.page_controls[3] = p3;

    // === Page 4: 歌词源 ===
    let mut p4 = Vec::new();
    y = 20;
    p4.push(add_header(st, instance, "联网歌词源与匹配策略", x0, y));
    y += 30;
    p4.push(add_label(st, instance, "启用的歌词源：", x0, y, 300));
    y += 28;
    for (idx, (_, label)) in SOURCE_ITEMS.iter().enumerate() {
        let col = (idx % 2) as i32;
        let row = (idx / 2) as i32;
        p4.push(add_check(
            st,
            instance,
            label,
            x0 + col * 240,
            y + row * 30,
            230,
            ID_CHK_SOURCE_BASE + idx as u16,
        ));
    }
    y += 105;
    p4.push(add_label(st, instance, "曲目匹配严格度：", x0, y + 4, 155));
    p4.push(add_combo(
        st,
        instance,
        x0 + 160,
        y,
        220,
        ID_CMB_STRICTNESS,
        false,
        &["宽松（最低 50 分）", "均衡（最低 60 分）", "严格（最低 75 分）"],
    ));
    y += 38;
    p4.push(add_check(st, instance, "过滤作词/作曲/编曲/出品等信息行", x0, y, w_full, ID_CHK_INFO_FILTER));
    y += 34;
    p4.push(add_check(st, instance, "允许为浏览器与视频播放器媒体会话取词", x0, y, w_full, ID_CHK_ALLOW_BROWSER));
    y += 38;
    p4.push(add_label(st, instance, "多歌手分隔符：", x0, y + 4, 155));
    p4.push(add_edit(st, instance, x0 + 160, y, 160, ID_EDT_SEPARATORS));
    st.page_controls[4] = p4;

    // === Page 5: 高级与操作 ===
    let mut p5 = Vec::new();
    y = 20;
    p5.push(add_header(st, instance, "帧率、开机自启与维护", x0, y));
    y += 32;
    let hz = dock::current_display_hz();
    let max_label = format!("最高（{hz} 帧/秒 · 跟随显示器）");
    p5.push(add_label(st, instance, "渲染帧率档位：", x0, y + 4, 150));
    p5.push(add_combo(
        st,
        instance,
        x0 + 155,
        y,
        280,
        ID_CMB_FRAME_RATE,
        false,
        &[
            "省电（20 帧/秒）",
            "标准（30 帧/秒）",
            "流畅（60 帧/秒）",
            "高刷（90 帧/秒）",
            &max_label,
        ],
    ));
    y += 42;
    p5.push(add_check(
        st,
        instance,
        "开机自动启动（写入 HKCU 登录启动项，挪动程序位置自动修复）",
        x0,
        y,
        w_full,
        ID_CHK_STARTUP,
    ));
    y += 44;
    p5.push(spawn_ctrl(
        st,
        instance,
        "BUTTON",
        "重新停靠到任务栏",
        BS_PUSHBUTTON | WS_TABSTOP.0,
        x0,
        y,
        180,
        32,
        ID_BTN_REDOCK,
        false,
    ));
    p5.push(spawn_ctrl(
        st,
        instance,
        "BUTTON",
        "打开设置与日志文件夹",
        BS_PUSHBUTTON | WS_TABSTOP.0,
        x0 + 196,
        y,
        196,
        32,
        ID_BTN_OPEN_FOLDER,
        false,
    ));
    y += 48;
    p5.push(add_label(
        st,
        instance,
        "说明：本版基于纯 Win32 + Direct2D/DirectWrite 渲染，已移除 WebView2 相关开关。",
        x0,
        y,
        560,
    ));
    st.page_controls[5] = p5;

    let _ = (sc, WS_VSCROLL);
}

fn spawn_ctrl(
    st: &mut SettingsWindowState,
    instance: HINSTANCE,
    class_name: &str,
    text: &str,
    extra_style: u32,
    x_dip: i32,
    y_dip: i32,
    w_dip: i32,
    h_dip: i32,
    id: u16,
    bold: bool,
) -> HWND {
    let s = st.dpi_scale;
    let sc = |v: i32| (v as f64 * s).round() as i32;
    let class = WideStr::new(class_name);
    let text_w = WideStr::new(text);
    let hwnd = unsafe {
        CreateWindowExW(
            Default::default(),
            class.as_pcwstr(),
            text_w.as_pcwstr(),
            windows::Win32::UI::WindowsAndMessaging::WINDOW_STYLE(
                WS_CHILD.0 | WS_VISIBLE.0 | extra_style,
            ),
            sc(x_dip),
            sc(y_dip),
            sc(w_dip),
            sc(h_dip),
            Some(st.hwnd),
            Some(HMENU(id as usize as *mut c_void)),
            Some(instance),
            None,
        )
    }
    .unwrap_or_default();

    let font = if bold { st.font_bold } else { st.font_regular };
    unsafe {
        SendMessageW(hwnd, WM_SETFONT, Some(WPARAM(font.0 as usize)), Some(LPARAM(1)));
    }
    st.controls.insert(id, hwnd);
    hwnd
}

fn add_header(st: &mut SettingsWindowState, instance: HINSTANCE, title: &str, x: i32, y: i32) -> HWND {
    spawn_ctrl(st, instance, "STATIC", title, 0, x, y, 420, 24, 0, true)
}

fn add_label(st: &mut SettingsWindowState, instance: HINSTANCE, text: &str, x: i32, y: i32, w: i32) -> HWND {
    spawn_ctrl(st, instance, "STATIC", text, 0, x, y, w, 22, 0, false)
}

fn add_check(st: &mut SettingsWindowState, instance: HINSTANCE, text: &str, x: i32, y: i32, w: i32, id: u16) -> HWND {
    spawn_ctrl(st, instance, "BUTTON", text, BS_AUTOCHECKBOX | WS_TABSTOP.0, x, y, w, 24, id, false)
}

fn add_edit(st: &mut SettingsWindowState, instance: HINSTANCE, x: i32, y: i32, w: i32, id: u16) -> HWND {
    spawn_ctrl(st, instance, "EDIT", "", WS_BORDER.0 | ES_AUTOHSCROLL | WS_TABSTOP.0, x, y, w, 24, id, false)
}

fn add_combo(
    st: &mut SettingsWindowState,
    instance: HINSTANCE,
    x: i32,
    y: i32,
    w: i32,
    id: u16,
    editable: bool,
    items: &[&str],
) -> HWND {
    let style = if editable {
        CBS_DROPDOWN | CBS_AUTOHSCROLL | WS_TABSTOP.0 | WS_VSCROLL.0
    } else {
        CBS_DROPDOWNLIST | WS_TABSTOP.0 | WS_VSCROLL.0
    };
    let hwnd = spawn_ctrl(st, instance, "COMBOBOX", "", style, x, y, w, 220, id, false);
    for item in items {
        let w = WideStr::new(item);
        unsafe {
            SendMessageW(hwnd, CB_ADDSTRING, Some(WPARAM(0)), Some(LPARAM(w.as_ptr() as isize)));
        }
    }
    hwnd
}

fn add_slider_row(
    st: &mut SettingsWindowState,
    instance: HINSTANCE,
    label: &str,
    x: i32,
    y: i32,
    min_val: i32,
    max_val: i32,
    tic_freq: i32,
    slider_id: u16,
    value_id: u16,
) -> (HWND, HWND, HWND) {
    let lbl = add_label(st, instance, label, x, y + 4, 165);
    let sld = spawn_ctrl(
        st,
        instance,
        "msctls_trackbar32",
        "",
        0x0001 | WS_TABSTOP.0,
        x + 170,
        y,
        300,
        28,
        slider_id,
        false,
    );
    let range = ((max_val as u32 & 0xFFFF) << 16) | (min_val as u32 & 0xFFFF);
    unsafe {
        SendMessageW(sld, TBM_SETRANGE, Some(WPARAM(1)), Some(LPARAM(range as isize)));
        SendMessageW(sld, TBM_SETTICFREQ, Some(WPARAM(tic_freq.max(1) as usize)), Some(LPARAM(0)));
    }
    let val_lbl = spawn_ctrl(st, instance, "STATIC", "", 0, x + 480, y + 4, 90, 22, value_id, false);
    (lbl, sld, val_lbl)
}

fn switch_page(page: usize) {
    let hwnd_to_focus = ACTIVE_SETTINGS.with(|cell| {
        let mut guard = cell.borrow_mut();
        let Some(st) = guard.as_mut() else {
            return None;
        };
        st.current_page = page.min(5);
        for (p_idx, handles) in st.page_controls.iter().enumerate() {
            let cmd = if p_idx == st.current_page { SW_SHOW } else { SW_HIDE };
            for &h in handles {
                unsafe {
                    let _ = ShowWindow(h, cmd);
                }
            }
        }
        Some(st.hwnd)
    });
    let _ = hwnd_to_focus;
}

fn load_from_settings() {
    let s = settings_store::current();
    let startup_on = startup::is_enabled();

    ACTIVE_SETTINGS.with(|cell| {
        let mut guard = cell.borrow_mut();
        let Some(st) = guard.as_mut() else {
            return;
        };
        st.loading = true;

        set_checked(st.ctrl(ID_CHK_ENABLED), s.LyricsEnabled);
        set_checked(st.ctrl(ID_CHK_TWO_LINE), s.TwoLineLyricsEnabled);
        set_combo_idx(
            st.ctrl(ID_CMB_SECONDARY),
            resolve_secondary_idx(s.LyricsSecondaryLine.Order.as_deref().unwrap_or(&[])),
        );
        set_checked(st.ctrl(ID_CHK_SYLLABLE), s.LyricsSyllableHighlightEnabled);
        set_checked(st.ctrl(ID_CHK_PROGRESS), s.LyricsProgressBarEnabled);
        set_checked(st.ctrl(ID_CHK_MOUSE_CTRL), s.LyricsMouseControlEnabled);
        set_checked(st.ctrl(ID_CHK_NO_LYRICS_INFO), s.LyricsShowTrackInfoWhenNoLyrics);
        set_combo_idx(
            st.ctrl(ID_CMB_CONVERSION),
            match s.LyricsChineseConversion {
                LyricsChineseConversionMode::SimplifiedToTraditional => 1,
                LyricsChineseConversionMode::TraditionalToSimplified => 2,
                _ => 0,
            },
        );

        let font_label = s
            .FontFamily
            .as_deref()
            .filter(|f| !f.trim().is_empty())
            .unwrap_or(SYSTEM_DEFAULT_FONT_LABEL);
        set_text(st.ctrl(ID_CMB_FONT_FAMILY), font_label);
        set_slider(st.ctrl(ID_SLD_FONT_SIZE), s.LyricsFontSize.round() as i32);
        set_checked(st.ctrl(ID_CHK_FONT_BOLD), s.LyricsFontBold);
        set_checked(st.ctrl(ID_CHK_FONT_ITALIC), s.LyricsFontItalic);
        set_combo_idx(
            st.ctrl(ID_CMB_TEXT_ALIGN),
            match s.LyricsTextAlignment {
                LyricsTextAlignment::Left => 1,
                LyricsTextAlignment::Right => 2,
                LyricsTextAlignment::Split => 3,
                _ => 0,
            },
        );
        set_slider(st.ctrl(ID_SLD_CHAR_SPACING), s.LyricsCharacterSpacingPercent);
        set_slider(st.ctrl(ID_SLD_LINE_GAP), s.LyricsLineGapPercent);
        set_checked(st.ctrl(ID_CHK_SHADOW), s.LyricsTextShadowEnabled);
        set_slider(st.ctrl(ID_SLD_UNSUNG), s.LyricsUnsungOpacityPercent);
        set_text(st.ctrl(ID_EDT_COLOR), &s.LyricsTextColor);

        set_checked(st.ctrl(ID_CHK_COVER), s.LyricsCoverArtEnabled);
        set_checked(st.ctrl(ID_CHK_TRACK_BLOCK), s.LyricsTrackInfoBlockEnabled);
        set_slider(st.ctrl(ID_SLD_TRACK_WIDTH), s.LyricsTrackInfoWidthDip.round() as i32);
        set_combo_idx(
            st.ctrl(ID_CMB_TRACK_FONT),
            resolve_track_font_idx(s.LyricsTrackInfoFontFamily.as_deref()),
        );
        set_checked(st.ctrl(ID_CHK_TRACK_BOLD), s.LyricsTrackInfoFontBold);
        set_checked(st.ctrl(ID_CHK_TRACK_ITALIC), s.LyricsTrackInfoFontItalic);
        set_slider(st.ctrl(ID_SLD_TRACK_SCALE), s.LyricsTrackInfoFontScalePercent.round() as i32);
        set_checked(st.ctrl(ID_CHK_TRACK_SHADOW), s.LyricsTrackInfoTextShadowEnabled);
        set_text(st.ctrl(ID_EDT_TRACK_COLOR), &s.LyricsTrackInfoTextColor);

        set_checked(st.ctrl(ID_CHK_FIXED_WIDTH), s.LyricsFixedWidthEnabled);
        set_slider(st.ctrl(ID_SLD_FIXED_WIDTH), s.LyricsFixedWidthDip);
        set_slider(st.ctrl(ID_SLD_MAX_WIDTH), s.LyricsMaxWidthDip.round() as i32);
        set_combo_idx(
            st.ctrl(ID_CMB_BAR_ALIGN),
            match s.LyricsBarAlignment {
                LyricsBarAlignment::Left => 0,
                LyricsBarAlignment::Right => 2,
                _ => 1,
            },
        );
        set_slider(st.ctrl(ID_SLD_OFFSET), s.TaskbarOffsetDip.round() as i32);

        for (idx, (src_id, _)) in SOURCE_ITEMS.iter().enumerate() {
            let checked = match &s.LyricsSource.EnabledSourceIds {
                None => true,
                Some(ids) => ids.iter().any(|id| id == src_id),
            };
            set_checked(st.ctrl(ID_CHK_SOURCE_BASE + idx as u16), checked);
        }
        set_combo_idx(
            st.ctrl(ID_CMB_STRICTNESS),
            match s.LyricsMatchStrictness {
                LyricsMatchStrictness::Lenient => 0,
                LyricsMatchStrictness::Strict => 2,
                _ => 1,
            },
        );
        set_checked(st.ctrl(ID_CHK_INFO_FILTER), s.LyricsInfoLineFilterEnabled);
        set_checked(st.ctrl(ID_CHK_ALLOW_BROWSER), s.AllowBrowserAndVideoLyrics);
        set_text(st.ctrl(ID_EDT_SEPARATORS), &s.LyricsArtistSeparators);

        set_combo_idx(
            st.ctrl(ID_CMB_FRAME_RATE),
            match s.LyricsFrameRate.normalized() {
                LyricsFrameRate::Eco => 0,
                LyricsFrameRate::Standard => 1,
                LyricsFrameRate::Smooth => 2,
                LyricsFrameRate::HighRefresh => 3,
                _ => 4,
            },
        );
        set_checked(st.ctrl(ID_CHK_STARTUP), startup_on);

        update_value_labels_inner(st);
        repaint_color_previews_inner(st);
        st.loading = false;
    });
}

fn apply_from_ui(property_name: Option<&str>) {
    let mut should_broadcast = false;
    let mut updated_settings = settings_store::current();

    ACTIVE_SETTINGS.with(|cell| {
        let mut guard = cell.borrow_mut();
        let Some(st) = guard.as_mut() else {
            return;
        };
        if st.loading {
            return;
        }
        should_broadcast = true;

        updated_settings.LyricsEnabled = is_checked(st.ctrl(ID_CHK_ENABLED));
        updated_settings.TwoLineLyricsEnabled = is_checked(st.ctrl(ID_CHK_TWO_LINE));
        updated_settings.LyricsSecondaryLine = match get_combo_idx(st.ctrl(ID_CMB_SECONDARY)) {
            1 => LyricsSecondaryLineSettings {
                Order: Some(vec![
                    LyricsSecondaryLineMode::Romanization,
                    LyricsSecondaryLineMode::Translation,
                    LyricsSecondaryLineMode::NextLine,
                ]),
            },
            2 => LyricsSecondaryLineSettings {
                Order: Some(vec![
                    LyricsSecondaryLineMode::NextLine,
                    LyricsSecondaryLineMode::Translation,
                    LyricsSecondaryLineMode::Romanization,
                ]),
            },
            _ => LyricsSecondaryLineSettings::default(),
        };
        updated_settings.LyricsSyllableHighlightEnabled = is_checked(st.ctrl(ID_CHK_SYLLABLE));
        updated_settings.LyricsProgressBarEnabled = is_checked(st.ctrl(ID_CHK_PROGRESS));
        updated_settings.LyricsMouseControlEnabled = is_checked(st.ctrl(ID_CHK_MOUSE_CTRL));
        updated_settings.LyricsShowTrackInfoWhenNoLyrics = is_checked(st.ctrl(ID_CHK_NO_LYRICS_INFO));
        updated_settings.LyricsChineseConversion = match get_combo_idx(st.ctrl(ID_CMB_CONVERSION)) {
            1 => LyricsChineseConversionMode::SimplifiedToTraditional,
            2 => LyricsChineseConversionMode::TraditionalToSimplified,
            _ => LyricsChineseConversionMode::None,
        };

        let typed_font = get_text(st.ctrl(ID_CMB_FONT_FAMILY)).trim().to_string();
        updated_settings.FontFamily = if typed_font.is_empty() || typed_font == SYSTEM_DEFAULT_FONT_LABEL {
            None
        } else {
            Some(typed_font)
        };
        updated_settings.LyricsFontSize = get_slider(st.ctrl(ID_SLD_FONT_SIZE)) as f64;
        updated_settings.LyricsFontBold = is_checked(st.ctrl(ID_CHK_FONT_BOLD));
        updated_settings.LyricsFontItalic = is_checked(st.ctrl(ID_CHK_FONT_ITALIC));
        updated_settings.LyricsTextAlignment = match get_combo_idx(st.ctrl(ID_CMB_TEXT_ALIGN)) {
            1 => LyricsTextAlignment::Left,
            2 => LyricsTextAlignment::Right,
            3 => LyricsTextAlignment::Split,
            _ => LyricsTextAlignment::Center,
        };
        updated_settings.LyricsCharacterSpacingPercent = get_slider(st.ctrl(ID_SLD_CHAR_SPACING));
        updated_settings.LyricsLineGapPercent = get_slider(st.ctrl(ID_SLD_LINE_GAP));
        updated_settings.LyricsTextShadowEnabled = is_checked(st.ctrl(ID_CHK_SHADOW));
        updated_settings.LyricsUnsungOpacityPercent = get_slider(st.ctrl(ID_SLD_UNSUNG));

        let color_str = get_text(st.ctrl(ID_EDT_COLOR)).trim().to_string();
        if parse_hex_colorref(&color_str).is_some() {
            updated_settings.LyricsTextColor = color_str;
        }

        updated_settings.LyricsCoverArtEnabled = is_checked(st.ctrl(ID_CHK_COVER));
        updated_settings.LyricsTrackInfoBlockEnabled = is_checked(st.ctrl(ID_CHK_TRACK_BLOCK));
        let raw_tw = get_slider(st.ctrl(ID_SLD_TRACK_WIDTH));
        let norm_tw = if raw_tw <= 0 {
            0
        } else {
            raw_tw.clamp(track_info_width::MINIMUM as i32, track_info_width::MAXIMUM as i32)
        };
        if norm_tw != raw_tw {
            set_slider(st.ctrl(ID_SLD_TRACK_WIDTH), norm_tw);
        }
        updated_settings.LyricsTrackInfoWidthDip = norm_tw as f64;

        let tf_idx = get_combo_idx(st.ctrl(ID_CMB_TRACK_FONT));
        updated_settings.LyricsTrackInfoFontFamily = if tf_idx > 0 {
            FONT_CANDIDATES.get(tf_idx - 1).map(|s| (*s).to_string())
        } else {
            None
        };
        updated_settings.LyricsTrackInfoFontBold = is_checked(st.ctrl(ID_CHK_TRACK_BOLD));
        updated_settings.LyricsTrackInfoFontItalic = is_checked(st.ctrl(ID_CHK_TRACK_ITALIC));
        updated_settings.LyricsTrackInfoFontScalePercent = get_slider(st.ctrl(ID_SLD_TRACK_SCALE)) as f64;
        updated_settings.LyricsTrackInfoTextShadowEnabled = is_checked(st.ctrl(ID_CHK_TRACK_SHADOW));

        let tcolor = get_text(st.ctrl(ID_EDT_TRACK_COLOR)).trim().to_string();
        if tcolor.is_empty() || parse_hex_colorref(&tcolor).is_some() {
            updated_settings.LyricsTrackInfoTextColor = tcolor;
        }

        updated_settings.LyricsFixedWidthEnabled = is_checked(st.ctrl(ID_CHK_FIXED_WIDTH));
        updated_settings.LyricsFixedWidthDip = get_slider(st.ctrl(ID_SLD_FIXED_WIDTH));
        updated_settings.LyricsMaxWidthDip = get_slider(st.ctrl(ID_SLD_MAX_WIDTH)) as f64;
        updated_settings.LyricsBarAlignment = match get_combo_idx(st.ctrl(ID_CMB_BAR_ALIGN)) {
            0 => LyricsBarAlignment::Left,
            2 => LyricsBarAlignment::Right,
            _ => LyricsBarAlignment::Center,
        };
        updated_settings.TaskbarOffsetDip = get_slider(st.ctrl(ID_SLD_OFFSET)) as f64;

        let checked_sources: Vec<String> = SOURCE_ITEMS
            .iter()
            .enumerate()
            .filter_map(|(idx, (id, _))| {
                is_checked(st.ctrl(ID_CHK_SOURCE_BASE + idx as u16)).then(|| (*id).to_string())
            })
            .collect();
        updated_settings.LyricsSource = LyricsSourceSettings {
            EnabledSourceIds: if checked_sources.len() == SOURCE_ITEMS.len() {
                None
            } else {
                Some(checked_sources)
            },
        };

        updated_settings.LyricsMatchStrictness = match get_combo_idx(st.ctrl(ID_CMB_STRICTNESS)) {
            0 => LyricsMatchStrictness::Lenient,
            2 => LyricsMatchStrictness::Strict,
            _ => LyricsMatchStrictness::Balanced,
        };
        updated_settings.LyricsInfoLineFilterEnabled = is_checked(st.ctrl(ID_CHK_INFO_FILTER));
        updated_settings.AllowBrowserAndVideoLyrics = is_checked(st.ctrl(ID_CHK_ALLOW_BROWSER));
        updated_settings.LyricsArtistSeparators = get_text(st.ctrl(ID_EDT_SEPARATORS));

        updated_settings.LyricsFrameRate = match get_combo_idx(st.ctrl(ID_CMB_FRAME_RATE)) {
            0 => LyricsFrameRate::Eco,
            1 => LyricsFrameRate::Standard,
            2 => LyricsFrameRate::Smooth,
            3 => LyricsFrameRate::HighRefresh,
            _ => LyricsFrameRate::Max,
        };

        update_value_labels_inner(st);
        repaint_color_previews_inner(st);
    });

    if should_broadcast {
        settings_store::apply(updated_settings, property_name);
        crate::app::on_settings_applied(property_name);
    }
}

fn update_value_labels_inner(st: &SettingsWindowState) {
    set_text(st.ctrl(ID_LBL_FONT_SIZE), &get_slider(st.ctrl(ID_SLD_FONT_SIZE)).to_string());
    set_text(st.ctrl(ID_LBL_CHAR_SPACING), &format!("{}%", get_slider(st.ctrl(ID_SLD_CHAR_SPACING))));
    set_text(st.ctrl(ID_LBL_LINE_GAP), &format!("{}%", get_slider(st.ctrl(ID_SLD_LINE_GAP))));
    set_text(st.ctrl(ID_LBL_UNSUNG), &format!("{}%", get_slider(st.ctrl(ID_SLD_UNSUNG))));
    let tw = get_slider(st.ctrl(ID_SLD_TRACK_WIDTH));
    let tw_text = if tw <= 0 {
        "自适应".to_string()
    } else {
        format!("{tw} px")
    };
    set_text(st.ctrl(ID_LBL_TRACK_WIDTH), &tw_text);
    set_text(st.ctrl(ID_LBL_TRACK_SCALE), &format!("{}%", get_slider(st.ctrl(ID_SLD_TRACK_SCALE))));
    set_text(st.ctrl(ID_LBL_FIXED_WIDTH), &format!("{} px", get_slider(st.ctrl(ID_SLD_FIXED_WIDTH))));
    set_text(st.ctrl(ID_LBL_MAX_WIDTH), &format!("{} px", get_slider(st.ctrl(ID_SLD_MAX_WIDTH))));
    set_text(st.ctrl(ID_LBL_OFFSET), &format!("{} px", get_slider(st.ctrl(ID_SLD_OFFSET))));
}

fn repaint_color_previews_inner(st: &SettingsWindowState) {
    for id in [ID_PRV_COLOR, ID_PRV_TRACK_COLOR] {
        let h = st.ctrl(id);
        if !h.is_invalid() {
            unsafe {
                let _ = windows::Win32::Graphics::Gdi::InvalidateRect(Some(h), None, true);
            }
        }
    }
}

fn set_status(text: &str) {
    ACTIVE_SETTINGS.with(|cell| {
        if let Some(st) = cell.borrow().as_ref() {
            set_text(st.ctrl(ID_LBL_STATUS), text);
        }
    });
}

fn handle_startup_toggle() {
    let (skip, desired) = ACTIVE_SETTINGS.with(|cell| {
        let guard = cell.borrow();
        match guard.as_ref() {
            Some(st) if !st.loading && !st.reverting_startup => {
                (false, is_checked(st.ctrl(ID_CHK_STARTUP)))
            }
            _ => (true, false),
        }
    });
    if skip {
        return;
    }

    match startup::try_set_enabled(desired) {
        Ok(()) => set_status(if desired {
            "已写入登录启动项：下次登录 Windows 将自动启动。"
        } else {
            "已从登录启动项移除。"
        }),
        Err(err) => {
            set_status(&format!("设置开机自启失败：{err}"));
            ACTIVE_SETTINGS.with(|cell| {
                if let Some(st) = cell.borrow_mut().as_mut() {
                    st.reverting_startup = true;
                    set_checked(st.ctrl(ID_CHK_STARTUP), !desired);
                    st.reverting_startup = false;
                }
            });
        }
    }
}

unsafe extern "system" fn settings_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let handled = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| -> Option<LRESULT> {
        match msg {
            WM_CLOSE => {
                let _ = DestroyWindow(hwnd);
                Some(LRESULT(0))
            }
            WM_DESTROY => {
                ACTIVE_SETTINGS.with(|cell| {
                    if let Some(st) = cell.borrow_mut().take() {
                        let _ = DeleteObject(st.font_regular.into());
                        let _ = DeleteObject(st.font_bold.into());
                        let _ = DeleteObject(st.bg_brush.into());
                        let _ = DeleteObject(st.card_brush.into());
                    }
                });
                Some(LRESULT(0))
            }
            WM_CTLCOLORSTATIC | WM_CTLCOLORBTN => {
                let hdc = HDC(wparam.0 as *mut c_void);
                SetBkMode(hdc, TRANSPARENT);
                SetTextColor(hdc, COLORREF(0x001E1E1E));
                let brush = ACTIVE_SETTINGS.with(|cell| {
                    cell.borrow()
                        .as_ref()
                        .map(|s| s.bg_brush)
                        .unwrap_or_default()
                });
                Some(LRESULT(brush.0 as isize))
            }
            WM_DRAWITEM => {
                let dis = &*(lparam.0 as *const DRAWITEMSTRUCT);
                let id = dis.CtlID as u16;
                draw_color_box(dis, id);
                Some(LRESULT(1))
            }
            WM_HSCROLL => {
                let prop = ACTIVE_SETTINGS.with(|cell| {
                    let mut guard = cell.borrow_mut();
                    let st = guard.as_mut()?;
                    let slider_hwnd = HWND(lparam.0 as *mut c_void);
                    let id = st
                        .controls
                        .iter()
                        .find_map(|(&k, &v)| (v == slider_hwnd).then_some(k))?;
                    let _ = id;
                    update_value_labels_inner(st);
                    Some(None::<&'static str>)
                });
                if let Some(p) = prop {
                    apply_from_ui(p);
                }
                Some(LRESULT(0))
            }
            WM_COMMAND => {
                let id = (wparam.0 & 0xFFFF) as u16;
                let code = ((wparam.0 >> 16) & 0xFFFF) as u32;
                on_command(hwnd, id, code);
                Some(LRESULT(0))
            }
            _ => None,
        }
    }));

    match handled {
        Ok(Some(res)) => res,
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

fn on_command(hwnd: HWND, id: u16, code: u32) {
    match id {
        i if (ID_NAV_BASE..ID_NAV_BASE + 6).contains(&i) && code == BN_CLICKED => {
            switch_page((i - ID_NAV_BASE) as usize);
        }
        ID_BTN_CLOSE if code == BN_CLICKED => {
            unsafe {
                let _ = DestroyWindow(hwnd);
            }
        }
        ID_BTN_RESET if code == BN_CLICKED => {
            settings_store::apply(AppSettings::default(), None);
            load_from_settings();
            crate::app::on_settings_applied(None);
            set_status("已恢复默认设置。");
        }
        ID_BTN_REDOCK if code == BN_CLICKED => {
            crate::app::on_tray_command(tray::TrayCommand::Redock);
            set_status("已重新查找任务栏并停靠。");
        }
        ID_BTN_OPEN_FOLDER if code == BN_CLICKED => {
            let dir = settings_store::directory();
            let file = WideStr::new(&dir.to_string_lossy());
            let verb = WideStr::new("open");
            unsafe {
                let _ = ShellExecuteW(
                    None,
                    verb.as_pcwstr(),
                    file.as_pcwstr(),
                    windows::core::PCWSTR::null(),
                    windows::core::PCWSTR::null(),
                    SW_SHOWNORMAL,
                );
            }
        }
        ID_CHK_STARTUP if code == BN_CLICKED => handle_startup_toggle(),
        i if (ID_LYRIC_SWATCH_BASE..ID_LYRIC_SWATCH_BASE + 9).contains(&i) && code == BN_CLICKED => {
            let (_, hex) = COLOR_PRESETS[(i - ID_LYRIC_SWATCH_BASE) as usize];
            ACTIVE_SETTINGS.with(|cell| {
                if let Some(st) = cell.borrow().as_ref() {
                    set_text(st.ctrl(ID_EDT_COLOR), hex);
                }
            });
            apply_from_ui(None);
        }
        i if (ID_TRACK_SWATCH_BASE..ID_TRACK_SWATCH_BASE + 9).contains(&i) && code == BN_CLICKED => {
            let (_, hex) = COLOR_PRESETS[(i - ID_TRACK_SWATCH_BASE) as usize];
            ACTIVE_SETTINGS.with(|cell| {
                if let Some(st) = cell.borrow().as_ref() {
                    set_text(st.ctrl(ID_EDT_TRACK_COLOR), hex);
                }
            });
            apply_from_ui(None);
        }
        ID_CHK_ENABLED if code == BN_CLICKED => apply_from_ui(Some("LyricsEnabled")),
        i if (ID_CHK_SOURCE_BASE..ID_CHK_SOURCE_BASE + 6).contains(&i) && code == BN_CLICKED => {
            apply_from_ui(Some("LyricsSource"));
        }
        ID_CMB_STRICTNESS if code == CBN_SELCHANGE => apply_from_ui(Some("LyricsMatchStrictness")),
        ID_CHK_INFO_FILTER if code == BN_CLICKED => apply_from_ui(Some("LyricsInfoLineFilterEnabled")),
        ID_CHK_ALLOW_BROWSER if code == BN_CLICKED => apply_from_ui(Some("AllowBrowserAndVideoLyrics")),
        ID_EDT_SEPARATORS if code == EN_KILLFOCUS => apply_from_ui(Some("LyricsArtistSeparators")),
        ID_CMB_FONT_FAMILY if code == CBN_SELCHANGE || code == CBN_KILLFOCUS => apply_from_ui(None),
        ID_EDT_COLOR | ID_EDT_TRACK_COLOR if code == EN_CHANGE => apply_from_ui(None),
        _ if code == BN_CLICKED || code == CBN_SELCHANGE => apply_from_ui(None),
        _ => {}
    }
}

unsafe fn draw_color_box(dis: &DRAWITEMSTRUCT, id: u16) {
    let color = if (ID_LYRIC_SWATCH_BASE..ID_LYRIC_SWATCH_BASE + 9).contains(&id) {
        parse_hex_colorref(COLOR_PRESETS[(id - ID_LYRIC_SWATCH_BASE) as usize].1)
    } else if (ID_TRACK_SWATCH_BASE..ID_TRACK_SWATCH_BASE + 9).contains(&id) {
        parse_hex_colorref(COLOR_PRESETS[(id - ID_TRACK_SWATCH_BASE) as usize].1)
    } else if id == ID_PRV_COLOR {
        ACTIVE_SETTINGS.with(|c| {
            c.borrow()
                .as_ref()
                .and_then(|st| parse_hex_colorref(&get_text(st.ctrl(ID_EDT_COLOR))))
        })
    } else if id == ID_PRV_TRACK_COLOR {
        ACTIVE_SETTINGS.with(|c| {
            c.borrow()
                .as_ref()
                .and_then(|st| parse_hex_colorref(&get_text(st.ctrl(ID_EDT_TRACK_COLOR))))
        })
    } else {
        None
    };

    let fill_brush = match color {
        Some(c) => CreateSolidBrush(c),
        None => CreateSolidBrush(COLORREF(0x00F3F3F3)),
    };
    let border_brush = CreateSolidBrush(COLORREF(0x008C8C8C));
    let mut rc = dis.rcItem;
    let _ = GetClientRect(dis.hwndItem, &mut rc);
    FillRect(dis.hDC, &rc, fill_brush);
    FrameRect(dis.hDC, &rc, border_brush);
    let _ = DeleteObject(fill_brush.into());
    let _ = DeleteObject(border_brush.into());
}

fn parse_hex_colorref(input: &str) -> Option<COLORREF> {
    let hex = input.trim().trim_start_matches('#');
    let rgb = match hex.len() {
        6 => u32::from_str_radix(hex, 16).ok()?,
        8 => u32::from_str_radix(&hex[2..], 16).ok()?,
        3 => {
            let mut chars = hex.chars();
            let r = chars.next()?.to_digit(16)?;
            let g = chars.next()?.to_digit(16)?;
            let b = chars.next()?.to_digit(16)?;
            ((r * 17) << 16) | ((g * 17) << 8) | (b * 17)
        }
        _ => return None,
    };
    let r = (rgb >> 16) & 0xFF;
    let g = (rgb >> 8) & 0xFF;
    let b = rgb & 0xFF;
    Some(COLORREF((b << 16) | (g << 8) | r))
}

fn set_checked(hwnd: HWND, checked: bool) {
    unsafe {
        SendMessageW(
            hwnd,
            BM_SETCHECK,
            Some(WPARAM(if checked { BST_CHECKED } else { BST_UNCHECKED })),
            Some(LPARAM(0)),
        );
    }
}

fn is_checked(hwnd: HWND) -> bool {
    unsafe { SendMessageW(hwnd, BM_GETCHECK, Some(WPARAM(0)), Some(LPARAM(0))).0 as usize == BST_CHECKED }
}

fn set_combo_idx(hwnd: HWND, idx: usize) {
    unsafe {
        SendMessageW(hwnd, CB_SETCURSEL, Some(WPARAM(idx)), Some(LPARAM(0)));
    }
}

fn get_combo_idx(hwnd: HWND) -> usize {
    let raw = unsafe { SendMessageW(hwnd, CB_GETCURSEL, Some(WPARAM(0)), Some(LPARAM(0))).0 };
    if raw < 0 { 0 } else { raw as usize }
}

fn set_slider(hwnd: HWND, pos: i32) {
    unsafe {
        SendMessageW(hwnd, TBM_SETPOS, Some(WPARAM(1)), Some(LPARAM(pos as isize)));
    }
}

fn get_slider(hwnd: HWND) -> i32 {
    unsafe { SendMessageW(hwnd, TBM_GETPOS, Some(WPARAM(0)), Some(LPARAM(0))).0 as i32 }
}

fn set_text(hwnd: HWND, text: &str) {
    let w = WideStr::new(text);
    unsafe {
        let _ = SetWindowTextW(hwnd, w.as_pcwstr());
    }
}

fn get_text(hwnd: HWND) -> String {
    let len = unsafe { GetWindowTextLengthW(hwnd) };
    if len <= 0 {
        return String::new();
    }
    let mut buf = vec![0u16; (len as usize) + 1];
    let n = unsafe { GetWindowTextW(hwnd, &mut buf) };
    String::from_utf16_lossy(&buf[..n.max(0) as usize])
}

fn resolve_secondary_idx(order: &[LyricsSecondaryLineMode]) -> usize {
    if order.len() >= 3
        && order[0] == LyricsSecondaryLineMode::Romanization
        && order[1] == LyricsSecondaryLineMode::Translation
        && order[2] == LyricsSecondaryLineMode::NextLine
    {
        1
    } else if order.len() >= 3
        && order[0] == LyricsSecondaryLineMode::NextLine
        && order[1] == LyricsSecondaryLineMode::Translation
        && order[2] == LyricsSecondaryLineMode::Romanization
    {
        2
    } else {
        0
    }
}

fn resolve_track_font_idx(family: Option<&str>) -> usize {
    let Some(f) = family.map(str::trim).filter(|s| !s.is_empty()) else {
        return 0;
    };
    FONT_CANDIDATES
        .iter()
        .position(|c| c.eq_ignore_ascii_case(f))
        .map_or(0, |i| i + 1)
}
