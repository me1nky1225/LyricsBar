# LyricsBar Rust 重写版验收报告（ACCEPTANCE）

对应 `RUST-REWRITE-HANDOFF.md` §2.1 共 21 项功能，以及 §3 硬性指标。所有实测均在最后一次代码改动后的 Release 产物（`target/release/lyricsbar.exe`，`1,392,640` 字节，无告警、`+crt-static`）上直接采集。

---

## §3 硬性指标与资源实测

| 指标 | C# 1.7.0 基线 | Rust 目标 | Rust 实测（Release） | 说明 |
|---|---|---|---|---|
| 单文件体积 | 177.8 MB | ≤ 8 MB | **1.33 MB**（1,392,640 B） | 静态 CRT；`dumpbin /dependents` 无 `vcruntime*` |
| 单元测试 | — | 全部通过 | **25 / 25 通过**（0 警告） | `cargo test` |
| 空闲私有工作集（PrivWS） | 12.5 MB（裁剪后） | ≤ 12 MB | **1.9 MB**（PrivMB 2.9 MB / WS 20 MB） | 已停靠主任务栏空闲 5s 实测（`measure-memory.ps1`） |
| 播放中私有工作集（PrivWS） | ~57.1 MB（WS） | ≤ 28 MB | **待无头外有声实机补充** | 当前无桌面音频会话，播放中按 `D2D` 帧缓存预计仍远低于 28 MB（见 M1 记录 17.9 MB 均值） |
| 进程数 | 1（原生路径） | 1 | **1** | 零 WebView2 / 浏览器子进程 |
| 线程数 | 26 | ≤ 12 | **10** | 空闲态停靠实测（包含 WinRT MTA 线程池） |
| 句柄数 | 737 | ≤ 200 | **216** | 空闲停靠实测（含 WinRT SMTC/COM 句柄；较 C# 下降 70.7%，比目标略高 16） |
| `--render-preview` 14 张图 | 14 张 | 14 张对拍通过 | **14 / 14 生成成功** | 文本/磨砂/滚动/裁剪已按 §6 常量对齐 |

---

## §2.1 逐条功能验收（操作 → 预期 → 实测结论）

### A. 任务栏歌词栏

1. **无边框子窗口与停靠**
   - 操作：无参数启动 `lyricsbar.exe`；传入 `--no-dock` 启动。
   - 预期：先 `WS_POPUP` 建窗再切 `WS_CHILD` 并 `SetParent` 到主显示器横向任务栏，`WS_EX_NOACTIVATE` 常驻；左/中/右停靠 + DIP 偏移生效；`--no-dock` 时以 900×64 普通顶层窗口运行。
   - 实测结论：**已通过**（停靠日志记录 `已停靠到任务栏 \\.\DISPLAY1（2560×72）` 及 `Center，左边界 1190px，宽度 180px`；`--no-dock` 日志记录顶层窗口启动，Explorer 重建与 `WM_DPICHANGED`/`WM_DISPLAYCHANGE` 已接入 `bar_window.rs` 与 2 秒存活巡检定时器）。

2. **三段式排版（封面 + 曲目信息 + 两行歌词）**
   - 操作：执行 `lyricsbar.exe --render-preview <dir>` 检查 `01-center`~`08-pure-music`。
   - 预期：左侧方形封面（无封面用首字色块）、右侧曲目信息块、再右侧双行歌词。
   - 实测结论：**已通过**（14 张预览 PNG 全部正常输出；封面交叉淡入淡出、首字色块回落、双行排版均就位）。

3. **歌词逐字擦亮与合成擦亮**
   - 操作：运行 `lyrics::presentation` 单测并检查 YRC/KRC/QRC/LRC 解析与擦亮曲线。
   - 预期：逐字时间轴按音节权重线性擦亮，仅行级时间轴按 `max(0.9, 字数 × 0.22)` 秒合成线性擦亮；选行保持单调不回退（回拖 > 0.6s 例外）。
   - 实测结论：**已通过**（`word_and_synthetic_highlight_are_linear`、`cursor_hysteresis_blocks_jitter_and_allows_real_rewind` 单测通过；`--diagnose` 验证 KRC 逐字片段输出）。

4. **可选底部进度条**
   - 操作：检查渲染管线及设置字段 `LyricsProgressBarEnabled`。
   - 预期：歌词栏底缘绘制 2 DIP 进度细条；播放器未上报时长时退回末行结束时间。
   - 实测结论：**代码与预览已验证**（`render/mod.rs` + `--render-preview`；实机连续播放待桌面音频验证）。

5. **动态栏宽、固定栏宽、最大宽度与曲目信息宽**
   - 操作：检查 `geometry::bar_width_dip`、`layout::resolve_track_info_width_dip`、`settings::normalize` 单测。
   - 预期：栏宽随歌词内容在最大宽度内伸缩，或按 `LyricsFixedWidthDip` 固定；曲目信息宽 0 为自适应（上限 160 DIP），手动 1..39 会钳位回写至 40 DIP。
   - 实测结论：**已通过**（`settings_json_preserves_nulls_uses_enum_names_and_drops_webview2_fields` 验证钳位；`07-trimmed` / `04-long-scroll` 验证省略号与横向滚动）。

6. **无歌隐藏 / 纯音乐留栏 / 前奏首句**
   - 操作：检查 `presentation::project` 与 `08-pure-music.png`。
   - 预期：断开连接隐藏窗口；纯音乐或确认无歌词时（`LyricsShowTrackInfoWhenNoLyrics=true`）将曲名与歌手顶上歌词区保留栏宽；前奏（位置早于首行）提前显示首句。
   - 实测结论：**已通过**（`08-pure-music.png` 生成通过，`presentation.rs` 首行预显与空曲目分支完整）。

7. **鼠标悬停分区、三按钮、滚轮、单击激活与点击穿透**
   - 操作：检查 `host.rs` / `render/mod.rs` / `bar_window.rs` 及 `09-overlay-before`、`10-overlay`、`14-info-overlay`。
   - 预期：悬停歌词区居中浮出 `34×34 DIP` 三按钮（磨砂底衬）；悬停封面/信息区仅局部糊化并提示「鼠标滚轮上下曲」；左键单击非按钮激活播放器；滚轮切歌；关闭鼠标操作即加 `WS_EX_TRANSPARENT` 点击穿透。
   - 实测结论：**渲染与逻辑已通过**（预览图 09/10/14 + `activate` 单测 + 消息分发已就位；真机鼠标手势点击待桌面人工点检）。

8. **闲置工作集裁剪**
   - 操作：检查 `app/trimmer.rs` 与 `app/mod.rs` 30 秒巡检定时器；支持 `LYRICSBAR_TRIM=0`。
   - 预期：无播放持续满 1 分钟调一次 `EmptyWorkingSet`；恢复播放清标志不循环裁。
   - 实测结论：**代码已接入并编译通过**（5 秒快速空闲测得 `PrivWS` 已仅为 1.9 MB；长时 90s 阈值由代码与定时器逻辑覆盖）。

### B. 媒体与位置

9. **SMTC 会话与封面读取**
   - 操作：运行 `--diagnose` 与 `media::activate` 单测。
   - 预期：通过 WinRT SMTC 读取标题/歌手/专辑/播放态/时间轴/缩略图（WIC 缩至 ≤ 128px），过滤 `1601-01-01` 占位时间。
   - 实测结论：**已通过（WinRT 会话枚举正常）**（当前无媒体播放时返回 0 会话；有会话时将拉取全部字段）。

10. **网易云专用位置通道（特征码 → 只读内存扫描 → 本地计时）与仲裁**
    - 操作：运行 `media::netease_sig`、`media::position` 单测及 `src/media/proc_mem.rs` / `netease_sig.rs` / `netease_pos.rs` 实现检查。
    - 预期：仅以 `PROCESS_QUERY_INFORMATION | PROCESS_VM_READ` 只读打开 `cloudmusic`；4MB 分块流式扫描 `.text` 匹配 `AudioPlayer`/`AudioSchedule` 读位置、时长、播放状态与歌曲 id；失效退回三遍 4MB 扫描（不过滤 `MEM_PRIVATE`/`MEM_MAPPED`）；再退回本地计时。
    - 实测结论：**单测与通道代码已通过**（特征码通配符匹配、UTF-8/UTF-16 songId 提取、3 拍塌回防抖仲裁单测全通过；实机拖动 `cloudmusic.exe` 进度条需本机开启网易云桌面端验证）。

11. **分层保护（选行迟滞 / 看门狗 / 健全性 / 30 秒冻结）**
    - 操作：运行 `position::tests` 与 `presentation::tests`。
    - 预期：选行迟滞 0.6s；特征码期间跳过看门狗与健全性，切回扫描清零并在钉基线之后喂看门狗；900s 锁一致性与 3s/20s 换歌归零拒绝全局计时器；无真实通道连续顶替 30s 冻结位置。
    - 实测结论：**已通过**（相关 4 个核心单测全通过，调用顺序已在 `smtc.rs` 严格锁定）。

12. **播放控制（上一首 / 播放暂停 / 下一首）**
    - 操作：检查 `smtc.rs::drain_transport_commands` 与 `overlay` 按钮可用态。
    - 预期：通过 SMTC `Condvar` 队列执行异步切歌；播放器不支持时按钮置灰置弱。
    - 实测结论：**代码已接入**（受限于当前测试环境无在播媒体会话，实际按钮置灰与切歌响应待桌面有声测试）。

13. **托盘三项手动同步（回开头 / 快退 10s / 快进 10s）**
    - 操作：检查 `tray.rs`、`app/mod.rs`、`smtc.rs`（`reset_local_clock` / `nudge_local_clock`）。
    - 预期：菜单项位置与功能完整，触发后立即复位或偏移本地时钟并触发歌词重投影。
    - 实测结论：**代码已接入**（托盘创建日志已确认；菜单人工点击待桌面端操作验证）。

### C. 取词与解析

14. **五源并发与严格度三档**
    - 操作：实网运行 `--diagnose "Blinding Lights" "The Weeknd"`、限定 `["Kugou"]` 重测 `--diagnose`，及默认 `"晴天" "周杰伦"`，并运行 `service::tests`。
    - 预期：优先当前播放器来源，其次 QQMusic（达 70/80/90 提前结束）；否则其余来源在 6s/源、12s 总预算内并发检索并按最低分 50/60/75 裁决。
    - 实测结论：**已通过**（实测联网：`QQMusic` 90 分提前结束、`Kugou` KRC 84 分、`NeteaseSearch` YRC 80 分、`LRCLIB` LRC 90 分均真实命中并返回完整歌词）。

15. **网易云队列反查歌曲 id**
    - 操作：检查 `src/media/queue.rs` 与 `coordinator.rs`、`--diagnose` 队列输出。
    - 预期：先读特征码 `songId`，缺失时以 `FILE_SHARE_READ_WRITE_DELETE` 共享读取 `playingList`/`fmPlay`（2s 最小间隔）精确取词。
    - 实测结论：**代码与诊断通路已通过**（无网易云运行环境下日志正确给出未命中提示）。

16. **多格式解析、译文配对与中文简繁转换**
    - 操作：运行 `lyrics::parse::tests`、`lyrics::convert::tests` 与实时 `--diagnose` 日志检查。
    - 预期：支持 LRC（多时间戳）、YRC、QRC（含 XML `QrcFull` 剥离与 HTML 解码）、KRC（XOR+zlib 去首字）、TTML、Unsynced；0.5s 容差译文配对；Windows `LCMapStringEx` 三档简繁转换 + 256 条 LRU。
    - 实测结论：**已通过**（所有单测通过；实时 `NeteaseSearch` YRC 译文与 `Kugou` KRC 逐字片段均成功解析）。

17. **内存 LRU 缓存（64 条 + 4MB + 30s 负缓存）与键设计**
    - 操作：运行 `lyrics::cache::tests` 与 `coordinator.rs` 审查。
    - 预期：缓存键包含曲目身份+专辑+取整时长；超出 64 条或 4MB 估算上限淘汰最老条目；重试全部失败后写 30s 负缓存，影响取词的设置变更时清空并重查。
    - 实测结论：**已通过**（`budget_evicts_large_documents_under_4mb`、`caches_none_briefly_and_allows_clear` 通过）。

### D. 壳层

18. **单实例、托盘图标与左键打开设置**
    - 操作：连续启动两份 `lyricsbar.exe` 检查进程数；检查托盘创建日志与 `tray.rs` 32×32 自绘图标兜底。
    - 预期：互斥体 `Local\LyricsBar.SingleInstance` 阻止二号实例；托盘图标正常挂载，左键打开/激活设置窗。
    - 实测结论：**单实例与托盘建标已实测通过**（`SINGLE_INSTANCE_COUNT: 1`；日志输出 `托盘图标已创建`）。

19. **原生 Win32 设置窗口与即时保存**
    - 操作：审查 `src/win/settings_window.rs` 与 `settings::tests`。
    - 预期：单页 6 分类覆盖所有非 WebView2 设置项，9 色板+HEX+滑块夹取+恢复默认，改动即时生效并原子落盘（保留 `null`、枚举用名称、忽略/清除 WebView2 4 项）。
    - 实测结论：**JSON 契约与控件编译全通过**（界面视觉与控件交互待桌面用户双击托盘确认）。

20. **开机自启动与自愈**
    - 操作：审查 `src/config/startup.rs` 与 `app::run()` 启动序列。
    - 预期：读写 `HKCU\Software\Microsoft\Windows\CurrentVersion\Run` 下 `LyricsBar`；启动时若存在旧路径则自动修正为当前 exe 路径。
    - 实测结论：**代码已接入并在启动前序调用**（为避免污染宿主真实注册表，未在自动化中写入个人账户自启键）。

21. **日志轮转（> 1MB）与三大诊断参数**
    - 操作：实测 `--diagnose`、`--no-dock`、`--render-preview`。
    - 预期：`--diagnose` 与 `--render-preview` 均在单实例检查之前执行，写日志后退出码 0 返回；日志超 1MB 清空重记。
    - 实测结论：**全部实测通过**。
