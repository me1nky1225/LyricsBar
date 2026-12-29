# LyricsBar · Rust 重写对接文档

> 对应 C# 版 **1.7.0**。本文档是给执行方（人或模型）的**唯一输入**：目标、验收、技术选型、每个子系统的行为契约、易错点，都在这里。
> 参考实现（C#，只读对照，不要改）：`src/LyricsBar`。
>
> 写作原则：**行为以 C# 源码为准**，本文档负责把「哪里是重点、什么算做对了」讲清楚。凡是本文档与源码冲突的地方，以源码为准，并在提交说明里指出。

---

## 0. 给执行者的第一段话

你要做的是：把 Windows 任务栏歌词工具 LyricsBar 从 **C# / WPF** 重写成 **Rust / Win32 + Direct2D**，**功能对等、观感对等、内存显著更低**。

三句话记住边界：

1. **只做对等重写，不发明功能**。C# 版没有的东西（频谱、音量、多语言、自动更新、多平台）一个都不要加。
2. **内存是首要目标**：空闲 ≤ 12MB、播放中 ≤ 28MB（私有工作集，定义见 §13）。为了内存可以牺牲代码优雅，但不能牺牲功能与观感。
3. **不许引入 WebView2 / wry / Tauri / Electron / 任何 .NET 宿主**。原生自绘是这件事的全部意义；换回浏览器内核等于白做（见 §4.3）。

工作方式建议：先通读 §1–§5 与 §11，然后按里程碑 M0→M7 推进；每个里程碑结束跑 §13 的测量脚本，把数字记进 `PROGRESS.md`。遇到契约里没写清楚的细节，回去读对应的 C# 文件（§5 有索引）。

---

## 1. 目标与边界

### 1.1 要达成什么

| 维度 | 现状（C# 1.7.0） | 目标（Rust） |
|---|---|---|
| 空闲内存（私有工作集） | 28.4MB（总工作集；实测裁剪后私有 12.5MB） | **≤ 12MB**（理想 ≤ 8MB） |
| 播放中内存（私有工作集） | 57.1MB（总工作集） | **≤ 28MB** |
| 进程数 | 1（原生渲染路径） | 1 |
| 线程数 | 26 | ≤ 12 |
| 句柄数 | 737 | ≤ 200 |
| 单文件体积 | 177.8MB（自带 .NET 运行时） | **≤ 8MB**（静态 CRT） |
| 启动到出现歌词栏 | 约 1s | ≤ 300ms |
| 功能 | 见 §2.1 | 逐项对等 |
| 观感 | 见 §6 | 像素级接近（同一份 14 张预览图对拍，见 §6.9） |

### 1.2 明确不做

- 不做竖向任务栏、不做多显示器（主显示器 dock 即可，与现状一致）
- 不做多语言（只有简体中文）
- 不做自动更新、不做安装包、不做签名
- 不修改、不注入、不写入网易云音乐进程（**只读**，见 §7.6）
- 不保留「网页（WebView2）渲染」这条可选路径（C# 版有，Rust 版**砍掉**；设置里的该项也一并删除）

### 1.3 目标平台

Windows 10 1809+ / Windows 11，x64，MSVC 工具链（`x86_64-pc-windows-msvc`）。不要求 ARM64。

---

## 2. 现状基线（必须先读）

### 2.1 功能清单（= 验收范围）

**A. 任务栏歌词栏**
1. 一个贴在任务栏上的无边框窗口，横向任务栏，主显示器；停靠左/中/右 + 偏移量（DIP）
2. 左侧封面（无封面时用曲名首字色块），右侧曲目信息块（曲名/歌手），再右侧两行歌词（原文 + 第二行）
3. 歌词逐字擦亮（有逐字时间轴按字；只有行级时间轴则按整行推算，规则见 §6.4）
4. 可选底部进度条；拿不到时长时用歌词末行结束时间当刻度
5. 栏宽随内容伸缩，可固定宽度 / 最大宽度；曲目信息块宽度可 0（自适应，上限 160 DIP）或固定 40–400 DIP
6. 无歌时隐藏；纯音乐/无歌词时保留歌词栏并把曲名歌手顶上歌词位；前奏显示首句
7. 鼠标：悬停歌词浮出「上一首/播放暂停/下一首」三按钮（磨砂底板）；悬停封面或信息块只糊那一块并提示滚轮切歌；单击打开播放器；滚轮上下切歌；可整体关闭鼠标操作恢复点击穿透
8. 空闲超过 1 分钟且未播放时，把工作集交还系统

**B. 媒体与位置**
9. SMTC（系统媒体会话）读取标题/歌手/专辑/时长/播放态/封面/来源
10. 网易云专用位置通道：特征码定位（首选）→ 只读内存扫描（后备）→ 本地计时；三条通道按 §7.3 仲裁
11. 分层保护：选行迟滞、内存通道失效重扫、全局计时器拒绝、真实通道缺席 30 秒冻结（§7.4）
12. 播放控制：上一首/播放暂停/下一首（SMTC 能力不足时按钮置灰）
13. 托盘三项手动同步：回本曲开头 / 快退 10 秒 / 快进 10 秒

**C. 取词**
14. 五源并发：网易云 / QQ 音乐 / 酷狗 / 汽水 / LRCLIB，按匹配分选最优；可逐源开关；匹配严格度三档
15. 网易云按播放队列反查歌曲 id 精确取词（同名曲防误配）
16. 解析 LRC / YRC / QRC / LYS，支持逐字；翻译行配对；繁简转换三档
17. 本地缓存（内存 LRU + 磁盘），同曲不重复取

**D. 壳层**
18. 单实例；托盘图标 + 菜单；托盘点左键开设置
19. 单页设置窗口，改动即时生效并自动保存；恢复默认；设置分组见 §9.2
20. 开机自启动（注册表 HKCU Run）
21. 日志文件 + 1MB 轮转；`--diagnose` / `--no-dock` / `--render-preview` 三个诊断开关

### 2.2 内存实测基线（同机，2026-12-14，Windows x64）

| 进程 | 总工作集 | 私有工作集 | 私有提交 | 线程 | 句柄 |
|---|---|---|---|---|---|
| Rust 最小 Win32 窗口（GDI 画一行字） | 7.7MB | 0.8MB | 1.2MB | 4 | 82 |
| C# WPF 最小空窗口 | 97.8MB | 22.8MB | 66.2MB | 22 | 689 |
| 当前 LyricsBar（空闲、已裁剪） | 34.5MB | 12.5MB | 60.6MB | 26 | 737 |
| 当前 LyricsBar（README 记录的播放中，未压缩 exe） | 57.1MB | — | — | — | — |

读法：
- 同样「一个空窗口」，Rust 比 WPF **省 22MB 私有工作集、18 个线程、600 个句柄**。这就是重写的全部收益来源。
- LyricsBar 空闲能到 12.5MB 是因为它会主动 `EmptyWorkingSet`；播放中 57MB 是**真实常驻成本**（WPF 渲染栈 + DirectX + 歌词缓存）。
- 因此 Rust 版的硬指标按「**播放中**」卡，空闲是顺带结果。

### 2.3 代码地图（找细节就看这些）

| 关注点 | C# 文件（相对 `src\LyricsBar\`） | 大小 |
|---|---|---|
| 任务栏窗口与交互 | `Views\TaskbarLyricsWindow.xaml` / `.xaml.cs` | 104.5KB |
| 原生渲染器（要照着复刻的核心） | `Classes\Services\Lyrics\Presentation\LyricsNativeRenderer.cs` | 83.5KB |
| SMTC 读取与本地计时 | `Classes\Services\SmtcMediaReader.cs` | 55.5KB |
| 网易云特征码通道 | `Classes\Services\NeteaseSignatureChannel.cs` | 35.5KB |
| 网易云位置仲裁与扫描 | `Classes\Services\NeteasePositionService.cs` | 35.5KB |
| 只读内存读取 | `Classes\Interop\ProcessMemory.cs` | — |
| 位置仲裁规则 | `Classes\Services\PositionArbitrationPolicy.cs` | — |
| 取词服务 | `Classes\Services\Lyrics\LyricsService.cs` + `Providers\*` | — |
| 解析 | `Classes\Services\Lyrics\Parsing\*` | — |
| 设置模型 | `Classes\Settings\AppSettings.cs` | 29.5KB |
| 托盘 / 自启 / 裁剪 / 日志 | `Classes\Services\TrayIconService.cs`、`StartupRegistrationService.cs`、`WorkingSetTrimmer.cs`、`AppLogService.cs` | — |
| 诊断 | `Diagnostics.cs`、`RenderPreview.cs` | — |

---

## 3. 硬性验收（做不到就是没完成）

### 3.1 功能对等

§2.1 的 21 条逐条通过。用「操作 → 预期」的方式写在 `ACCEPTANCE.md` 里，每条给出实际观测结论。

### 3.2 内存达标

- 播放中（放一首有逐字歌词的歌，连续 10 分钟）私有工作集 **峰值 ≤ 28MB、均值 ≤ 24MB**
- 空闲（无播放 5 分钟）私有工作集 **≤ 12MB**
- 进程数 = 1；线程 ≤ 12；句柄 ≤ 200
- 冷启动到歌词栏可见 ≤ 300ms；单次换歌到新歌词上屏 ≤ 800ms（不含网络）

### 3.3 数值不退化

- 歌词行切换与擦亮的**抖动**：同一首歌连续播放 3 分钟，行号不得回退（除真实回拖 > 0.6 秒）
- 网易云拖动进度条后 **≤ 1 秒**跟到位（C# 版因 3 拍确认最坏 0.75 秒）
- 内存扫描通道的常驻峰值增量 **≤ 10MB**（C# 版把 25.9MB 整段读改成 4MB 流式扫描后是 +8MB，不许退回去）

### 3.4 观感对拍

实现 `--render-preview`，输出与 C# 版**同样的 14 张 PNG**（清单见 §6.9），逐张与 C# 版产物对比：
- 文字位置误差 ≤ 2px
- 颜色、字号、行距、字距一致
- 遮罩/磨砂范围一致（不要求模糊算法一致，但覆盖区域与强度观感一致）

### 3.5 不许的「优化」

- 不许为了省内存把歌词降成纯文本、砍掉逐字擦亮、砍掉磨砂、砍掉封面
- 不许把 HTTP、解析、扫描放到常驻线程池里空转
- 不许把整首歌词 JSON 常驻（只保留解析后的行数组）

---

## 4. 技术选型（照这个来，别自由发挥）

### 4.1 依赖清单（全部 `windows` crate 直调，不引 GUI 框架）

| 用途 | 选择 | 备注 |
|---|---|---|
| Win32 / COM / Direct2D / DirectWrite / WIC / Shell / WinRT | `windows` crate（feature 按需开） | 单一依赖，避免多套绑定 |
| SMTC | `windows::Media::Control` | `GlobalSystemMediaTransportControlsSessionManager`；异步用 `windows-future` + `pollster` 阻塞 |
| 绘制 | Direct2D `ID2D1HwndRenderTarget` + DirectWrite `IDWriteTextLayout` | 不要用 GDI 画正文（无 alpha、无抗锯齿控制） |
| 图片解码 | WIC（`Win32_Graphics_Imaging`）→ `ID2D1Bitmap` | 不要引 `image` crate（体积大）；只需 JPEG/PNG |
| HTTP | `ureq`（同步、纯 Rust、rustls） | 请求量极小；不要 `reqwest`+hyper（栈大） |
| JSON | `serde` / `serde_json` | 设置与接口响应 |
| 简繁转换 | `zhconv`（纯 Rust 表驱动） | **不要**引 OpenCC 的 C++ 绑定（编译重、词典常驻 10–20MB） |
| 日志 | 自写 rolling file（`CreateFileW` + `WriteFile`）或 `log`+`simplelog` | 保持零后台线程 |
| 托盘 | `Shell_NotifyIconW` + `TrackPopupMenu` | 不要引 `tray-icon`（会带 GTK 依赖链） |
| 进程内存读 | `OpenProcess(PROCESS_VM_READ)` + `ReadProcessMemory` + `VirtualQueryEx` | 只读，见 §7.6 |

### 4.2 工程约定

- `#![windows_subsystem = "windows"]`（`--diagnose` 模式可 `AttachConsole` 或写日志）
- `[profile.release] lto = "fat", codegen-units = 1, panic = "abort", strip = true`
- 静态 CRT：`RUSTFLAGS="-C target-feature=+crt-static"`（产物 ≤ 8MB，去掉 vcruntime 依赖）
- **禁止** `unsafe` 之外的「框架化」：不要 `winit`、不要 `tao`、不要 `egui`/`iced`/`slint`/`druid`。任务栏子窗口需要精确的 `SetParent` + 分层 + 命中测试，框架只会带来额外的合成层与窗口。
- 单线程主循环 + 少量工作线程（见 §5.2），**不要** tokio 运行时（多余线程与栈）。

### 4.3 为什么不能退回浏览器内核（重要，别重犯）

C# 版曾用 WebView2，实测 **865MB**（宿主 466MB + 6 个 `msedgewebview2` 子进程 399MB）。后来改原生自绘才降到 57MB。所以：任何「用 HTML/CSS 渲染歌词更省事」的路线（wry/Tauri/WebView2）在本项目里都是**反目标**，直接判不合格。

### 4.4 允许的第三方小库

`windows`、`ureq`、`serde`/`serde_json`、`zhconv`、`pollster`、`once_cell`、`parking_lot`（可选）。新增其它依赖需在 PR 说明里给出体积与内存代价。

---

## 5. 模块地图（Rust）

### 5.1 建议的 crate 内模块划分

```
src/
  main.rs                 // 命令行解析、单实例、启动顺序
  app/
    mod.rs                // 消息循环、定时器、状态机
    state.rs              // 全局状态（当前曲目、歌词、位置、设置快照）
  win/
    dock.rs               // 找到任务栏、计算几何、SetParent、DPI
    bar_window.rs         // 歌词栏窗口：创建、WndProc、命中测试、鼠标
    tray.rs               // 托盘图标与菜单
    settings_window.rs    // 设置窗口（Win32 控件或自绘）
  render/
    d2d.rs                // Direct2D/DirectWrite 设备与资源管理
    layout.rs             // 封面/信息块/两行歌词/进度条的排版
    karaoke.rs            // 逐字高亮、行级推算、滚动动画
    effects.rs            // 阴影、磨砂、裁切
  media/
    smtc.rs               // SMTC 会话读取
    position.rs           // 三条通道 + 仲裁 + 看门狗
    netease_sig.rs        // 特征码通道
    netease_scan.rs       // 只读内存扫描
    transport.rs          // 上一首/播放暂停/下一首
    activate.rs           // 单击打开播放器
    queue.rs              // 网易云播放队列（id 反查）
  lyrics/
    service.rs            // 取词编排（并发、超时、降级）
    providers/{netease,qq,kugou,soda,lrclib}.rs
    parse/{lrc,yrc,qrc,lys}.rs
    match_score.rs        // 匹配打分与严格度
    cache.rs              // 内存 LRU + 磁盘缓存
    convert.rs            // 繁简
  config/
    settings.rs           // 设置模型 + 默认值 + 迁移
    store.rs              // 原子读写 settings.json
  diag/
    diagnose.rs           // --diagnose
    preview.rs            // --render-preview
```

### 5.2 线程模型（内存敏感）

| 线程 | 职责 | 注意 |
|---|---|---|
| 主线程 | 消息循环、窗口、绘制 | 绘制只在 `WM_PAINT`/定时器里做 |
| 动画定时器 | 16ms 逐字推进 + 重绘 | 用 `SetTimer` 或 `CreateWaitableTimer`，不新开线程 |
| 媒体线程 | SMTC 轮询（1s）+ 位置推进（100ms） | 结果投递到主线程（`PostMessage`），不跨线程碰 D2D |
| 网络线程 | 取词（可 1–2 个） | 完成后投递；不要每个请求一个线程 |
| 扫描线程 | 网易云内存扫描（仅需要时存在） | 空闲即退出，别常驻 |

目标线程数 ≤ 12。

### 5.3 与 C# 模块的对应

| C# | Rust |
|---|---|
| `TaskbarDockService` | `win/dock.rs` |
| `TaskbarLyricsWindow` | `win/bar_window.rs` + `app/state.rs` |
| `LyricsNativeRenderer` | `render/*` |
| `SmtcMediaReader` / `MediaTransportService` | `media/smtc.rs` / `media/transport.rs` |
| `NeteaseSignatureChannel` / `NeteasePositionService` | `media/netease_sig.rs` / `media/position.rs` |
| `PositionArbitrationPolicy` 等策略类 | 同上，直接写成函数 |
| `LyricsService` / `Providers` / `Parsing` | `lyrics/*` |
| `AppSettings` / `SettingsManager` | `config/*` |
| `TrayIconService` / `StartupRegistrationService` / `WorkingSetTrimmer` | `win/tray.rs` / `config` 内 / `app` 内 |
| `Diagnostics` / `RenderPreview` | `diag/*` |

---

## 6. 窗口与渲染契约（对等复刻的重点）

### 6.1 窗口的创建方式（顺序是契约）

1. `CreateWindowExW` 创建，初始 `WS_POPUP`；ex-style 从第一天就带 `WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_LAYERED`。
2. 先 `SetWindowLongPtrW(GWL_STYLE, (style & ~WS_POPUP) | WS_CHILD)`，**然后**才 `SetParent(hwnd, Shell_TrayWnd)`。顺序反了会得到一个带标题栏的顶层窗口。
3. `ShowWindow(hwnd, SW_SHOWNOACTIVATE)`；**停靠成功之后**才显示（C# 版用 `Opacity=0 → 1` 防闪一帧，Rust 用先隐藏再显示等价实现）。
4. `WS_EX_NOACTIVATE` **必须常驻**，任何状态下都不能去掉，否则点歌词栏会抢走任务栏焦点。
5. 交互开关只切 `WS_EX_TRANSPARENT`：关闭鼠标操作时加上（点击穿透到任务栏），开启时去掉。**切 `WS_EX_TRANSPARENT` 的同一帧必须把「指针在内」状态清零**，否则按钮会用陈旧状态浮出来。

消息处理必须覆盖：`WM_PAINT`、`WM_MOUSEMOVE`、`WM_MOUSELEAVE`（配 `TrackMouseEvent`）、`WM_LBUTTONDOWN/UP`、`WM_MOUSEWHEEL`、`WM_TIMER`、`WM_DPICHANGED`、`WM_DISPLAYCHANGE`、`WM_SETTINGCHANGE`、`WM_WINDOWPOSCHANGED`。

### 6.2 透明与绘制管线（选型理由）

- 每像素透明：**32bpp 预乘 ARGB 的 DIB section** + `ID2D1DCRenderTarget::BindDC` 作画 + `UpdateLayeredWindow(ULW_ALPHA)` 提交。不要用 swapchain（栏只有 600×40 DIP，swapchain 的额外缓冲与合成开销不划算），也不要用 `ID2D1HwndRenderTarget`（与分层窗口不兼容）。
- DIB 与 DCRenderTarget **复用**，只在尺寸变化时重建；每帧 `BeginDraw → Clear(全透明) → 画 → EndDraw → UpdateLayeredWindow`。
- 文字抗锯齿必须设 `D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE`。**ClearType 在每像素透明的分层窗口上不成立**，强行开会出彩边（这也是 C# 版 `ClearTypeHint` 实际无效的原因，别照抄那条设置）。
- 阴影：`CLSID_D2D1Shadow`（对应 WPF 的 `DropShadowEffect`，默认 `BlurRadius=3, ShadowDepth=0, 黑色 85%`）。磨砂：对「该区域的内容」做 `CLSID_D2D1GaussianBlur`（约 7px）后叠白膜 `#1FFFFFFF`——磨的是**自己画的内容**，不是桌面背景（分层窗口拿不到背后的像素）。
- 所有文字用 `IDWriteTextLayout`；**不要**给 `IDWriteTextLayout` 开 `DWRITE_WORD_WRAPPING_WRAP`（原因见 6.4 截断）。

### 6.3 几何：高度、宽度、停靠位置

**高度（DIP）**
```
H = max(16, taskbar.HeightPx / dpiScale)
```
注意：`LyricsBarHeight`（默认 40，夹 24–96）在 C# 版里**只被序列化，从不参与布局**（死设置）。Rust 版保留字段以兼容 `settings.json`，但布局不要用它。

**封面边长（DIP）**
```
cover = clamp(H - 12, 16, 48)
```

**宽度（DIP）**
```
若 LyricsFixedWidthEnabled:
    W = LyricsFixedWidthDip                       // 80..600，默认 240
否则:
    主行文本  = frame.Current
    次行文本  = frame.Next 非空 ? frame.Next : frame.CurrentTranslation
    coverFootprint = LyricsCoverArtEnabled ? cover + 8 : 0
    infoW = LyricsTrackInfoWidthDip
            0 → 自适应：量「曲名」「歌手」两行中更宽者，上限 160
            否则 40..400 原值
    infoFootprint = infoW > 0 ? infoW + 8 : 0
    W = clamp( max(宽(主行), 宽(次行)) + 16 + coverFootprint + infoFootprint,
               120, LyricsMaxWidthDip(默认 640, 夹 120..2000) )
```
按钮**不预留宽度**（它浮在歌词之上），不要为它加列宽。

**左边界（物理像素，相对任务栏）**
```
offsetPx = round(TaskbarOffsetDip * dpiScale)          // 默认 0
available = max(0, taskbarWidthPx - barWidthPx)
left = Left   → offsetPx
       Center → available/2 + offsetPx
       Right  → available - offsetPx
left = clamp(left, 0, available)
```
提交：`SetWindowPos(hwnd, nullptr, left, 0, widthPx, heightPx, SWP_NOZORDER | SWP_NOACTIVATE)`。

### 6.4 排版

**行模型**：4 个「行槽」（0..3），`top(i) = i * linePitch + trackOffset + offsetY`，行内垂直居中。
- 译文模式：row0 = 当前行，row1 = 译文
- 否则：row0 = 当前行，row1 = 下一句

**行高 / 字号（照抄这段，别自己发明）**
```
host          = max(2, textAreaHeight - descenderBuffer)      // descenderBuffer 约 2 DIP
baseRowHeight = floor(host / 2)
MinimumFontSizeDip = 11.2
NextFontSizeRatio  = 0.92
baseSize      = min(fontSize, max(11.2, baseRowHeight * 0.92))
minRowHeight  = baseSize / 0.92
requestedGap  = (lineGapPercent / 100) * baseSize
baseExtra     = host - 2*floor(host/2)
maxExtra      = max(baseExtra, host - 2*minRowHeight)
extra         = requestedGap <= 0 ? baseExtra
                                  : min(baseExtra + 2*requestedGap, maxExtra)
rowHeight     = max(1, (host - extra) / 2)
rowGap        = extra
linePitch     = rowHeight + rowGap
currentFontSize = min(fontSize, max(11.2, rowHeight * 0.92))
nextFontSize    = max(9, currentFontSize * 0.92)
```

**不透明度与缩放**

| 元素 | 不透明度 | 缩放 |
|---|---|---|
| 当前行 | 0.98 | 1.0 |
| 离开的行 | 0.16 | 0.972 |
| 第二行（基值） | 0.72（±0.16 摆动） | 0.92 字号 |
| 未唱部分 | 当前不透明度 × (LyricsUnsungOpacityPercent/100，默认 45) | — |
| 曲目信息：曲名 / 歌手 | 0.98 / 0.72 | 跟随字体设置 |

**常量（DIP，必须一致）**：文本内边距 4；pane 上 3 / 左 2 / 右 4；封面与歌词间距 8；曲目信息块间距 8；主行基线 +1、次行 +2；白膜 `#1FFFFFFF`；磨砂半径 7、时长 140ms。

**截断**：自己量「能放下的最长前缀 + `…`」。**绝对不要**依赖 DirectWrite 的 trimming/overflow——WPF 的 `FormattedText.Trimming` 在实测中会换行并把文字叠到下一行；DirectWrite 的 `DWRITE_TRIMMING_GRANULARITY_CHARACTER` 配 `WORD_WRAPPING_WRAP` 有同类风险，所以统一：不换行 + 手工截断。

**超长行水平滚动**：正在擦亮、且自然宽度 > 文本区宽 + 0.5 时，改为水平平移（锚点在可视宽 65%），滚动跟随扫描头；不擦亮时退回截断。

**对齐**：`Center`（默认）/`Left`/`Right`/`Split`（主行靠左、第二行推到最右，两行仍上下排）。

### 6.5 逐字擦亮（最容易做错的地方）

**进度计算**（纯线性，**没有任何缓动**）：
- 有逐字时间戳：按**字符数加权线性插值**在 `Word.Start..Word.End` 之间求 `scan`。
- 只有行级时间轴：`effective = max(0.9, 字数 * 0.22)` 秒，`scan = clamp((pos - lineStart) / effective, 0, 1)`。估算时长走完后**保持全亮**（长尾、间奏不许让扫描头继续爬）。
- 行级歌词的「按整行推算」与逐字歌词「按字推进」共用同一套绘制，区别只在 `scan` 的来源。

**渲染平滑**：只对「向前的小步」平滑——`diff = target - shown`；若 `diff > 0 && diff <= 0.35 && 起步差 > 0.02` 才平滑，`shown += diff * min(1, dt/90ms)`，收敛阈值 0.0015；拖进度条、换行、换歌一律直接落位（不许为了平滑而滞后）。

**画法**：先用「未唱色」整行铺底 → 再用「已唱色」画同一行，用渐变掩膜裁到 `scan` 位置，软边约 0.12em。**不许**用两段 `DrawTextLayout` 硬切（会有 1px 缝）。

### 6.6 滚动动画

- 触发条件：行下标变化（行下标是身份），且 `TrackId` 未变。同曲同行不动画。
- 单行上滚 560ms，译文对 760ms；位移 `-linePitch`（译文对 ×2）；缓动 `easeOutCubic`。
- 单行模式同时：离开行淡到 0.16、缩到 0.972；升格行升到 0.98、放大到 1。
- **收尾必须落「最新帧」**，否则擦亮会从 0 重扫一遍（C# 版踩过）。

### 6.7 交互（逐条对等）

| 操作 | 行为 | 细节 |
|---|---|---|
| 指针进入窗口 | 由 `WM_MOUSEMOVE` + `TrackMouseEvent` 驱动，**不要**用「鼠标是否在窗口上」的轮询 | `lParam` 是**物理像素**，与 `widthDip * dpiScale` 比较 |
| 悬停「歌词」区 | 三枚 34 DIP 按钮（上一首/播放暂停/下一首）居中于歌词框，浮在同色磨砂底板上；同时给歌词 7px 磨砂 | 只能悬停在歌词块上才出现 |
| 悬停「封面+曲目信息」区 | 只糊这一块，并浮出「鼠标滚轮上下曲」提示（字号 `clamp(H*0.32, 10, 14)`） | 歌词保持清晰 |
| 命中分区 | **只分两块、一个边界**：`pointerX <= infoPartWidth` 归「封面+信息」，否则归歌词。边界必须无缝（一个像素只能落一边） | 不要引入第三块 |
| 指针离开 | 立刻收起（按钮、磨砂、提示一起） | 无淡出延迟 |
| 单击（非按钮） | 打开正在播放的播放器 | 见 §7.5 |
| 单击按钮 | 上一首 / 播放暂停 / 下一首，400ms 冷却 | 能力不可用时按钮置灰且不可点 |
| 滚轮 | 上 = 上一首，下 = 下一首 | 指针在栏内即可，不必先悬停歌词 |
| 拖动 | **不支持**（栏不可拖动） | 别加 |

**按钮的禁用态**：取 `Controls.IsPreviousEnabled / IsPlayPauseToggleEnabled / IsNextEnabled`；不可用画 35% 不透明度，且不响应点击。

### 6.8 特殊帧（三种「不能返回隐藏」）

1. **纯音乐 / 确认无歌词**：返回「曲目信息帧」——曲名与歌手顶到歌词行的位置，封面保留，**整条栏仍然可见**。
2. **取词中**：整条栏仍在任务栏上（可能只剩封面），不许先隐藏再出现。
3. **完全拿不到当前行**：当前行缺失用占位符 `♪`，占位符没有 word ⇒ `WordScanProgress = null` ⇒ 不擦亮。

⚠️ 无歌词时**绝不能返回 Hidden**：整窗透明会把封面与曲目信息一起抹掉（C# 版早期 bug）。

### 6.9 `--render-preview` 的 14 张图（对拍清单）

1. 居中两行
2. 左右分离
3. 译文对
4. 超长行水平滚动
5. 字距 20%
6. 靠左无封面
7. 截断省略号
8. 纯音乐留栏
9. 悬停磨砂前
10. 悬停磨砂后
11. 上滚第 1 帧
12. 上滚第 2 帧
13. 上滚第 3 帧
14. 信息块磨砂

输出目录 `%TEMP%\lyricsbar-preview`，文件名与 C# 版一致，便于逐张对比。

### 6.10 验收

- 150% / 200% 缩放、任务栏在顶部/底部，按钮与文字都点在正确位置（**物理像素与 DIP 不得混用**）
- 悬停两块各自只糊自己那一块；离开立刻收起
- 关闭鼠标操作后，点击与滚轮穿透到任务栏
- 连续播放 3 分钟：行号不回退、擦亮不倒退（日志 `擦亮倒退` 计数为 0）
- 闲置 60 秒不重绘（CPU ≈ 0）

## 7. 媒体与播放位置（本项目最复杂的一层）

### 7.1 SMTC 读取

- 通过 `GlobalSystemMediaTransportControlsSessionManager::RequestAsync()` 拿 manager（**只请求一次**），线程需 `CoInitializeEx(COINIT_MULTITHREADED 或 APARTMENTTHREADED 均可，但必须固定在一个线程上**）。异步结果用 `pollster::block_on` 或 `windows-future` 的 `GetResults`。
- **会话选择规则（不要简化）**：当前会话在播 → 用它；否则取「第一个 `IsPlaying` 的会话」；再否则用当前会话。这样「前台新歌暂停 + 后台另一首在播」不会读错曲。
- 轮询 **250ms**（`PollInterval`）。位置变化 epsilon 0.2s；连续 8 拍无变化视为停滞（`StalledPollThreshold`）。
- 字段映射：

| 用途 | SMTC 字段 | 换算 |
|---|---|---|
| 标题 | `MediaProperties.Title` | 原样 |
| 歌手 | `MediaProperties.Artist` | 原样（**没有专辑字段**，别去猜） |
| 封面 | `MediaProperties.Thumbnail` | 流 → 解码 → 缩到 128px 再下发 |
| 播放态 | `PlaybackInfo.PlaybackStatus` | 仅 Playing/Paused |
| 倍速 | `PlaybackInfo.PlaybackRate` | 默认 1.0，可为 0 或负数（要防） |
| 时长 | `TimelineProperties.EndTime - StartTime` | `duration = max(0, end - start)` |
| 位置 | `TimelineProperties.Position - StartTime` | `clamp(0, duration)` |
| 采样时刻 | `TimelineProperties.LastUpdatedTime` | **1601-01-01 视为不可用**（WinRT 的占位值） |
| 来源 | `SourceAppUserModelId` | 用于播放器识别与网易云判断 |

- **位置外推**：`pos = snapshot.Position + (now - snapshot.TimelineUpdatedAt) * rate`；时长已知则夹到 `[0, duration]`，未知（网易云恒 0）只保证非负。
- 封面缓存：每曲缓存一次，最多尝试 4 次（`MaxCoverAttempts`）；**与上一首字节相同即判「播放器还没换图」**，等下一拍，不许按新曲缓存（否则整首错图）。

### 7.2 网易云的三条位置通道

只有 `SourceAppUserModelId` 判定为网易云时才启用（进程名 `cloudmusic`）。

**① 特征码通道（首选，100ms 一拍）**
- 目标进程 `cloudmusic.exe`，模块 `cloudmusic.dll`，只扫 `.text`。
- 两条特征码（字节串，带通配符 `?`）：
  - `AudioPlayerPattern`：定位播放器对象（长字节串，见 `NeteaseSignatureChannel.cs:116`）
  - `AudioSchedulePattern`：`66 0F 2E 0D ? ? ? ? 7A ? 75 ? 66 0F 2E 15`（定位调度器）
- 扫描方式：**4MB 分块**逐块匹配（绝不整段读 `.text`；C# 版曾整段读 25.9MB，内存台阶 +55MB）。命中处解析 RIP 相对操作数得到两个指针。
- 读取：位置 = 调度器处的 `double`；时长 = `+0xa8`（double）；播放状态 = `int +0x60`（0..4）；`+0x50` 是 playInfo 指针 → 依次尝试「一次解引用 / 两次解引用 / 内联」三条路径读歌曲 id（96 字节探针，只接受 `<数字>_` 或纯数字）。
- 有效性：非有限、<0、>6h 一律判失败；累计 **5 次**失败才作废（`ReadFailureLimit=5`）；附加失败后冷却 **60s**。
- 失配处理：打日志 `网易云特征码通道读不到位置，退回内存扫描通道。` → 降级，不崩。

**② 只读内存扫描（后备，400ms 一拍）**
- 候选进程 ≤3；单区域 ≤64MB；**4MB 流式缓冲**；两次采样间隔 2000ms。
- 筛选：找「按 1 倍速推进」的 double 簇，区间 0.2s–6h；推进容差 1.4、复核 0.45、成簇容差 2.5、最小簇 3、最多复核 3 簇。
- 连续失败上限 4；重扫冷却 20s；丢失后 1.5s 放弃；闲置 10 分钟关闭通道。
- **枚举可读区域时故意不过滤 `MEM_PRIVATE`/`MEM_MAPPED`**——网易云的位置在 Chromium 共享内存里，只扫私有内存会永远扫不到。

**③ 本地计时兜底**：基线 + 偏移；手动微调限幅 ±3600s；连续顶替满 **30s** 冻结（`MaximumStandInSeconds`），真实通道恢复即解冻并清历史。

### 7.3 仲裁规则（照这张表实现）

| 情况 | 采用 | 常量 |
|---|---|---|
| 内存可读，且播放器不报时间轴 | 内存 | — |
| 内存可读，`abs(上报-内存) ≤ 3s` | 上报（带真实采样时刻，外推更准） | `AgreementToleranceSeconds=3` |
| 内存可读，`abs(上报-内存) > 3s` | 内存 | 同上 |
| 只有上报，暂停或无历史 | 上报，立即采纳 | `DiscontinuitySeconds=3` |
| 只有上报，向前跳（Δ ≥ −3） | 上报，立即采纳 | 同上 |
| 只有上报，向后跳且「旧 > 5s 而新 ≤ 5s」 | **先由本地计时顶住**；同一落点连续 **3 拍**（差 ≤1.5s）才承认真实跳转 | `CollapseCeilingSeconds=5`、`BackwardConfirmationPolls=3`、`ConfirmationToleranceSeconds=1.5` |
| 只有上报，其它向后跳 | 上报，立即采纳（用户自己拖的） | — |
| 两条都没有 | 本地计时 | — |

代价：真把进度拖回开头时，画面最多滞后约 **0.75s**（3 拍 × 250ms）。这是**有意的**，别为了「跟得更快」把确认拍数调小——那会让网易云的脏值把歌词拽回第一行。

**换歌（trackKey 变化）必须同时清空**：仲裁历史、两个看门狗状态、冻结标志、手动 offset。漏一处就会出现「上一首的历史污染下一首」。

### 7.4 两个看门狗与健全性检查

| 机制 | 判据 | 动作 |
|---|---|---|
| 内存通道看门狗 | **10s 窗口**内两条通道的**推进量**之差 > **5s**（只在播放且两值有限时开窗） | 作废锁定、重新扫描 |
| 本地计时顶替冻结 | 连续顶替 ≥ 30s | 冻结位置，等真实通道 |
| 健全性：新锁与本地计时差 | > **900s** | 拒绝这次锁定（`sanityBackoff`，30s 冷却后重扫） |
| 健全性：换歌重置 | 换歌后 **3s** 宽限内位置仍 > **20s**（应归零） | 拒绝 |
| 健全性：等重扫 | 10s 内等不到 | 放弃布防（当首曲处理） |

**两个「顺序」必须遵守**：
1. 看门狗**必须在给本地计时钉基线之后**调用（v1.4.6 把顺序写反过，把健康的锁误判成失效）。
2. 特征码通道工作期间，**看门狗与健全性检查一律停喂**——它读的是播放器自己的字段，中途开始播放时位置本来就与本地计时差一大截，硬套会把正确值判成垃圾。

### 7.5 播放控制、激活、歌曲 id

**播放控制**：只用 SMTC 命令 `TrySkipNextAsync` / `TrySkipPreviousAsync` / `TryTogglePlayPauseAsync`，**不许模拟按键**（需要焦点、会与多媒体键冲突）。COM 异常一律吞掉返回 false；按钮可用性来自 `Controls.*Enabled`。

**单击打开播放器**（SMTC 不提供「激活」能力，只能自己认进程）：
1. `SourceAppUserModelId` → 进程名候选表（网易云 `cloudmusic.exe`、QQ `QQMusic.exe`、酷狗 `KuGou.exe`、汽水、Spotify、Chrome/Edge 等；`…!App` 与产品名两种形态都要能解析）。
2. 按 pid 枚举顶层窗口，**排除** `WS_EX_TOOLWINDOW` 与 Chromium 的内部类（`Chrome_WidgetWin_0` 等无标题窗口）。
3. 最小化 → `SW_RESTORE(9)`，等约 120ms；隐藏 → `SW_SHOW(5)`；然后 `SetForegroundWindow`；失败则 `AttachThreadInput` 借前台资格；再失败 `SwitchToThisWindow` 兜底。
4. MSIX 应用走 `IApplicationActivationManager`。
5. 认不出进程：什么也不做，只记日志（其它功能不受影响）。

**网易云歌曲 id（精确取词用）**：不读内存，只读这两个文件
`%LOCALAPPDATA%\NetEase\CloudMusic\WebData\file\playingList` 与 `fmPlay`，以 `FILE_SHARE_READ|WRITE|DELETE` 只读打开，最小重载间隔 2s。曲名（含 `alia/alias` 别名）归一化后**完全相等**、且歌手包含匹配，才给 id；**同名多首一律不给**（宁可退回搜索，也不张冠李戴）。

### 7.6 安全红线

- `OpenProcess` 只申请 `PROCESS_QUERY_INFORMATION | PROCESS_VM_READ`。
- 只用 `VirtualQueryEx` + `ReadProcessMemory`。**禁止**：写入、注入、挂钩、修改对方内存、读句柄表、提权。
- 任何失败返回 `None`，不 panic、不抛异常、不弹窗。
- 降级链固定：特征码 → 内存扫描 → 本地计时（30s 后冻结）。任一级失败只降级。

### 7.7 验收

- QQ 音乐 / Spotify / 浏览器：位置与歌词跟随，拖动进度条立即跟上
- 网易云：拖动 ≤1s 跟上；暂停/继续/随机切歌同步；特征码未命中时日志出现降级行且歌词仍可用
- 把 `cloudmusic.dll` 换版本（或在别的机器上）模拟失配：不崩、退回扫描
- 位置长时间抖动时歌词不回跳（选行迟滞生效，见 §8.7）


## 8. 取词与解析（第三方包要自己实现的部分最多）

C# 版的取词/解析整链来自 NuGet `Lyricify.Lyrics.Helper 0.2.0`（Apache-2.0）。Rust 侧**没有等价物**，下面每一项都要自己实现——这是本工程工作量最大的一块，别低估。

### 8.1 总流程（8 步）

1. 收到曲目快照（标题/歌手/时长/网易云 songId/来源）→ 构造请求。**曲目键不变则只换位置，沿用旧歌词**，不要重新取词。
2. 规划优先源（当前播放器对应的源优先）。
3. **优先源单跑**，分数达到「提前结束分」立即返回（严格度决定：宽松 70 / 适中 80 / 严格 90）。
4. 否则其余源**并发**（`Task.WhenAll` 等价：一次性发起，等全部或预算耗尽）。
5. 按阈值筛（默认 60 / 宽松 50 / 严格 75）。
6. 取最高分，解析成文档。
7. 写缓存。
8. 投递新帧。

**预算**：单源 **6s**，全局 **12s**；超时用「取两者较小」的剩余时间。任何异常吞掉、返回空，不允许向上抛。

**降级**：
- 没有网易云 songId → 网易云直连源直接跳过，交给搜索源
- 单源失败只是少一个候选
- 全部不达标 → `lyrics = None`，**不写缓存**，15s 后重试，**最多 3 次**
- 确认无歌词（`NoLyrics`）→ 立即显示曲目信息帧，不重试、不缓存

**并发控制**：整个取词用一把 `SemaphoreSlim(1,1)` 串行——同一时刻只允许一首歌在取词。

### 8.2 五个音源（端点、签名、解密都要实现）

| 源 | 请求 | 返回 | 关键细节 |
|---|---|---|---|
| 网易云直连 | weapi `POST https://music.163.com/weapi/song/lyric?csrf_token=` | JSON：`lrc/yrc/tlyric/romalrc/ytlrc/yromalrc` | two-AES：`params = AES-CBC(AES-CBC(json,"0CoJUm6Qyw8W8jud"), 随机16位)` + `encSecKey = RSA(该随机串)`。新版 eapi `POST https://interface3.music.163.com/eapi/song/lyric/v1`：`AES-ECB(key=e82ckenh8dichen8)`，明文 `"{url}-36cd479b6b5-{json}-36cd479b6b5-{md5}"`，`params` 用大写 hex。**header JSON 缺 `buildver`/`requestId`/`appver=8.0.0` 会返回 `-460`** |
| 网易云搜索 | eapi `https://interface.music.163.com/eapi/cloudsearch/pc`；回退 `http://music.163.com/api/search/get/web?...` | 歌曲数组 | 返回 460 时轮换新/旧入口 |
| QQ 音乐 | 新：`POST https://c.y.qq.com/qqmusic/fcgi-bin/lyric_download.fcg`（`version=15&miniversion=82&lrctype=4&musicid=<数字id>`）；旧：`fcg_query_lyric_new.fcg`（`songmid`、`pcachetime`、`g_tk=5381`、jsonp） | **HTML 注释包裹的 XML**；`content`/`contentts` 是 **hex 字符串**的 QRC | QRC 解密：hex → 3DES（key `!@#)(*$%123ZXC!@!@#)(NHL`）→ zlib → 去 UTF-8 BOM；内层 `<?xml` 再取 `Lyric_1@LyricContent`。旧接口返回 jsonp `MusicJsonCallback_lrc(...)`，`lyric` 是 base64 → 同解密 |
| 酷狗 | 搜：`GET https://lyrics.kugou.com/search?ver=1&man=yes&client=pc&keyword=&duration=&hash=`；取：`GET https://lyrics.kugou.com/download?ver=1&client=pc&id=&accesskey=&fmt=krc&charset=utf8` | `candidates[].id/accesskey/duration`；`content` 为 KRC | KRC 解密：base64 → 丢前 4 字节 → XOR（16 字节 key `40 47 61 77 5e 32 74 47 51 36 31 2d ce d2 6e 69`，按 16 取模）→ zlib → UTF-8 → **丢首字符**。酷狗**没有译文** |
| 汽水音乐 | 搜：`GET https://api.qishui.com/luna/search/track?...`；取：`GET https://beta-luna.douyin.com/luna/h5/seo_track?track_id=&device_platform=web` | `Track.Lyric.Content`(LRC) + `LangTranslations["zh"]` | 搜索要 30+ 固定设备参数（`aid=386088`、`app_name=luna`、`iid`/`device_id`、`_rticket`）；UA：取词 `LunaPC/2.1.0(12292405)`，搜索 `com.luna.music/100198030 …` |
| LRCLIB | `GET https://lrclib.net/api/search?track_name=&artist_name=&album_name=&duration=` | `syncedLyrics`/`plainLyrics`/`instrumental` | **必须自报 UA**（`Lyricify-Lyrics-Helper (https://github.com/WXRIW/Lyricify-Lyrics-Helper)`），否则 403；`duration` 是**精确秒**不是容差 |

**限速/重试**：上游库**没有退避、没有重试、没有 UA 轮换**；只有协调器的 15s×3。建议 Rust 侧保持同等简单，别加复杂退避（会拖长换歌等待）。

### 8.3 匹配打分（决定「会不会串词」）

- 相似度算法：**Jaro-Winkler**（自己实现约 60 行）。
- 权重：标题 **0.40**、歌手 **0.40**、专辑 **0.10**、时长 **0.10**，分 = `round(100 × 加权和)`。
- 时长衰减：差 ≤1s → 1.0；≥10s → 0；中间 `1 - (d-1)/9`。
- 歌手比较：按分隔符（默认 `/`，可配）拆开，逐个比较。
- 阈值：默认 **60**；宽松 50 / 严格 75；提前结束分 80 / 70 / 90。
- 查询生成 4 级，去重后依次尝试，首个达标即停：
  1. 去掉译名后的标题 + 歌手
  2. 原样标题 + 歌手
  3. 逐歌手（`标题 + 单个歌手`）
  4. 仅标题
- 标题后缀 `（Live）`/`（伴奏）`/`（翻唱）` **不剥离**参与比较（这是防串词的关键）；只有「译名剥离」这一步用前缀匹配，命中版本词则保留。
- 标题为空时改走「标题+歌手 的词袋指纹」。

### 8.4 解析

**格式识别顺序**（先看首字符，再逐行嗅探）：
```
首字符 '{' → YRC 完整 JSON（需 yrc.lyric）
首字符 '<' → QRC（Lyric_1 + LyricContent）/ TTML（tt + ttml 命名空间）
逐行判定：KRC → YRC → Lyricify 音节格式 → QRC → 行级 [d,d] 无音节 → Lyricify 行格式 → LRC → Unknown
```
- LRC 行正则：`^[ \t]*(?:\[\d+:\d{1,2}(?:[.:]\d{1,3})?\])+[^\r\n]*`，**一行多时间戳由此天然支持**。
- `offset` 标签：C# 版**不处理**（交给库）。Rust 版建议也不处理，但要在文档里写清楚（用户反馈再补）。
- **QRC 的 `LyricContent` 必须用正则从 XML 属性原文里取**，不能先解析 XML——属性值规范化会把换行折成空格，整首歌词黏成一行。
- **QRC 行内相对偏移必须还原**：`offset = (last.End <= start && last.End > first.Start) ? start : 0`，否则整行音节被夹成 0 长度，擦亮不动。
- 译文配对：先取行内 `Translations["zh"]`（其次任一非空）、`Pronunciation → Romanization`；再按时间戳**就近匹配，容差 0.5s**，**不沿用上一句**。
- 逐字判定：`Words.Count >= 2` 即逐字；`SyncType` ∈ {Syllable, Line, Unknown, Mixed}。
- 时间补齐：显式 End > Start 用它；否则用下一行 Start；否则曲目时长；最后 `start + 5`（**末行必须补齐**，否则进度条与末句擦亮永远不结束）。
- **无时间轴的纯文本**：C# 版直接返回空文档（没有静态显示路径）。Rust 版**建议新增** `Unsynced`：无时间戳行 → 全部 `Start=0`，由呈现层当静态文本显示。这是唯一允许的「功能增强」，需在差异说明里写明。

### 8.5 缓存

- 键：`SourceId \u001F Title \u001F Artist`（各段 Trim + 大写）。C# 版**不含时长/专辑**——这是已知缺口，Rust 版**建议加上 `duration` 与 `album`**，避免同名同歌手不同版本撞键。
- 容量：64 条，LRU（命中即提升）。纯内存，无磁盘。
- 正结果驻留到显式 Clear；**失败不写缓存**。
- 失效：设置变化且命中 5 个相关键之一才 Clear。
- C# 版有两个「设计了没接线」的常量：预算 4MB、负结果 TTL 30s。Rust 版按 4MB 预算 + 30s 负缓存接上即可。

### 8.6 繁简转换

- 时机：呈现投影的**最后一步**，只转「主行 / 次行 / 当前译文 / 下一译文」四段，**不回写**文档与缓存。
- 表：OpenCC 的 S2T / T2S。Rust 用 `zhconv`（表驱动、纯 Rust），**不要**引 OpenCC C++ 绑定（词典常驻 10–20MB，直接吃掉一半内存预算）。
- 缓存 256 条；**未命中先返回原文**，后台转完再刷新——首帧不转是既有行为，别「优化」成同步转换（会卡帧）。

### 8.7 刷新与呈现

- 帧定时器 **50ms** 常开（暂停也不停）。
- 选行：线性找「最后一个 `Start ≤ pos`」的行，再过迟滞器：
  - `BackwardSeekToleranceSeconds = 0.6`：位置退到当前行首之前 0.6s 以上才认作真回拖
  - **行号不回退、scan 只增**
  - 换歌 / 行集合变化 → 重置
- 只有行下标变化才触发滚动；暂停时定时器照跑、位置不增。
- 重新排版只在「设置变化 / 尺寸变化」时发生，**不随 seek 重排**。
- 占位文本过滤：`[00:00.00]暂无歌词`、`instrumental` 这类会带时间戳通过解析，必须按标记词过滤；「信息行」（作词/作曲…）占比 > **0.5** 时整体放弃这首歌词。

### 8.8 验收

- 5 组样例：同名不同歌（如多个「晴天」）、Live/伴奏/翻唱版本、纯音乐、只有纯文本、超长逐字行
- 同一首歌二次播放：日志出现缓存命中，无网络请求
- 断网：不崩、无歌词时显示曲目信息帧
- 繁简三档切换即时生效，不重新取词


## 9. 壳层行为（启动 / 托盘 / 设置 / 自启 / 日志 / 诊断）

### 9.1 启动顺序（顺序本身是契约）

1. 读设置 → 写日志 `[App] LyricsBar 启动，设置文件 {path}`
2. 自启动项自愈（见 9.4）
3. **`--diagnose`** → 跑完退出
4. **`--render-preview`** → 出图退出
5. **单实例**：命名互斥体 `Local\LyricsBar.SingleInstance`；非首实例**直接退出**（不激活旧窗口、不发 IPC）
6. 注册未处理异常兜底：界面线程异常只记日志，**不弹框、不退出**
7. 找任务栏（找不到 → 记 Error + 消息框 → 退出）
8. 建协调器 / 播放控制
9. 建歌词栏窗口 → `Show`（**先窗后托盘**）
10. 建托盘图标
11. 启动媒体链路（失败不阻断，弹气泡提示）
12. 启动工作集裁剪器

⚠️ 3、4 必须排在 5 之前，否则「程序已经开着」时自检会被静默吞掉。

退出顺序与启动镜像：设置窗 → 歌词栏 → 协调器 → 播放控制 → 托盘 → 裁剪器 → 释放互斥体。

### 9.2 托盘菜单（顺序固定）

```
显示歌词（勾选，勾选态由设置广播反推）
────
设置…              （左键单击图标也进这里）
重新停靠到任务栏
────
歌词同步：回到本首歌开头
歌词快退 10 秒
歌词快进 10 秒
打开日志
────
退出
```
Tooltip：`LyricsBar — 任务栏歌词`。图标用内嵌 `.ico`；取不到就运行时画一个 32×32 音符（别因为它崩）。

### 9.3 设置窗口

- 单页 9 组卡片（无 Tab），页头固定一行：「改动即时生效并自动保存」。
- 分组与内容：
  1. **显示**（11 项）：显示歌词栏、第二行、曲目信息块、封面、进度条、曲目信息块宽度、逐字擦亮、纯音乐时占用歌词行…
  2. **第二行优先**（3 预设：翻译→音译→下一句 / 音译→翻译→下一句 / 下一句优先）
  3. **鼠标操作**（1 项）
  4. **排版**：字体（可编辑下拉 15 款 + 「系统默认」）、加粗、斜体、字号、字距%、行距%、未唱不透明度%、对齐 4 选、中文转换 3 选
  5. **宽度与位置**：停靠 3 选、位置偏移、固定栏宽、固定宽/最大宽
  6. **外观**：文字颜色（输入框 + 9 个色块 + 预览）、对比阴影
  7. **曲目信息**：字体（跟随歌词字体/单独）、加粗、斜体、字号%、文字颜色（空=跟随）
  8. **歌词来源**：5 个复选框（动态生成）、匹配严格度
  9. **其它**：开机自启动、重新停靠、打开设置文件夹、状态行
- 底部：「恢复默认」「关闭」。
- 交互约定：选中即保存；**字体名手输要等失焦才保存**；滑块范围比模型宽时，保存前夹取并**回写控件值**（否则滑块停在非法位置）。
- 砍掉的三项（Rust 版不显示）：歌词渲染引擎（Native/WebView2）、强制软件渲染、兼容模式。

### 9.4 开机自启动

- 注册表 `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`，值名 `LyricsBar`，REG_SZ，**免管理员**。
- 值 = 当前 exe 的完整路径，**带引号**。（C# 版还要特判 `dotnet.exe` 启动的情形；Rust 单文件不需要，但要有「值已存在且路径不同 → 改写」的逻辑。）
- 状态**只以注册表为准**，不写进 `settings.json`。
- 失败：记 `[Startup]` Error，界面显示错误并把勾选**回拨**。
- 启动时 `SyncIfStale`：发现值与当前路径不同就改写，记 `登录启动项指向旧路径，已更新：{旧} → {新}`。

### 9.5 日志

- 文件 `%LOCALAPPDATA%\LyricsBar\lyricsbar.log`
- 行格式：`YYYY-MM-DD HH:mm:ss.fff [Level] [Category] message`；级别只有 `Info/Warning/Error`；异常另起一行附完整栈。
- **轮转：超过 1MB 时整体清空重写**（不 rename、不保留历史）。
- 写失败静默，日志自身**永不抛**、永不影响主流程。
- Category 全集（13 个，别自创）：`App`、`Settings`、`Startup`、`Tray`、`Memory`、`Diagnose`、`Preview`、`Cover`、`Icon`、`Lyrics`、`Media`、`Transport`、`Taskbar`。
- 验收要 grep 的锚点（Rust 版措辞保持一致）：
  `LyricsBar 启动，设置文件` / `已停靠到任务栏` / `歌词栏位置:` / `换歌:` / `取词结束: source=… score=…` / `行切换:` / `擦亮倒退:` / `未处理的界面线程异常。` / `程序已闲置超过 1 分钟` / `网易云位置改用特征码通道` / `网易云特征码通道读不到位置，退回内存扫描通道。` / `网易云内存锁定未通过健全性检查`

### 9.6 `--diagnose` 的输出契约

**注意：C# 版没有 PASS/FAIL、没有断言、不设退出码**（始终 0）。Rust 版**照做**，别自己发明打分表——它是一份人读的现场报告，全部写进 `[Diagnose]` 分类。

按顺序输出：
1. 自检开始横幅
2. 系统版本 / 架构 /（Rust 版改为）编译器与 crate 版本
3. 设置文件路径
4. 任务栏：块数、每块 DisplayName / DPI 缩放
5. SMTC manager 可用/不可用
6. 当前曲目（或「当前没有正在播放的媒体会话」）
7. 封面：data URI 长度 KB / 无
8. 网易云位置通道：未安装 / 来源非网易云则跳过 / 先等 5s 特征码、再等 20s 内存扫描，都没有 → 「这次会退回本地计时」
9. 网易云队列反查到的歌曲 id
10. 原始 SMTC 时间轴 dump：Start/End/Position/LastUpdatedTime/MinSeek/MaxSeek
11. 位置推进检查（1 秒 × 3 次，看 Position 与 IsPlaying）
12. 呈现链路自检：非空文本行 N/N、前 3 行、`投影结果: IsVisible=… 行下标=… 当前行=…`
13. 指定曲目试取词：来源 / 匹配分 / 格式 / 同步级别 / 行数 / 前 5 行 + 第二行样例
14. 结束横幅

`--diagnose "晴天" "周杰伦"` 指定曲目；缺省就是这两个。

### 9.7 工作集裁剪

- 每 30 秒巡一次；判据「闲置」= 无媒体会话或 `IsPlaying == false`
- 连续闲置 ≥ 1 分钟 → `EmptyWorkingSet(GetCurrentProcess())` **一次**，记 `[Memory] 程序已闲置超过 1 分钟，将闲置工作集交还操作系统。`
- **只裁一次**；恢复播放后下一轮闲置重新计时
- **播放中永不裁剪**（会掉帧）

**Rust 版留一个开关**：`LYRICSBAR_TRIM=0` 关闭裁剪，便于内存对比测量。

---

## 10. 数据契约：settings.json / 命令行 / 文件路径

### 10.1 `settings.json`

位置 `%LOCALAPPDATA%\LyricsBar\settings.json`。JSON 写法：缩进输出、保留 null（**不要省略**）、**枚举一律以名字落盘**（写成数字会让所有旧设置回落默认）。

**没有版本号、没有迁移代码**：新字段用 `null` 表示「未配置」，非法枚举/越界数值由 `Normalize()` 兜底（每次 Load 与每次 Apply 都要跑）。

| 字段 | 类型 | 默认 | 范围/说明 |
|---|---|---|---|
| `LyricsEnabled` | bool | true | 显示歌词栏 |
| `TwoLineLyricsEnabled` | bool | true | 第二行 |
| `LyricsSyllableHighlightEnabled` | bool | true | 逐字擦亮 |
| `LyricsCoverArtEnabled` | bool | true | 封面 |
| `LyricsProgressBarEnabled` | bool | true | 底部进度条 |
| `LyricsTextShadowEnabled` | bool | true | 对比阴影 |
| `LyricsShowTrackInfoWhenNoLyrics` | bool | true | 无歌词时占用歌词行 |
| `LyricsInfoLineFilterEnabled` | bool | true | 过滤「作词/作曲」信息行 |
| `LyricsMouseControlEnabled` | bool | true | 鼠标操作（关掉 = 点击穿透） |
| `LyricsTrackInfoBlockEnabled` | bool | true | 曲目信息块 |
| `AllowBrowserAndVideoLyrics` | bool | true | 允许浏览器/视频来源 |
| `LyricsFixedWidthEnabled` | bool | false | 固定栏宽 |
| `LyricsFontBold` / `LyricsFontItalic` | bool | false | 歌词加粗/斜体 |
| `LyricsTrackInfoFontBold` / `LyricsTrackInfoFontItalic` | bool | false | 信息块加粗/斜体 |
| `LyricsUnsungOpacityPercent` | int | 45 | 20–80，步 5 |
| `LyricsCharacterSpacingPercent` | int | 0 | 0–20 |
| `LyricsLineGapPercent` | int | 0 | 0–24，步 2 |
| `LyricsFixedWidthDip` | int | 240 | 80–600 |
| `LyricsFontSize` | double | 14 | 8–48 |
| `LyricsMaxWidthDip` | double | 640 | 120–2000 |
| `TaskbarOffsetDip` | double | 0 | 0–2000 |
| `LyricsTrackInfoWidthDip` | double | 0 | 0 = 自适应；或 40–400 |
| `LyricsTrackInfoFontScalePercent` | double | 100 | 50–200 |
| `LyricsBarHeight` | double | 40 | 24–96，**死设置**（保留但不参与布局） |
| `LyricsTextColor` | string | `#FFFFFFFF` | `#RRGGBB` / `#AARRGGBB` / 颜色名 |
| `LyricsTrackInfoTextColor` | string | `""` | 空 = 跟随歌词 |
| `LyricsArtistSeparators` | string | `/` | 歌手分隔符 |
| `FontFamily` | string? | null | null = 系统消息字体 |
| `LyricsTrackInfoFontFamily` | string? | null | null/空 = 跟随歌词字体 |
| `LyricsBarAlignment` | enum | `Center` | `Left` / `Center` / `Right` |
| `LyricsTextAlignment` | enum | `Center` | `Left` / `Center` / `Right` / `Split` |
| `LyricsChineseConversion` | enum | `None` | `None` / `SimplifiedToTraditional` / `TraditionalToSimplified` |
| `LyricsMatchStrictness` | enum | `Balanced` | `Lenient` / `Balanced` / `Strict` |
| `LyricsSecondaryLine` | object | `{Order: null}` | `null` = 默认序（下一句→翻译→音译） |
| `LyricsSource` | object | `{EnabledSourceIds: null}` | **`null` = 全启用；`[]` = 全关（不联网）；非空 = 仅这些 id** |

Rust 版**删除**（读到就忽略，不再写出）：`LyricsRendererEngine`、`DisableWebView2Gpu`、`WebView2CompatibilityMode`、`WebView2RendererTier`。

保存时机：**任何改动立即写盘**（原子写：临时文件 + `MoveFileEx(REPLACE_EXISTING)`）。没有「应用」按钮，没有退出保存。写失败只记 Warn，不弹框。

### 10.2 命令行

| 参数 | 行为 | 备注 |
|---|---|---|
| `--diagnose` | 环境 + 取词 + 投影的自检，写日志后退出 | 可跟 `"曲名" "歌手"`，缺省 `晴天` `周杰伦`；不建窗、不弹窗；退出码 0 |
| `--no-dock` | 不 `SetParent`，以 900×64 普通顶层窗口运行 | 用于分离「渲染问题」与「停靠问题」 |
| `--render-preview [目录]` | 出 14 张 PNG 后退出 | 默认 `%TEMP%\lyricsbar-preview` |
| 无参数 | 正常启动 | |

参数解析大小写不敏感；未知参数忽略。

### 10.3 文件与注册表

| 用途 | 位置 |
|---|---|
| 设置 | `%LOCALAPPDATA%\LyricsBar\settings.json` |
| 日志 | `%LOCALAPPDATA%\LyricsBar\lyricsbar.log` |
| 预览图 | `%TEMP%\lyricsbar-preview\*.png` |
| 单实例互斥体 | `Local\LyricsBar.SingleInstance` |
| 自启动 | `HKCU\Software\Microsoft\Windows\CurrentVersion\Run` → `LyricsBar` |

### 10.4 网络与隐私

- 只把「曲名 + 歌手（+ 时长/专辑用于打分）」发给歌词平台
- 不采集、不上报任何使用数据（**Rust 版也不许加遥测**）
- 网易云位置通道只读（§7.6）



---

## 11. 里程碑与每步验收

> 每个里程碑都必须**可运行、可测量**。先跑通再优化，内存数字每步记进 `PROGRESS.md`。

### M0 骨架（1–2 天）
窗口能创建、托盘能出现、日志能写、设置能读写、单实例生效。
**验收**：双击 exe → 托盘出现图标 → 右键菜单能退出；`settings.json` 自动生成；空闲私有工作集 ≤ 10MB。

### M1 静态渲染
用假数据画出：封面块 + 曲目信息 + 两行歌词 + 进度条，支持四种对齐与三种停靠。
**验收**：`--render-preview` 14 张图与 C# 版对拍（先对 6 张静态的）。

### M2 真实数据（单源）
SMTC 读取 + 网易云 LRC 取词 + 逐字擦亮 + 行切换 + 滚动。
**验收**：QQ 音乐/Spotify 放歌，歌词跟随；行号不回退；擦亮不倒退（日志里 `擦亮倒退` 为 0 次）。

### M3 交互
悬停分区、三按钮、滚轮切歌、单击激活、点击穿透开关。
**验收**：手动逐条过 §6.7 的表格；关掉鼠标操作后点击能穿到任务栏图标。

### M4 全源取词
五源并发、匹配打分、严格度三档、缓存、网易云 id 反查、繁简。
**验收**：用 §8.7 的 5 组样例（含同名曲）验证不串词；二次播放同曲命中缓存（日志有 `缓存命中`）。

### M5 网易云位置通道
特征码 + 内存扫描 + 仲裁 + 看门狗 + 托盘三项同步。
**验收**：网易云拖动进度条 ≤1s 跟上；暂停/随机切歌同步；模拟通道失效（改特征码）能退回扫描，日志有 `未命中`。

### M6 设置与壳层
全部设置项、设置窗口、自启动、诊断三开关、工作集裁剪。
**验收**：设置往返（改 → 存 → 重启 → 还在）；`--diagnose` 输出项齐全（§9.6）；自启动注册表正确。

### M7 收尾
内存达标、探针对齐、体积达标、文档与许可证、`ACCEPTANCE.md` 完成。
**验收**：§3 全部通过；发布产物 ≤ 8MB。

---

## 12. 坑与禁区

下面每一条都是 C# 版真踩过的坑，**照着避**，不要重犯。

### 12.1 窗口与渲染

1. **物理像素 vs DIP 混用**：`WM_MOUSEMOVE` 的 `lParam`、`SetWindowPos` 都是物理像素；字号、内边距是 DIP。150% 缩放下混用会让按钮永远点不到（C# 版踩过）。
2. **`SetParent` 前必须先换 `WS_CHILD`**，且 `WS_EX_NOACTIVATE` 常驻。
3. **切 `WS_EX_TRANSPARENT` 要同步清「指针在内」状态**，否则按钮凭陈旧状态弹出。
4. **截断不要交给 DirectWrite 自动处理**：会换行叠字。自己量前缀 + `…`。
5. **上滚动画收尾必须落最新帧**，否则擦亮从 0 重扫。
6. **无歌词不能返回 Hidden**：整窗透明会把封面和曲目信息一起抹掉。
7. **动画闲置要退订**：不重绘时 0 CPU；磨砂/模糊的 effect 不用了要摘掉，否则文字多一遍栅格化而发糊。
8. 字距 > 0 时只能逐字排布（DirectWrite 没有 letter-spacing），拉丁文观感会与浏览器略有差异——这是已知限制，写进 README。

### 12.2 媒体与位置

9. **别信「网易云时间轴恒为 0」**：它其实会周期性上报 0–1.5 秒的**脏值**（真机日志：84 次跳变中 74 次向后且全 ≤3s）。无校验直接采信就会不停把歌词拽回第一行。
10. **「值在合理区间 + 按 1 倍速推进」不足以说明锁对了**：真机上锁到过一个从 12:39 起算的全局计时器（4800s、换歌不归零）。
11. **换歌要清五样**：仲裁历史、内存看门狗、健全性状态、冻结标志、手动 offset。
12. **看门狗必须在钉基线之后调用**；elapsed 要 clamp 到 `[0,1]s`（手动同步会并发重读）。
13. **`1601-01-01` 是 WinRT 的占位时刻**，不能当外推基准。
14. **只扫 `MEM_PRIVATE` 会漏**：网易云位置在 Chromium 共享内存里。
15. **特征码通道不要套看门狗/健全性**（中途播放与本地计时天然差一大截）。
16. **封面迟到一拍不能被当作新曲缓存**，否则整首错图。
17. **同名曲不许随便挑一个 id**：命中即满分，界面根本看不出错。
18. **不要用模拟按键代替 SMTC**。

### 12.3 取词与解析

19. **网易云**：weapi 是双 AES + 每次随机 16 位密钥；eapi 缺 header 的 `buildver`/`requestId` 直接 `-460`；明文请求必被封。
20. **QQ**：新接口是「HTML 注释包裹的 XML」，先剥 `<!--` / `-->`；`content` 是 **hex** 不是 base64；旧接口是 jsonp，漏剥前缀必失败；搜索若同时发 `ct=11` 和 `cv` 返回空；`<em>` 高亮必须剥掉，否则标题打分失真。
21. **酷狗**：`candidates` 为空 ≠ 无歌词（可能被风控）；KRC 的 XOR key 是 16 字节、解压后还要丢**首字符**；KRC 没有译文。
22. **汽水**：固定设备参数缺一个就 400；歌词只在 douyin h5 端点。
23. **LRCLIB**：不报 UA 直接 403；`duration` 是精确值不是容差。
24. **译文配对容差 0.5s，超差不能沿用上一句**，否则整段译文错位。
25. **QRC 相对偏移不还原 → 音节零长度、擦亮不动**。
26. **末行 End 必须补齐**（`start+5` 兜底），否则进度条与末句永远不结束。
27. **「失败」与「确认无歌词」必须分开**：前者重试 3×15s，后者立即显示曲目信息帧。
28. **占位文本过滤**：`暂无歌词` / `instrumental` 会带时间戳通过解析；信息行占比 > 0.5 时整体放弃。

### 12.4 数据与壳层

29. **枚举以名字落盘**；`null` 与 `[]` 在 `LyricsSource` 里语义相反（全开 vs 全关），JSON 里必须保留 null。
30. **`Normalize()` 每次 Load 与 Apply 都要跑**（没有迁移代码，全靠它兜）。
31. **改一次存一次**，无「应用」按钮。
32. **日志超 1MB 是清空不是滚动**；日志失败不许影响主流程。
33. **工作集裁剪只裁一次、只在非播放时裁**，别写成定时循环裁。
34. **单实例不激活旧窗口**、**界面线程异常不退出**——都是有意的。
35. **`--diagnose` 必须在单实例检查之前**。
36. 界面滑块范围比模型宽时，保存前夹取并回写控件值。

### 12.5 禁区（做了就判不合格）

- 引入 WebView2 / wry / Tauri / Electron / .NET 宿主
- 对网易云进程写入、注入、挂钩、提权
- 加遥测、加自动更新、加多语言、加竖向任务栏适配
- 把 `settings.json` 的枚举改成数字、或省略 null
- 播放中调用 `EmptyWorkingSet` 换「好看的数字」
- 为了过验收而在测量脚本里做手脚

---

## 13. 内存测量方法（必须用同一套口径）

### 13.1 口径

- **私有工作集（Private Working Set）**：任务管理器「内存」那一列，等价于 `Get-Counter '\Process(name)\Working set - private'`
- **总工作集**：`WorkingSet64`
- **私有提交**：`PrivateMemorySize64`
- 每 100ms 采一次，连续 60 秒，报**峰值 / 均值 / 稳态**

### 13.2 脚本（PowerShell，直接可用）

```powershell
param([Parameter(Mandatory)][string]$ProcessName, [int]$Seconds = 60)
$proc = Get-Process -Name $ProcessName -ErrorAction Stop | Select-Object -First 1
$name = $proc.ProcessName
$samples = @()
$deadline = (Get-Date).AddSeconds($Seconds)
while ((Get-Date) -lt $deadline) {
    $p = Get-Process -Id $proc.Id -ErrorAction SilentlyContinue
    if (-not $p) { break }
    $priv = (Get-Counter "\Process($name)\Working set - private" -ErrorAction SilentlyContinue).CounterSamples.CookedValue
    $samples += [pscustomobject]@{
        WS     = [math]::Round($p.WorkingSet64 / 1MB, 1)
        PrivWS = [math]::Round($priv / 1MB, 1)
        PrivMB = [math]::Round($p.PrivateMemorySize64 / 1MB, 1)
        Threads = $p.Threads.Count
        Handles = $p.HandleCount
    }
    Start-Sleep -Milliseconds 100
}
$samples | Measure-Object WS, PrivWS, PrivMB, Threads, Handles -Minimum -Maximum -Average |
    Format-Table Property, Minimum, Maximum, Average -AutoSize
```

### 13.3 场景（每个都测）

| 场景 | 操作 | 关注 |
|---|---|---|
| 冷启动空闲 | 启动后不播放，等 90 秒（触发裁剪） | 私有工作集 ≤ 12MB |
| 播放中稳定 | 放一首 4 分钟带逐字歌词的歌，测 3 分钟 | 峰值 ≤ 28MB |
| 换歌 10 次 | 每首停 20 秒 | 峰值是否单调上涨（泄漏检测） |
| 网易云通道 | 用网易云放歌 + 拖 3 次进度条 | 扫描峰值增量 ≤ 10MB |
| 长时间 | 连续 2 小时 | 增长 ≤ 2MB |

### 13.4 反例（这些「省内存」不算数）

- 把页面交换出去（`EmptyWorkingSet`）导致切回时卡顿 → 只允许空闲裁剪，播放中裁剪要记录并说明
- 播放中频繁 GC/释放纹理造成掉帧
- 把歌词行做成懒加载导致滚动时闪烁

---

## 14. 交付物

1. `lyricsbar.exe`（≤ 8MB，单文件，解压即用）
2. 源码（`cargo build --release` 可复现）
3. `ACCEPTANCE.md`：§2.1 的 21 条逐条「操作/预期/实测」
4. `PROGRESS.md`：每个里程碑的内存数字（用 §13 脚本）
5. `--render-preview` 的 14 张 PNG 与 C# 版对比图
6. `README.md`（Rust 版）：构建、运行、限制
7. `THIRD-PARTY-NOTICES.md`：依赖清单与许可证
8. 一份「与 C# 版的差异说明」：砍了什么（WebView2 路径）、为什么、影响哪些设置项

### 许可证注意

- 上游 AF Media Bar 是 MIT；C# 版的 `LruCache` 来自 FluentFlyout，是 **GPL-3.0-or-later**。
- **不要逐行搬运 C# 代码**。Rust 版按本文档的**行为描述**重新实现；LRU 自己写 30 行即可。
- 网易云特征码的出处（Kxnrl 项目）许可证待核实，同样只按行为重写，不搬代码。
- 结论：Rust 版可作为 MIT 发布，前提是**不包含**任何 GPL 源码。

---

## 附：执行方的自查顺序（建议）

1. `cargo build --release` → 产物 ≤ 8MB，`dumpbin /dependents` 里没有 vcruntime
2. 启动 → 空闲 90s → 跑 §13 脚本，记录数字
3. 放一首带逐字歌词的歌 → 再跑一次，记录数字
4. `--render-preview` → 与 C# 版 14 张图逐张对比
5. `--diagnose` → 逐项对照 §9.6
6. 手动过 §2.1 的 21 条
7. 写 `ACCEPTANCE.md` / `PROGRESS.md`，提交
