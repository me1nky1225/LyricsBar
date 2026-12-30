//! 组合根：启动顺序、消息循环、托盘命令分发。
//! 启动顺序本身是契约（交接文档 §9.1）：读设置 → 自启自愈 → `--diagnose` → `--render-preview`
//! → 单实例 → 找任务栏 → 建窗口 → 建托盘 → 媒体链路 → 裁剪器。

use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::{Mutex, MutexGuard};
use std::thread::ThreadId;

use once_cell::sync::OnceCell;
use windows::Win32::Foundation::{GetLastError, HANDLE, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::HiDpi::{
    SetProcessDpiAwareness, SetProcessDpiAwarenessContext,
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, PROCESS_PER_MONITOR_DPI_AWARE,
};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, GetMessageW, LoadCursorW, MessageBoxW, PostQuitMessage, SetCursor,
    TranslateMessage, IDC_HAND, MB_ICONWARNING, MB_OK, MSG, WM_APP, WM_LBUTTONDOWN, WM_LBUTTONUP,
    WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_PAINT, WM_SETCURSOR, WM_TIMER,
};

use crate::config::store as settings_store;
use crate::log;
use crate::util::WideStr;
use crate::win::bar_window::{
    self, BarWindow, FRAME_TIMER_ID, TRIMMER_TIMER_ID, WATCHDOG_TIMER_ID,
};
use crate::win::dock::{self, TaskbarTarget};
use crate::win::tray::{TrayCommand, TrayIcon};

mod coordinator;
mod host;
mod style;
pub mod trimmer;

const INSTANCE_MUTEX_NAME: &str = "Local\\LyricsBar.SingleInstance";
const WM_APP_SNAPSHOT_UPDATED: u32 = WM_APP + 10;
const WM_MOUSELEAVE: u32 = 0x02A3;
const WM_DISPLAYCHANGE: u32 = 0x007E;
const WM_DPICHANGED: u32 = 0x02E0;

pub struct AppContext {
    pub bar: Option<BarWindow>,
    pub tray: Option<TrayIcon>,
    pub host: Option<host::Host>,
    pub coordinator: Option<coordinator::Coordinator>,
    pub trimmer: Option<trimmer::WorkingSetTrimmer>,
    pub instance_mutex: Option<HANDLE>,
    pub no_dock: bool,
}

impl AppContext {
    fn new() -> Self {
        Self {
            bar: None,
            tray: None,
            host: None,
            coordinator: None,
            trimmer: None,
            instance_mutex: None,
            no_dock: false,
        }
    }
}

/// 上下文里装的是裸句柄，只在界面线程上被读写；`Send` 是为了让 `OnceCell<Mutex<…>>` 能放进静态。
struct SendContext(AppContext);

unsafe impl Send for SendContext {}

static CONTEXT: OnceCell<Mutex<SendContext>> = OnceCell::new();
static MAIN_THREAD: OnceCell<ThreadId> = OnceCell::new();

/// 只有界面线程会碰它（媒体与网络线程通过 `PostMessage` 投递结果），因此锁基本无竞争。
pub fn with_context<R>(f: impl FnOnce(&mut AppContext) -> R) -> R {
    let mutex = CONTEXT.get_or_init(|| Mutex::new(SendContext(AppContext::new())));
    let mut guard: MutexGuard<SendContext> = match mutex.lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    };
    f(&mut guard.0)
}

pub fn run() {
    enable_dpi_awareness();

    let args: Vec<String> = std::env::args().skip(1).collect();
    let no_dock = args
        .iter()
        .any(|argument| argument.eq_ignore_ascii_case("--no-dock"));

    log::init(settings_store::directory().join("lyricsbar.log"));
    settings_store::load();
    log::info(
        log::category::APP,
        format!(
            "LyricsBar 启动，设置文件 {}",
            settings_store::file_path().display()
        ),
    );

    crate::config::startup::sync_if_stale();

    // `--diagnose` 与 `--render-preview` 必须排在单实例检查之前，否则程序已经开着时自检会被静默吞掉。
    if crate::diag::diagnose::try_run(&args) {
        return;
    }
    if crate::diag::preview::try_run(&args) {
        return;
    }

    let instance_mutex = match create_single_instance() {
        Some(handle) => handle,
        None => return,
    };

    install_panic_hook();

    let target = if no_dock {
        None
    } else {
        match pick_taskbar() {
            Some(target) => Some(target),
            None => {
                log::error(log::category::APP, "未找到任何可停靠的任务栏窗口。");
                show_message_box(
                    "没有找到 Windows 任务栏窗口，歌词栏无法停靠。\n请确认 Explorer 正在运行后重试。",
                );
                return;
            }
        }
    };

    let bar = match BarWindow::create(target) {
        Ok(bar) => bar,
        Err(error) => {
            log::error(
                log::category::APP,
                format!("创建歌词栏窗口失败: {error}"),
            );
            release_instance(instance_mutex);
            return;
        }
    };

    let host = match host::Host::new() {
        Ok(host) => host,
        Err(error) => {
            log::error(
                log::category::APP,
                format!("创建歌词渲染器失败: {error}"),
            );
            bar.destroy();
            release_instance(instance_mutex);
            return;
        }
    };

    with_context(|context| {
        context.no_dock = no_dock;
        context.instance_mutex = Some(instance_mutex);
        context.trimmer = Some(trimmer::WorkingSetTrimmer::new());
        context.bar = Some(bar);
        context.host = Some(host);
        if let (Some(bar), Some(host)) = (context.bar.as_mut(), context.host.as_mut()) {
            host.start(bar);
            bar.start_background_timers();
        }
    });

    let tray = match TrayIcon::create() {
        Ok(tray) => Some(tray),
        Err(error) => {
            log::error(log::category::TRAY, format!("创建托盘图标失败: {error}"));
            None
        }
    };
    with_context(|context| {
        let bar_hwnd = context.bar.as_ref().map(|b| b.hwnd()).unwrap_or_default();
        context.tray = tray;
        context.coordinator = Some(coordinator::Coordinator::start(
            bar_hwnd,
            WM_APP_SNAPSHOT_UPDATED,
        ));
    });

    message_loop();

    shutdown();
}

/// 进程必须先声明 Per-Monitor V2 感知，之后建的窗口才按物理像素摆放。
/// 不声明的话 Windows 会把窗口坐标按系统缩放虚拟化：150% 缩放下整条栏会被系统拉伸成 1.5 倍，
/// 文字发虚、封面与歌词块的落点也全错（交接文档 §6.10：物理像素与 DIP 不得混用）。
fn enable_dpi_awareness() {
    unsafe {
        if SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2).is_err() {
            // Win10 1703 之前没有 V2，退回 Per-Monitor（Win 8.1+）；再早的系统不支持逐屏感知，保持默认。
            let _ = SetProcessDpiAwareness(PROCESS_PER_MONITOR_DPI_AWARE);
        }
    }
}

fn pick_taskbar() -> Option<TaskbarTarget> {
    let taskbars = dock::enumerate_taskbars();
    taskbars
        .iter()
        .find(|target| target.is_primary && !target.is_vertical())
        .cloned()
        .or_else(|| taskbars.into_iter().find(|target| !target.is_vertical()))
}

fn create_single_instance() -> Option<HANDLE> {
    let name = WideStr::new(INSTANCE_MUTEX_NAME);
    let handle = unsafe { CreateMutexW(None, true, name.as_pcwstr()) };
    match handle {
        Ok(handle) => {
            // 已存在时 `CreateMutexW` 仍然成功，靠 `GetLastError` 区分：非首实例直接退出，不激活旧窗口、不发 IPC。
            if unsafe { GetLastError() } == windows::Win32::Foundation::ERROR_ALREADY_EXISTS {
                unsafe {
                    let _ = windows::Win32::Foundation::CloseHandle(handle);
                }
                return None;
            }
            Some(handle)
        }
        Err(error) => {
            log::error(
                log::category::APP,
                format!("创建单实例互斥体失败: {error}"),
            );
            Some(HANDLE::default())
        }
    }
}

fn release_instance(handle: HANDLE) {
    if handle.is_invalid() {
        return;
    }
    unsafe {
        let _ = windows::Win32::Foundation::CloseHandle(handle);
    }
}

fn install_panic_hook() {
    let _ = MAIN_THREAD.set(std::thread::current().id());
    std::panic::set_hook(Box::new(|info| {
        let on_main_thread = MAIN_THREAD.get() == Some(&std::thread::current().id());
        let message = if on_main_thread {
            "未处理的界面线程异常。"
        } else {
            "后台线程异常。"
        };
        log::error_with(log::category::APP, message, format!("{info}"));
    }));
}

fn show_message_box(text: &str) {
    let text = WideStr::new(text);
    let caption = WideStr::new("LyricsBar");
    unsafe {
        MessageBoxW(None, text.as_pcwstr(), caption.as_pcwstr(), MB_OK | MB_ICONWARNING);
    }
}

fn message_loop() {
    let mut msg = MSG::default();
    loop {
        let step = catch_unwind(AssertUnwindSafe(|| unsafe {
            let has_message = GetMessageW(&mut msg, None, 0, 0).as_bool();
            if has_message {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            has_message
        }));
        match step {
            Ok(true) => {}
            Ok(false) => break,
            // 异常已由 panic hook 记录；界面线程不因单条消息崩掉而退出。
            Err(_) => {}
        }
    }
}

/// 退出顺序与启动镜像：设置窗 → 歌词栏 → 协调器 → 播放控制 → 托盘 → 裁剪器 → 释放互斥体。
fn shutdown() {
    crate::win::settings_window::close_if_open();
    let coordinator = with_context(|context| {
        if let Some(bar) = context.bar.take() {
            bar.destroy();
        }
        context.coordinator.take()
    });
    drop(coordinator);
    with_context(|context| {
        if let Some(mut tray) = context.tray.take() {
            tray.destroy();
        }
        context.trimmer = None;
        if let Some(handle) = context.instance_mutex.take() {
            release_instance(handle);
        }
    });
    log::info(log::category::APP, "LyricsBar 已退出。");
}

/// 歌词栏窗口的消息分发；返回 `None` 表示交给 `DefWindowProcW`。
pub fn on_bar_message(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> Option<LRESULT> {
    match msg {
        WM_TIMER if wparam.0 == FRAME_TIMER_ID => {
            with_context(|context| {
                let snapshot = context.coordinator.as_ref().map(|c| c.latest());
                if let (Some(host), Some(bar), Some(snapshot)) =
                    (context.host.as_mut(), context.bar.as_mut(), snapshot)
                {
                    host.tick(bar, &snapshot);
                }
            });
            Some(LRESULT(0))
        }
        WM_TIMER if wparam.0 == WATCHDOG_TIMER_ID => {
            check_taskbar_survival_and_geometry();
            Some(LRESULT(0))
        }
        WM_TIMER if wparam.0 == TRIMMER_TIMER_ID => {
            with_context(|context| {
                let playing = context
                    .coordinator
                    .as_ref()
                    .is_some_and(|c| c.latest().is_playing);
                if let Some(trimmer) = context.trimmer.as_mut() {
                    trimmer.survey(playing);
                }
            });
            Some(LRESULT(0))
        }
        WM_DPICHANGED | WM_DISPLAYCHANGE => {
            check_taskbar_survival_and_geometry();
            Some(LRESULT(0))
        }
        m if m == WM_APP_SNAPSHOT_UPDATED => {
            with_context(|context| {
                let snapshot = context.coordinator.as_ref().map(|c| c.latest());
                if let (Some(host), Some(bar), Some(snapshot)) =
                    (context.host.as_mut(), context.bar.as_mut(), snapshot)
                {
                    host.on_snapshot_updated(bar, &snapshot);
                }
            });
            Some(LRESULT(0))
        }
        WM_MOUSEMOVE => {
            let x = (lparam.0 & 0xFFFF) as i16 as i32;
            let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
            with_context(|context| {
                let snapshot = context.coordinator.as_ref().map(|c| c.latest());
                if let (Some(host), Some(bar), Some(snapshot)) =
                    (context.host.as_mut(), context.bar.as_mut(), snapshot)
                {
                    host.on_mouse_move(bar, &snapshot, x, y);
                }
            });
            Some(LRESULT(0))
        }
        WM_MOUSELEAVE => {
            with_context(|context| {
                let snapshot = context.coordinator.as_ref().map(|c| c.latest());
                if let (Some(host), Some(bar), Some(snapshot)) =
                    (context.host.as_mut(), context.bar.as_mut(), snapshot)
                {
                    host.on_mouse_leave(bar, &snapshot);
                }
            });
            Some(LRESULT(0))
        }
        WM_LBUTTONDOWN => {
            let x = (lparam.0 & 0xFFFF) as i16 as i32;
            let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
            with_context(|context| {
                let snapshot = context.coordinator.as_ref().map(|c| c.latest());
                if let (Some(host), Some(bar), Some(snapshot)) =
                    (context.host.as_mut(), context.bar.as_mut(), snapshot)
                {
                    host.on_left_down(bar, &snapshot, x, y);
                }
            });
            Some(LRESULT(0))
        }
        WM_LBUTTONUP => {
            let x = (lparam.0 & 0xFFFF) as i16 as i32;
            let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
            let cmd = with_context(|context| {
                let snapshot = context.coordinator.as_ref().map(|c| c.latest());
                if let (Some(host), Some(bar), Some(snapshot)) =
                    (context.host.as_mut(), context.bar.as_mut(), snapshot)
                {
                    host.on_left_up(bar, &snapshot, x, y)
                } else {
                    None
                }
            });
            if let Some(cmd) = cmd {
                with_context(|context| {
                    if let Some(coordinator) = context.coordinator.as_ref() {
                        coordinator.send_transport(cmd);
                    }
                });
            }
            Some(LRESULT(0))
        }
        WM_MOUSEWHEEL => {
            let delta = ((wparam.0 >> 16) & 0xFFFF) as i16;
            let cmd = with_context(|context| {
                let snapshot = context.coordinator.as_ref().map(|c| c.latest());
                if let (Some(host), Some(snapshot)) = (context.host.as_mut(), snapshot) {
                    host.on_mouse_wheel(&snapshot, delta)
                } else {
                    None
                }
            });
            if let Some(cmd) = cmd {
                with_context(|context| {
                    if let Some(coordinator) = context.coordinator.as_ref() {
                        coordinator.send_transport(cmd);
                    }
                });
            }
            Some(LRESULT(0))
        }
        WM_SETCURSOR => {
            let hit_client = (lparam.0 & 0xFFFF) == 1;
            if hit_client {
                let hand = with_context(|context| {
                    context
                        .host
                        .as_ref()
                        .is_some_and(|h| h.is_hovering_enabled_button())
                });
                if hand {
                    unsafe {
                        if let Ok(cursor) = LoadCursorW(None, IDC_HAND) {
                            let _ = SetCursor(Some(cursor));
                        }
                    }
                    return Some(LRESULT(1));
                }
            }
            None
        }
        WM_PAINT => {
            unsafe { bar_window::validate_paint(hwnd) };
            Some(LRESULT(0))
        }
        _ => None,
    }
}

/// 托盘菜单命令。
pub fn on_tray_command(command: TrayCommand) {
    match command {
        TrayCommand::ToggleLyrics => {
            settings_store::update(
                |settings| settings.LyricsEnabled = !settings.LyricsEnabled,
                Some("LyricsEnabled"),
            );
            with_context(|context| {
                if let Some(coordinator) = context.coordinator.as_ref() {
                    coordinator.on_settings_changed(Some("LyricsEnabled"));
                    let snapshot = coordinator.latest();
                    if let (Some(host), Some(bar)) = (context.host.as_mut(), context.bar.as_mut()) {
                        host.tick(bar, &snapshot);
                    }
                }
            });
        }
        TrayCommand::OpenSettings => {
            crate::win::settings_window::open_or_activate();
        }
        TrayCommand::Redock => {
            let target = if with_context(|context| context.no_dock) {
                None
            } else {
                pick_taskbar()
            };
            with_context(|context| {
                if let Some(bar) = context.bar.as_mut() {
                    bar.redock(target);
                }
            });
        }
        TrayCommand::ResetLyricsPosition => {
            with_context(|context| {
                if let Some(coordinator) = context.coordinator.as_ref() {
                    coordinator.reset_lyrics_position();
                }
            });
        }
        TrayCommand::Rewind => {
            with_context(|context| {
                if let Some(coordinator) = context.coordinator.as_ref() {
                    coordinator.nudge_lyrics_position(-10.0);
                }
            });
        }
        TrayCommand::Advance => {
            with_context(|context| {
                if let Some(coordinator) = context.coordinator.as_ref() {
                    coordinator.nudge_lyrics_position(10.0);
                }
            });
        }
        TrayCommand::OpenLog => open_log(),
        TrayCommand::Exit => {
            log::info(log::category::APP, "用户从托盘菜单退出。");
            unsafe { PostQuitMessage(0) };
        }
    }
}

fn open_log() {
    let path = settings_store::directory().join("lyricsbar.log");
    let file = WideStr::new(&path.to_string_lossy());
    let verb = WideStr::new("open");
    let result = unsafe {
        ShellExecuteW(
            None,
            verb.as_pcwstr(),
            file.as_pcwstr(),
            windows::core::PCWSTR::null(),
            windows::core::PCWSTR::null(),
            windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL,
        )
    };
    if result.0 as isize <= 32 {
        log::warn(log::category::APP, "打开日志失败。");
    }
}

pub fn on_settings_applied(property_name: Option<&str>) {
    with_context(|context| {
        if let Some(coordinator) = context.coordinator.as_ref() {
            coordinator.on_settings_changed(property_name);
            let snapshot = coordinator.latest();
            if let (Some(host), Some(bar)) = (context.host.as_mut(), context.bar.as_mut()) {
                host.tick(bar, &snapshot);
            }
        }
    });
}

fn check_taskbar_survival_and_geometry() {
    let no_dock = with_context(|context| context.no_dock);
    if no_dock {
        return;
    }

    let fresh_target = pick_taskbar();
    with_context(|context| {
        let Some(bar) = context.bar.as_mut() else {
            return;
        };
        let alive = bar
            .taskbar()
            .is_some_and(|t| dock::is_window_alive(t.handle));

        let mut needs_redraw = false;
        if !alive {
            if let Some(next_target) = fresh_target {
                log::info(
                    log::category::TASKBAR,
                    "检测到任务栏重建或句柄失效，自动重新停靠。",
                );
                bar.redock(Some(next_target));
                needs_redraw = true;
            }
        } else if let Some(next_target) = fresh_target {
            if bar.update_target_metrics(next_target) {
                log::info(
                    log::category::TASKBAR,
                    "检测到显示器 DPI 或分辨率变化，重算歌词栏几何。",
                );
                needs_redraw = true;
            }
        }

        if needs_redraw {
            if let (Some(host), Some(coordinator)) =
                (context.host.as_mut(), context.coordinator.as_ref())
            {
                let snapshot = coordinator.latest();
                host.tick(bar, &snapshot);
            }
        }
    });
}
