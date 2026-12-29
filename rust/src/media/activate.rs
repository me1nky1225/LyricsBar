//! 单击歌词栏激活正在播放的播放器，对应 C# 版 `PlayerActivationService`。

use std::collections::HashSet;
use std::path::Path;
use std::time::{Duration, Instant};

use windows::core::{BOOL, PCWSTR};
use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM, RECT};
use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_ALL, COINIT_APARTMENTTHREADED};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::Threading::{
    AttachThreadInput, GetCurrentThreadId, OpenProcess, QueryFullProcessImageNameW,
    PROCESS_NAME_FORMAT, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::UI::Shell::{ApplicationActivationManager, IApplicationActivationManager, ShellExecuteW, AO_NONE};
use windows::Win32::UI::WindowsAndMessaging::{
    BringWindowToTop, EnumWindows, GetClassNameW, GetForegroundWindow, GetWindowLongPtrW,
    GetWindowRect, GetWindowTextW, GetWindowThreadProcessId, IsIconic, IsWindowVisible,
    SetForegroundWindow, ShowWindowAsync, SwitchToThisWindow, GWL_EXSTYLE, SW_RESTORE, SW_SHOW,
    SW_SHOWNORMAL, WS_EX_TOOLWINDOW,
};

use crate::log;
use crate::util::{wide_to_string, WideStr};

const RESTORE_BUDGET: Duration = Duration::from_millis(120);

const TOKEN_TO_PROCESS: &[(&str, &str)] = &[
    ("cloudmusic", "cloudmusic"),
    ("netease", "cloudmusic"),
    ("163music", "cloudmusic"),
    ("qqmusic", "QQMusic"),
    ("kugou", "KuGou"),
    ("kgmusic", "KuGou"),
    ("sodamusic", "SodaMusic"),
    ("spotify", "Spotify"),
    ("chrome", "chrome"),
    ("msedge", "msedge"),
    ("microsoftedge", "msedge"),
    ("firefox", "firefox"),
    ("vlc", "vlc"),
    ("potplayer", "PotPlayerMini64"),
    ("daum", "PotPlayerMini64"),
    ("zunemusic", "Music.UI"),
    ("media.player", "wmplayer"),
    ("wmplayer", "wmplayer"),
    ("mpv", "mpv"),
    ("foobar", "foobar2000"),
];

const HELPER_WINDOW_CLASSES: &[&str] = &[
    "Chrome_WidgetWin_0",
    "Chrome_RenderWidgetHostHWND",
    "Intermediate D3D Window",
    "MSCTFIME UI",
    "Default IME",
    "GDI+ Hook Window Class",
];

const SINGLE_INSTANCE_PLAYERS: &[&str] = &[
    "cloudmusic",
    "qqmusic",
    "kugou",
    "sodamusic",
    "spotify",
    "music.ui",
    "wmplayer",
    "foobar2000",
];

pub fn try_activate(source_id: &str) -> bool {
    let trimmed = source_id.trim();
    if trimmed.is_empty() {
        log::info(
            log::category::TRANSPORT,
            "单击歌词栏：这一条媒体会话没有可识别的来源标识，无法打开播放器。",
        );
        return false;
    }

    let candidates = resolve_process_name_candidates(trimmed);
    if candidates.is_empty() {
        log::info(
            log::category::TRANSPORT,
            "单击歌词栏：这一条媒体会话没有可识别的来源标识，无法打开播放器。",
        );
        return false;
    }

    let t0 = Instant::now();
    let pids = collect_matching_pids(&candidates);
    let t_collect = t0.elapsed().as_millis();

    let t1 = Instant::now();
    let window = if pids.is_empty() {
        None
    } else {
        find_best_window(&pids)
    };
    let t_pick = t1.elapsed().as_millis();

    let win_desc = window.map(describe_window).unwrap_or_default();
    let mut timings = format!("进程 {t_collect} ms + 挑窗口 {t_pick} ms");
    if !win_desc.is_empty() {
        timings.push_str(&format!("（{win_desc}）"));
    }

    if window.is_none() && !pids.is_empty() && try_relaunch(&pids) {
        log::info(
            log::category::TRANSPORT,
            format!(
                "单击歌词栏：播放器进程在，但已经没有像样的窗口，已重新启动一次把它叫回来（{}；{}）。",
                candidates.join("/"),
                timings
            ),
        );
        return true;
    }

    if let Some(hwnd) = window {
        let hidden = unsafe { !IsWindowVisible(hwnd).as_bool() };
        let iconic = unsafe { IsIconic(hwnd).as_bool() };

        let t2 = Instant::now();
        if iconic {
            unsafe {
                let _ = ShowWindowAsync(hwnd, SW_RESTORE);
            }
            wait_until_restored(hwnd, RESTORE_BUDGET);
        } else if hidden {
            unsafe {
                let _ = ShowWindowAsync(hwnd, SW_SHOW);
            }
        }
        let t_restore = t2.elapsed().as_millis();
        timings.push_str(&format!(" + 还原 {t_restore} ms"));

        if try_take_foreground(hwnd) {
            log::info(
                log::category::TRANSPORT,
                if hidden {
                    format!(
                        "单击歌词栏：播放器原先藏在托盘里，已把窗口重新显示并叫到前台（进程 {}；{}）。",
                        candidates.join("/"),
                        timings
                    )
                } else {
                    format!(
                        "单击歌词栏：已把播放器窗口叫到前台（进程 {}；{}）。",
                        candidates.join("/"),
                        timings
                    )
                },
            );
            return true;
        }

        unsafe { SwitchToThisWindow(hwnd, true) };
        log::info(
            log::category::TRANSPORT,
            format!(
                "单击歌词栏：已通过 SwitchToThisWindow 切换到播放器（进程 {}；{}）。",
                candidates.join("/"),
                timings
            ),
        );
        return true;
    }

    if try_activate_packaged(trimmed) {
        log::info(
            log::category::TRANSPORT,
            format!("单击歌词栏：已按 AUMID 激活打包应用（{trimmed}）。"),
        );
        return true;
    }

    log::info(
        log::category::TRANSPORT,
        format!("单击歌词栏：没找到对应的播放器进程（{trimmed}），什么也没打开。"),
    );
    false
}

pub fn resolve_process_name_candidates(source_id: &str) -> Vec<String> {
    let text = source_id.trim();
    if text.is_empty() {
        return Vec::new();
    }

    let mut names: Vec<String> = Vec::new();
    let add = |names: &mut Vec<String>, candidate: &str| {
        let mut name = candidate.trim();
        if name.len() >= 4 && name[name.len() - 4..].eq_ignore_ascii_case(".exe") {
            name = &name[..name.len() - 4];
        }
        if name.is_empty() || name.contains('\\') || name.contains('/') || name.contains('*') {
            return;
        }
        if !names.iter().any(|e| e.eq_ignore_ascii_case(name)) {
            names.push(name.to_string());
        }
    };

    let bang = text.rfind('!');
    let pre_bang = bang.map_or(text, |idx| &text[..idx]);
    let pre_bang_is_exe =
        pre_bang.len() >= 4 && pre_bang[pre_bang.len() - 4..].eq_ignore_ascii_case(".exe");

    if pre_bang.contains('\\') || pre_bang.contains('/') {
        if let Some(file_name) = Path::new(pre_bang).file_name().and_then(|s| s.to_str()) {
            add(&mut names, file_name);
        }
    } else {
        add(&mut names, pre_bang);
    }

    let lower = text.to_lowercase();
    for &(token, proc_name) in TOKEN_TO_PROCESS {
        if lower.contains(token) {
            add(&mut names, proc_name);
        }
    }

    if let Some(b) = bang {
        if !pre_bang_is_exe && b + 1 < text.len() {
            add(&mut names, &text[b + 1..]);
        }
    }

    names
}

fn collect_matching_pids(candidates: &[String]) -> HashSet<u32> {
    let mut pids = HashSet::new();
    let Ok(snap) = (unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) }) else {
        return pids;
    };

    let mut entry = PROCESSENTRY32W {
        dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
        ..Default::default()
    };

    let mut ok = unsafe { Process32FirstW(snap, &mut entry).is_ok() };
    while ok {
        let exe_name = wide_to_string(&entry.szExeFile);
        let stem = exe_name
            .strip_suffix(".exe")
            .or_else(|| exe_name.strip_suffix(".EXE"))
            .unwrap_or(&exe_name);
        if candidates.iter().any(|c| c.eq_ignore_ascii_case(stem)) {
            pids.insert(entry.th32ProcessID);
        }
        ok = unsafe { Process32NextW(snap, &mut entry).is_ok() };
    }

    unsafe {
        let _ = CloseHandle(snap);
    }
    pids
}

struct EnumWindowState<'a> {
    pids: &'a HashSet<u32>,
    best: Option<HWND>,
    best_score: i64,
}

unsafe extern "system" fn enum_window_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
    let state = &mut *(lparam.0 as *mut EnumWindowState<'_>);
    let mut pid = 0u32;
    let tid = GetWindowThreadProcessId(hwnd, Some(&mut pid));
    if tid == 0 || !state.pids.contains(&pid) {
        return BOOL(1);
    }

    let ex_style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
    if (ex_style & WS_EX_TOOLWINDOW.0) != 0 {
        return BOOL(1);
    }

    if !is_panel_candidate(hwnd) {
        return BOOL(1);
    }

    let mut rect = RECT::default();
    if GetWindowRect(hwnd, &mut rect).is_err() {
        return BOOL(1);
    }
    let width = rect.right - rect.left;
    let height = rect.bottom - rect.top;
    if width < 120 || height < 60 {
        return BOOL(1);
    }

    let visible = IsWindowVisible(hwnd).as_bool();
    let score = if visible { 1i64 << 40 } else { 0 } + (width as i64) * (height as i64);
    if score > state.best_score {
        state.best_score = score;
        state.best = Some(hwnd);
    }
    BOOL(1)
}

fn find_best_window(pids: &HashSet<u32>) -> Option<HWND> {
    let mut state = EnumWindowState {
        pids,
        best: None,
        best_score: i64::MIN,
    };
    let ptr = &mut state as *mut EnumWindowState<'_> as isize;
    unsafe {
        let _ = EnumWindows(Some(enum_window_proc), LPARAM(ptr));
    }
    state.best
}

unsafe fn is_panel_candidate(hwnd: HWND) -> bool {
    let mut title_buf = [0u16; 256];
    let title_len = GetWindowTextW(hwnd, &mut title_buf);
    if title_len <= 0 {
        return false;
    }
    let title = wide_to_string(&title_buf[..title_len as usize]);
    if title.trim().is_empty() {
        return false;
    }

    let mut class_buf = [0u16; 256];
    let class_len = GetClassNameW(hwnd, &mut class_buf);
    let class_name = if class_len > 0 {
        wide_to_string(&class_buf[..class_len as usize])
    } else {
        String::new()
    };
    !is_helper_window_class(&class_name)
}

pub fn is_helper_window_class(class_name: &str) -> bool {
    let trimmed = class_name.trim();
    HELPER_WINDOW_CLASSES
        .iter()
        .any(|c| c.eq_ignore_ascii_case(trimmed))
}

fn try_relaunch(pids: &HashSet<u32>) -> bool {
    for &pid in pids {
        let Some(path) = query_exe_path(pid) else {
            continue;
        };
        let stem = Path::new(&path)
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("");
        if !SINGLE_INSTANCE_PLAYERS
            .iter()
            .any(|p| p.eq_ignore_ascii_case(stem))
        {
            continue;
        }
        if !Path::new(&path).exists() {
            continue;
        }

        let file = WideStr::new(&path);
        let verb = WideStr::new("open");
        let res = unsafe {
            ShellExecuteW(
                None,
                verb.as_pcwstr(),
                file.as_pcwstr(),
                PCWSTR::null(),
                PCWSTR::null(),
                SW_SHOWNORMAL,
            )
        };
        if res.0 as isize > 32 {
            log::info(
                log::category::TRANSPORT,
                format!("播放器没有窗口，重新启动 {path}（单实例播放器会自己把面板叫回来）。"),
            );
            return true;
        }
    }
    false
}

fn query_exe_path(pid: u32) -> Option<String> {
    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buf = [0u16; 1024];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(
            handle,
            PROCESS_NAME_FORMAT(0),
            windows::core::PWSTR(buf.as_mut_ptr()),
            &mut len,
        )
        .is_ok();
        let _ = CloseHandle(handle);
        if ok && len > 0 {
            Some(wide_to_string(&buf[..len as usize]))
        } else {
            None
        }
    }
}

fn try_take_foreground(hwnd: HWND) -> bool {
    unsafe {
        if SetForegroundWindow(hwnd).as_bool() {
            return true;
        }

        let foreground = GetForegroundWindow();
        if foreground.is_invalid() {
            return false;
        }
        let fg_thread = GetWindowThreadProcessId(foreground, None);
        let self_thread = GetCurrentThreadId();
        if fg_thread == 0 || fg_thread == self_thread {
            return false;
        }

        let attached = AttachThreadInput(fg_thread, self_thread, true).as_bool();
        let _ = BringWindowToTop(hwnd);
        let ok = SetForegroundWindow(hwnd).as_bool();
        if attached {
            let _ = AttachThreadInput(fg_thread, self_thread, false);
        }
        ok
    }
}

fn wait_until_restored(hwnd: HWND, budget: Duration) {
    let deadline = Instant::now() + budget;
    while Instant::now() < deadline {
        if unsafe { !IsIconic(hwnd).as_bool() } {
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn describe_window(hwnd: HWND) -> String {
    unsafe {
        let mut class_buf = [0u16; 256];
        let class_len = GetClassNameW(hwnd, &mut class_buf).max(0) as usize;
        let mut title_buf = [0u16; 256];
        let title_len = GetWindowTextW(hwnd, &mut title_buf).max(0) as usize;

        let state = if IsIconic(hwnd).as_bool() {
            "最小化"
        } else if IsWindowVisible(hwnd).as_bool() {
            "可见"
        } else {
            "隐藏"
        };

        format!(
            "{}「{}」，{}",
            wide_to_string(&class_buf[..class_len]),
            wide_to_string(&title_buf[..title_len]),
            state
        )
    }
}

fn try_activate_packaged(source_id: &str) -> bool {
    if !source_id.contains('!') {
        return false;
    }
    unsafe {
        let com_ok = CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok();
        let mgr: Result<IApplicationActivationManager, _> =
            CoCreateInstance(&ApplicationActivationManager, None, CLSCTX_ALL);
        let activated = match mgr {
            Ok(m) => {
                let aumid = WideStr::new(source_id);
                m.ActivateApplication(aumid.as_pcwstr(), PCWSTR::null(), AO_NONE)
                    .is_ok()
            }
            Err(_) => false,
        };
        if com_ok {
            CoUninitialize();
        }
        activated
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_process_candidates_for_win32_and_packaged_ids() {
        assert_eq!(
            resolve_process_name_candidates(r"C:\Program Files\Netease\CloudMusic\cloudmusic.exe!App"),
            vec!["cloudmusic"]
        );
        assert_eq!(
            resolve_process_name_candidates("QQMusic.exe"),
            vec!["QQMusic"]
        );
        assert_eq!(
            resolve_process_name_candidates("Microsoft.ZuneMusic_8wekyb3d8bbwe!Microsoft.ZuneMusic"),
            vec![
                "Microsoft.ZuneMusic_8wekyb3d8bbwe",
                "Music.UI",
                "Microsoft.ZuneMusic"
            ]
        );
    }

    #[test]
    fn recognizes_chromium_helper_classes() {
        assert!(is_helper_window_class("Chrome_WidgetWin_0"));
        assert!(!is_helper_window_class("Chrome_WidgetWin_1"));
    }
}
