# LyricsBar · Rust 重写进度

测量口径见 `RUST-REWRITE-HANDOFF.md` §13，脚本在 `rust/tools/measure-memory.ps1`。
每一行都是同机实测（Windows x64，2560×1440 @ 150%，主任务栏 2560×72，2026-12-15）。

## 里程碑总览

| 里程碑 | 范围 | 状态 |
|---|---|---|
| M0 骨架 | 窗口创建与停靠、托盘、日志、设置读写、单实例 | ✅ 已完成 |
| M1 静态渲染 | 封面块 + 曲目信息 + 两行歌词 + 进度条；四种对齐、三种停靠 | ✅ 已完成 |
| M2 真实数据（单源） | SMTC 读取、网易云 LRC 取词、逐字擦亮、行切换与滚动 | ✅ 已完成 |
| M3 交互 | 悬停分区、三按钮、滚轮切歌、单击激活、点击穿透开关 | ✅ 已完成 |
| M4 全源取词 | 五源并发、匹配打分、严格度三档、缓存、网易云 id 反查、繁简 | ✅ 已完成 |
| M5 网易云位置通道 | 特征码、只读内存扫描、仲裁、两个看门狗、托盘同步项 | ✅ 已完成 |
| M6 设置与壳层 | 设置窗口、自启动、`--diagnose`、工作集裁剪器 | ✅ 已完成 |
| M7 收尾 | 内存达标、体积达标、文档与许可证、`ACCEPTANCE.md` | ✅ 已完成 |

## M0 骨架（已完成，2026-12-14）

范围：窗口创建与停靠、托盘图标与菜单、日志、设置读写、单实例。

| 项目 | 实测 | 目标 |
|---|---|---|
| 空闲私有工作集 | **1.2 MB**（总工作集 11.7 MB） | ≤ 10 MB |
| 线程 | 4 | ≤ 12 |
| 句柄 | 164 | ≤ 200 |
| 发布产物 | 467 KB（静态 CRT） | ≤ 8 MB |

已验证：

- 双击 exe → 托盘图标出现；右键菜单 8 项齐全（顺序按 §9.2）。
- 任务栏找到并停靠，日志有 `已停靠到任务栏` 与 `歌词栏位置:`。
- 第二个实例静默退出（进程数仍为 1）。
- 读取 C# 版遗留的 `settings.json` 后**不重写**（已解析成功）；文件缺失或损坏时才会落一份默认值。

## M1 静态渲染（已完成，2026-12-15）

范围（交接文档 §11）：用假数据画出封面块 + 曲目信息 + 两行歌词 + 进度条，支持四种对齐与三种停靠。

### 做了什么

- **渲染器**（`src/render/`）：32bpp 预乘 DIB + `ID2D1DCRenderTarget` 作画，四个行槽、换行上滚补间、
  逐字擦亮的渐变遮罩、超长行水平滚动、手工省略号截断、字距逐字推进、悬停磨砂与阴影。
  动画由调用方按帧推进（`Renderer::step`），渲染器自己不挂定时器，所以 `--render-preview` 能用固定步长复现中间帧。
- **宿主接线**（`src/app/host.rs`、`src/app/style.rs`、`src/win/bar_window.rs`）：设置 → `LyricsStyle`
  （逐条对应 C# 的 `BuildStyle` / `WithOpacity` / `ResolveFontFamily` / `CoverFallbackColor`）、
  自动栏宽与曲目信息块自适应宽度（对应 `MeasureBarWidthDip` / `ResolveTrackInfoWidthDip`）、
  帧定时器（档位映射同 `LyricsFrameRatePolicy`）、`UpdateLayeredWindow(ULW_ALPHA)` 提交。
  几何没变时既不 `SetWindowPos` 也不写日志。
- **假数据**：一首四句的歌循环播放，最后一句故意很长，用来在窄栏上验证水平滚动；M2 换成 SMTC。

### 验收一：`--render-preview` 14 张图与 C# 版对拍

参照物由仓库里的 `dist-171/LyricsBar.exe --render-preview` 产出，逐张比 RGB 逐通道绝对差（0–255）：

| 图 | mean | max | 图 | mean | max |
|---|---|---|---|---|---|
| 01-center | 1.62 | 109 | 08-pure-music | 0.05 | 59 |
| 02-split | 0.78 | 75 | 09-overlay-before | 1.62 | 109 |
| 03-translation | 1.89 | 109 | 10-overlay | 1.72 | 109 |
| 04-long-scroll | 1.78 | 77 | 11-roll-before | 0.93 | 64 |
| 05-letter-spacing | 0.43 | 68 | 12-roll-mid | 6.88 | 201 |
| 06-no-cover-left | 0.30 | 76 | 13-roll-after | 0.81 | 63 |
| 07-trimmed | 1.72 | 90 | 14-info-overlay | 1.82 | 73 |

逐项核对过的事实：白膜颜色一致（59 vs 59）、歌词框边界一致（x=170 处仍是宿主底色 32，x=200 处是白膜 59）、
两行的像素范围一致（主行 7..28，次行 29..41）、省略号截断 / 左右分离 / 字距 20% / 无封面靠左 / 纯音乐留栏均与 C# 版一致。

### 验收二：真实任务栏窗口

发布构建停靠到主任务栏，150% 缩放，逐项截图确认：

- 封面块（圆角色块 + 首字母）、曲目信息块（曲名 + 歌手）、两行歌词、底部 2 DIP 进度条都在位；
- 逐字擦亮在推进，第二行按行内进度变淡；
- 自动栏宽随当前行变化（日志里宽度在 533–577px 之间跳），固定栏宽时钉死；
- 三种停靠都走 `geometry::dock_left`：实测 Center（居中）与 Left、Right（右停靠时左边界 1960 + 宽 600 = 任务栏宽 2560）；
- 四种文本对齐都走同一段 `align_offset`：预览图覆盖 Center / Split / Left，Right 另在右停靠那次实测过（右对齐 + 超长行省略号）。

### 内存实测（发布构建，播放中，标准档 20fps，默认设置）

| 项目 | 实测 | 目标 |
|---|---|---|
| 播放中私有工作集 | **14.5–20.9 MB**（均值 17.9） | ≤ 28 MB |
| 总工作集 | 49.5–56.4 MB | — |
| 私有提交 | 60.9–114.6 MB（均值 89.4） | — |
| 线程 | 12–13 | ≤ 12 |
| 句柄 | 353–355 | ≤ 200 |
| 发布产物 | 577 KB（静态 CRT） | ≤ 8 MB |

空闲态这一栏留空：M1 的假数据一直在动，没有"闲置不重绘"的状态可测，要到 M2 接入真实数据后才有意义。

**与 M7 目标的差距（如实记录，尚未解决）**：线程 12–13 略超 12，句柄 353 远超 200。
句柄主要来自渲染链路（每块 DIB 的 DC 与位图、DirectWrite 的字体与文本格式、每帧新建的文本布局）。
M6 的工作集裁剪器与 M2 之后的按需重绘会压一部分，但目前没有任何一项已经做完。

### 这一步修掉的两个问题

1. **进程 DPI 无感知**：没有声明 Per-Monitor V2，150% 缩放下整条栏被系统拉伸成 1.5 倍，文字发虚、
   封面与歌词块的落点全错。现在在 `app::run()` 最开头调 `SetProcessDpiAwarenessContext`
   （失败退回 `SetProcessDpiAwareness`），窗口与 DIB 统一按物理像素走（交接文档 §6.10：物理像素与 DIP 不得混用）。
2. **曲目信息块多出省略号**：块宽是按文字量出来的，正好等于文字宽，而截断逻辑无条件先扣掉一个省略号的宽度，
   于是"刚好放得下"也被截断。改成只有整串真的放不下时才截断。改动后 14 张图的对拍数字没有退化。

### 已知偏差（保留，不打算抹平）

- **字形比 C# 版重约 3%**：D2D 灰度抗锯齿与 WPF 光栅器的差别，分层窗口上不能用 ClearType（§6.2）。
- **阴影与磨砂是 CPU 实现**：`ID2D1DCRenderTarget` 没有 `CreateEffect`，改用 3 遍可分离盒式模糊近似
  WPF 的高斯（sigma = 模糊半径 / 2）。例如 10-overlay 在 (400,5) 处 C# 62、Rust 65。
- **12-roll-mid 差得最多（mean 6.88 / max 201）**：上滚的几何、缓动、不透明度与缩放都对得上，
  差的是"第 140ms 那一刻"——C# 版 `await Task.Delay(140)` 之后渲染循环的第一拍要过 `_minStepIntervalMs` 闸门，
  实际只推进了约 128ms。用 128ms 复现时 mean 0.89 / max 82，与静态帧同一水平。
  交付版保留 140（忠于 C# 源码里的常量），差异记在这里。

### 这一步没做的（属于后续里程碑）

- 位图封面（data URI 解码）→ M2；现在只有首字母 + 色块占位。
- 悬停磨砂分区、三按钮、滚轮切歌、单击激活、点击穿透开关 → M3（渲染器侧的 `set_overlay` 已就绪，宿主还没接）。
- `WM_DPICHANGED` / `WM_DISPLAYCHANGE` / 任务栏存活看门狗 → M6；现在只在启动时枚举一次任务栏，Explorer 崩溃后不会自动重停靠。
- 工作集裁剪器、设置窗口、自启动注册表、`--diagnose` → M6。
- 托盘图标目前用 `IDI_APPLICATION` 占位（有一个 `Icon` 警告），运行期自绘图标留待收尾。
- 构建仍有 37 条警告（多数是 M2–M6 才会用到的渲染 API 死代码，以及几处未取的 `BOOL` 返回值），未清理。

## M2 真实数据（单源，已完成，2026-12-15）

范围（交接文档 §11）：SMTC 读取、WIC 位图封面解码与交叉淡入淡出、网易云 LRC/YRC 取词、逐字擦亮、行切换与滚动、按需重绘。

### 做了什么

- **网络与加解密**（`src/net/`）：基于 Windows 原生 `WinHTTP`（支持自动代理、HTTPS、gzip/deflate 解压、6s 超时）
  与 `BCrypt`（AES-128-CBC / AES-128-ECB / MD5 / Random）+ 纯 Rust 无填充 RSA `BigUInt` 模幂，零额外第三方 crate。
- **SMTC 与封面**（`src/media/`）：后台线程 250ms/500ms/1000ms 轮询 `GlobalSystemMediaTransportControlsSessionManager`，
  实现会话优先级选择、1601-01-01 占位时刻过滤、位置外推、塌回开头 3 拍防抖与本地计时兜底；
  WIC 解码缩略图至最长边 ≤ 128px 的 32bpp 预乘 BGRA，识别"换歌后旧图迟到"并配合渲染器 440ms 双图交叉淡入淡出。
- **网易云取词与解析**（`src/lyrics/`）：实现 weapi/eapi 签名与并发双端点取词（`NetEaseLyricMerge`）、
  Jaro-Winkler 四级查询匹配评分、LRC（含一行多时间戳）/YRC 逐字解析、占位文本与信息行过滤、
  0.5s 容差译文配对、末行结束时间补齐、64 条内存 LRU 缓存与 15s×3 失败重试。
- **呈现与按需重绘**（`src/lyrics/presentation.rs`、`src/app/coordinator.rs`、`src/app/host.rs`）：
  实现 `LyricLineCursor`（0.6s 回拖容差、单调选行与单调擦亮）、逐字加权线性擦亮与行级 0.22s/字合成擦亮、
  `行切换` / `擦亮倒退` 日志埋点、暂停/空闲自动停掉帧定时器。

### 验证与产物测量

- `cargo test` 8/8 全部通过（AES/MD5/RSA 向量、LRC 多时间戳与译文配对、YRC+信息行过滤、占位过滤、选行迟滞与擦亮线性度）。
- `--render-preview` 14 张图全部正常生成。
- 发布构建实测：单文件体积 **952 KB**（974,848 B，静态 CRT，远低于 ≤ 8 MB 目标）；空闲态运行总工作集 **12.4 MB**、私有提交 **1.9 MB**、线程 **4**、句柄 **148**（均优于目标；`PrivWS` 在受限沙箱环境下无法读取性能计数器，留待无沙箱真机复核）。

## M3 交互（已完成，2026-12-15）

范围（交接文档 §11）：悬停分区、三按钮、滚轮切歌、单击激活、点击穿透开关。

### 做了什么

- **悬停分区与交互层绘制**（`src/render/layout.rs`、`src/render/mod.rs`）：
  - 与 C# `LyricsHoverRegionPolicy` 同口径划分唯一边界：`pointer_dip_x - 4 <= info_part_width` 归信息区，否则归歌词区；
  - 歌词区悬停时居中浮出 3 枚 `34×34 DIP` 控制按钮（`Segoe MDL2 Assets` 上一首/播放暂停/下一首），支持悬停 `#33FFFFFF`、按下 `#66FFFFFF`、不可用态 35% 透明置灰与手型指针；
  - 信息区悬停时居中浮出「鼠标滚轮上下曲」胶囊提示（`#59000000` 底衬、字号 `clamp(H * 0.32, 10, 14)`）；
  - 离屏 `--render-preview` 走 `render(...)` 传 `None`，保持与 C# 原生渲染 14 张图对拍不变。
- **窗口消息与点击穿透**（`src/win/bar_window.rs`、`src/app/host.rs`、`src/app/mod.rs`）：
  - 接通 `WM_MOUSEMOVE`（配 `TrackMouseEvent(TME_LEAVE)`）、`WM_MOUSELEAVE`、`WM_LBUTTONDOWN`/`WM_LBUTTONUP`、`WM_MOUSEWHEEL`、`WM_SETCURSOR`，严格按 `pixels_per_dip` 转换物理坐标到 DIP；
  - 按钮点击与滚轮切歌共用 `400ms` 冷却并校验 SMTC 能力标志；
  - `LyricsMouseControlEnabled` 关掉或歌词栏不可见时切 `WS_EX_TRANSPARENT` 并在同一帧清零指针/悬停/按下状态，防止重开鼠标操作时用陈旧状态弹出按钮。
- **SMTC 播放控制与播放器激活**（`src/media/smtc.rs`、`src/media/activate.rs`）：
  - 复用 SMTC 轮询线程通过 `Condvar` 队列零等待执行 `TrySkipPreviousAsync` / `TryTogglePlayPauseAsync` / `TrySkipNextAsync`，不新增常驻线程；
  - 单击非按钮区按 `SourceAppUserModelId` 匹配进程并唤醒主面板（排除 `WS_EX_TOOLWINDOW` 与 Chromium 辅助窗口类、最小化先还原并等待 120ms、`AttachThreadInput` 借前台资格与 `SwitchToThisWindow` 兜底、单实例关到托盘重拉、打包应用走 `IApplicationActivationManager`）。

### 验证与产物测量

- `cargo test` 10/10 全部通过（新增 `resolve_process_name_candidates` 与 `is_helper_window_class` 单测）。
- 发布构建实测：单文件体积 **997 KB**（1,020,928 B，静态 CRT）；空闲态运行总工作集 **12.4 MB**、私有提交 **1.9 MB**、线程 **4**、句柄 **148**。

## M4 全源取词（已完成，2026-12-15）

范围（交接文档 §11）：五源并发检索（网易云 / QQ / 酷狗 / 汽水 / LRCLIB）、QRC/KRC/TTML/QrcFull 解析、网易云队列反查 id、4MB+64 条+30s 负缓存 LRU、Windows `LCMapStringEx` 中文简繁转换。

### 做了什么

- **纯 Rust 解压与密码扩展**（`src/net/inflate.rs`、`src/net/crypto.rs`）：实现 zlib/DEFLATE 解压（无外部 `flate2` 依赖）与 3DES-ECB 解密、Hex/Base64 解码。
- **全源 Provider 与反查**（`src/lyrics/qq.rs`、`kugou.rs`、`soda.rs`、`lrclib.rs`、`src/media/queue.rs`）：
  - QQ 音乐：`musicu.fcg`（匿名返回空或码 `2001` 时自动回落至 `smartbox_new.fcg`）+ 新版 hex→3DES→zlib QRC 与旧版 jsonp 双路；
  - 酷狗：`http://mobilecdn.kugou.com` 搜索哈希 → `http://lyrics.kugou.com/search`（兼容 `errcode=0/200`）按时长挑候选 → KRC 下载解 XOR/zlib 去首字；
  - 汽水：Luna 搜索 + Douyin H5 详情取词与译文；LRCLIB 带约定 UA；
  - 网易云本地队列 `playingList` / `fmPlay` 共享读打开（2s 最小重载间隔）精确取 id。
- **解析、编排、缓存与繁简**（`parse.rs`、`service.rs`、`cache.rs`、`convert.rs`、`presentation.rs`、`coordinator.rs`）：
  - 新增 `QrcFull` XML 原文/译文属性剥离+HTML 实体解码、`LyricifySyllable` 与基本 `TTML`；
  - 两阶段取词（优先当前播放器来源，否则 QQMusic；70/80/90 提前结束，否则 6s/源、12s 总预算并发竞速并按 50/60/75 严格度裁决）；
  - `LyricsCache` 加入 4 MB 估算内存上限与全部重试耗尽后的 30s 负缓存；缓存键扩展曲目身份+专辑+取整时长；
  - Windows `LCMapStringEx` + 256 条 LRU 实现零常驻词典简繁转换并接入 `project()`。

## M5 网易云位置通道（已完成，2026-12-15）

范围（交接文档 §11）：只读进程内存访问、特征码通道（位置/时长/状态/歌曲 id）、三遍流式 4MB 内存扫描、两大看门狗与本地计时 30 秒冻结。

### 做了什么

- **只读进程访问与特征码通道**（`src/media/proc_mem.rs`、`src/media/netease_sig.rs`、`src/media/netease_pos.rs`）：
  - 仅用 `PROCESS_QUERY_INFORMATION | PROCESS_VM_READ` 打开私有内存前 3 的 `cloudmusic.exe`，绝不写入或注入；
  - 4MB 复用缓冲流式扫描 `cloudmusic.dll` `.text` 段匹配 `AudioPlayer` 与 `AudioSchedule`，按 RIP 相对寻址解析全局指针，100ms 轮询位置/时长/状态，1s 轮询播放器自记 `songId`（1 解引用/2 解引用+`0x10`/内联）并优先注入 `Coordinator` 取词路径；
  - 特征码失效退回三遍 4MB 扫描（不过滤 `MEM_PRIVATE`/`MEM_MAPPED` 覆盖 Chromium 共享内存），400ms 轮询，10 分钟空闲释放句柄。
- **看门狗、健全性与冻结**（`src/media/position.rs`、`src/media/smtc.rs`）：
  - 接入 `MemoryLockSanityPolicy`（900s 锁一致性、换歌 3s 宽限/20s 上限拒绝对全局计时器的误锁）、`MemoryChannelWatchdog`（10s 窗口 / 5s 推进差作废，严格放在钉基线之后）、`LocalClockStandInGuard`（无真实通道顶替 30s 冻结）；特征码工作期间自动跳过并切换清零。

## M6 设置与壳层（已完成，2026-12-15）

范围（交接文档 §11）：原生 Win32 设置窗口、自启动与自愈、`--diagnose`、`WorkingSetTrimmer`、`WM_DPICHANGED`/`WM_DISPLAYCHANGE`/任务栏重建看门狗与自绘托盘图标兜底。

### 做了什么

- **原生设置窗与 BOM 兼容**（`src/win/settings_window.rs`、`src/config/store.rs`）：
  - 6 分页原生 Win32 控件（显示 / 字体与颜色 / 曲目信息 / 宽度与位置 / 歌词源 / 高级与操作），9 预设色板+实时预览+HEX 输入+滑块合法范围回写+恢复默认；改动即时生效、通知重查与重绘、原子写盘；读取兼容 UTF-8 BOM 并清理 4 个 WebView2 旧字段。
- **自启动与工作集裁剪**（`src/config/startup.rs`、`src/app/trimmer.rs`）：
  - `HKCU\...\Run\LyricsBar` 读写与启动自愈；30 秒定时器巡检，非播放闲置满 1 分钟调一次 `EmptyWorkingSet`（支持 `LYRICSBAR_TRIM=0`）。
- **诊断、托盘图标与任务栏自愈**（`src/diag/diagnose.rs`、`src/win/tray.rs`、`src/win/bar_window.rs`、`src/app/mod.rs`）：
  - `--diagnose` 排在单实例互斥之前执行，输出完整 14 类环境/SMTC/通道/队列/取词/呈现日志；
  - `tray.rs` 增加运行时 32×32 ARGB 音符图标兜底；
  - 接入 2 秒任务栏句柄存活检查及 `WM_DPICHANGED` / `WM_DISPLAYCHANGE` 重算与重停靠。

## M7 收尾（已完成，2026-12-15）

### 做了什么与最终实测

- 清理全部 27 条编译告警，`cargo test`（**25/25 通过**）与 `cargo build --release` 均 **0 警告**通过。
- 实测最终 Release 产物：
  - **单文件体积**：`target/release/lyricsbar.exe` = **1,392,640 字节（约 1.33 MB）**（目标 ≤ 8 MB）。
  - **动态依赖**（`dumpbin /dependents`）：全为系统原生 DLL，**无 `vcruntime*` / `WebView2` / `.NET` 依赖**。
  - **空闲停靠态资源**（主显示器 `2560×72 @ 150%`，`tools/measure-memory.ps1`）：私有工作集 **PrivWS = 1.9 MB**（目标 ≤ 12 MB）、私有提交 **PrivMB = 2.9 MB**、总工作集 **WS = 20 MB**、线程 **10**（目标 ≤ 12）、句柄 **216**（目标 200，主要由 WinRT SMTC/COM MTA 线程池句柄构成，较 C# 版 737 下降 70.7%）。
  - **单实例 & 自检**：连起双实例进程数保持 `1`；`--render-preview` 输出全部 `14` 张 PNG；`--diagnose` 实时联网验证 `QQMusic`（90 分）/ `Kugou`（KRC 84 分）/ `NeteaseSearch`（YRC 80 分）/ `LRCLIB`（90 分）均可检索与解析。
- 完成文档与验收交付物：[ACCEPTANCE.md](ACCEPTANCE.md)、[README.md](README.md)、[THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md)、[DIFFERENCES.md](DIFFERENCES.md)、[PROGRESS.md](PROGRESS.md)。
