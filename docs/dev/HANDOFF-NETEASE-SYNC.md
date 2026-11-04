# 交接文档 · 网易云音乐歌词同步 / LyricsBar NetEase lyric sync

> 写给接手「网易云音乐歌词不同步 / 1.4.4 会卡住 / 擦亮反复跳」的下一位开发者。
> 日期：2026-10-16。源码：`E:\PcApp\WorkBuddy\2026-10-14-20-18-19\LyricsBar`（版本 1.4.4，`git log` 顶端 `a2021c2`）。
> 通用交接（构建、发布、设置项、探针约定）见同目录 `HANDOFF.md`；本文只讲网易云同步这一条链。

> **更新（2026-10-16，v1.4.10）**：真机测 1.4.9 时用户报「有些歌词可以逐字擦亮、有些不行」与「每句开头擦亮一两个词
> 又跳回开头重新开始」。**后者是真 bug**：`LyricsNativeRenderer.StartRoll` 的收尾回调落地的是**起滚那一帧**
> （换行瞬间的快照，逐字进度 ≈ 0），渲染端又规定"倒退立即落位"，于是主行扫描头被拉回 0 重扫；同一处还因为上滚
> 途中不更新 `_lastFrame`，让**同一句被滚两次**。现在收尾落**最新一帧**并同步 `_lastFrame`（回到上游
> `queueLatest` 语义，上滚时长/位移/缓动未动）。**前者是数据决定的**，不是同步链路的毛病：网易云的歌词接口只对
> 一部分曲目返回逐字时间轴（YRC/QRC），其余只有行级时间轴（LRC），旧策略对这类行返回 `WordScanProgress = null`
> 于是整行一次性点亮；现在 `LyricHighlightPolicy` 在没有逐字时间轴时**按整行窗口合成擦亮**（每字 0.22 秒、
> 下限 0.9 秒、上限为整行窗口，估完保持全亮），所以"擦不擦亮"不再取决于歌曲。可观测性：`行切换` 日志增记
> `歌词 来源/格式/同步级别（分 …）` 与 `本行 逐字 N 段/M 字`（这一行就能看出这次拿到的是 YRC 还是 LRC），
> 并新增 `擦亮倒退` 告警（同一行内进度回退超过 0.05 记一条，正常播放时不应出现）。`tools/LineCursorProbe`
> 由 16 项扩到 **20 项断言** `RESULT: PASS`，六条旧探针回归全 PASS。**同日真机已确认**（用户跑 `dist-1410`）：
> 每一句连续擦亮、不再跳回开头，行级歌词同样擦亮；该次会话 706 条 `行切换`、`擦亮倒退` 0 条、`[Error]`/`[Warn]` 0 条，
> 两类歌词都跑到了（44 条 `Yrc` 逐字 + 18 条 `Lrc/LineSynced` 行级）。
>
> **更新（2026-10-16，v1.4.9）**：**§6.3② 行号迟滞已实施**（此前记的是"故意不做"）——新增
> `Classes/Services/Lyrics/Presentation/LyricLineCursor.cs`：行号不回退、同一行内擦亮位置只增不减，真回拖
> （退到行首前超过 `BackwardSeekToleranceSeconds = 0.6` 秒）与换歌/行集合变化时立即重置；`LyricsPresentationProjector.Project`
> 增加可选参数 `LyricLineCursor? cursor`，`TaskbarLyricsWindow` 持有常驻实例（`--diagnose` 与探针不传，保持纯函数行为）。
> 同一版把特征码读到的歌曲 id 每秒记一次（换歌才写一行 `网易云特征码通道读到歌曲 id: …`），作为下一版接进取词路径的凭据。
> 独立探针 `tools/LineCursorProbe` 16 项断言 `RESULT: PASS`，六条旧探针回归全 PASS。
>
> **更新（2026-10-16，v1.4.8）**：**§6.4 已实施并真机实测通过**——位置不再靠扫描猜，改为按上游两条特征码在
> `cloudmusic.dll` 的代码段里定位播放器对象与调度器，直接读位置 / 时长 / 播放状态 / 歌曲 id；内存扫描退为后备
> 通道（特征码失配时自动回退）。新增 `Classes/Services/NeteaseSignatureChannel.cs`，本机实测两条特征码都命中、
> `--diagnose` 0.5 秒可用、1 倍速推进、时长与官方接口差 1 毫秒（证据见 §3.8），独立探针 `tools/SignatureProbe`
> `RESULT: PASS`。落地时的两个接线要点：① `SmtcMediaReader` 的健全性检查与内存看门狗**对特征码通道刻意跳过**
> （它们是为"扫描可能锁到全局计时器"设计的，特征码读的是播放器自己的字段，硬套会把正确值判成垃圾）；
> ② 特征码通道顺带提供了真实时长（网易云 SMTC 上报的时长通常是 0）。**仍然未做**：§6.3 的②行号迟滞（故意不做）；
> 用特征码读到的歌曲 id 接进"按 id 取词"以根治同名曲（本版只作为可观测能力，见 §10）。
>
> **更新（2026-10-16，v1.4.7）**：§6.1（可观测性）、§6.2（仲裁规则）与 **§6.3** 均已实施——
> 一条重要递归教训写在最前：**v1.4.6 的看门狗自己出过一个 bug**（窗口基线采集早于 pin，把健康锁定误报成
> 「推进速度不符」并触发重扫，第二次扫描锁中垃圾簇），v1.4.7 已修（调用点移到 pin 之后，注释有完整来龙去脉）。
> §6.3 的四项落地情况：① 单调钳制——v1.4.5 仲裁（塌回形状需连续 3 拍确认）已覆盖；② 行号迟滞——**故意不做**，
> 会连"用户小幅拖回进度条"一起挡，等真机看到行下标回退再定；③ 通道自证——`MemoryChannelWatchdog`
> （推进速度与本地计时持续不符即作废）+ v1.4.7 新增 `MemoryLockSanityPolicy`（新锁定与计时相差 >900 秒、
> 或换歌后 3 秒不归零即拒绝并带 30 秒退避重扫，理由见 §3.7）；④ 秒表顶替上限——`LocalClockStandInGuard`
> （连续顶替 30 秒冻结，等真实通道恢复）。
> 下面 §0–§5 的证据与上游对照原样保留（它们是本轮的判断依据），§6 的完成情况以此处为准。

---

## 0. 一句话结论

**网易云自己的时间轴（SMTC / GSMTC）不可信**：它有时报真值、有时塌回 0–1.5 秒（有日志证据，§3.4），而 `SmtcMediaReader` 的仲裁规则是"只要报的数 > 0 就信"——于是歌词被这个脏值拖着走。同时本项目自研的内存通道极不稳定：一天之内**扫描失败 28 次、成功 36 次、重锁 35 次、位置跳变 84 次（其中 74 次是向后跳、全部跳回 3 秒以内）**，锁定的地址数在 3–113 之间乱跳且从不自我作废（§3.2、§3.3）。

要修的是**位置的仲裁与来源**，不是歌词文本、也不是取词匹配。上游 AF Media Bar 的做法（特征码 + 固定偏移直接读调度器、读不到就冻结 3 秒）正是本次交接要求借鉴的方向，见 §5。

**2026-10-16 结论更新（v1.4.8）**：仲裁（v1.4.5）与位置层保护（v1.4.6/1.4.7）都已落地，最后按 §6.4 把**位置来源**换成了上游的特征码方案——位置现在是**读出来的**（`cloudmusic.dll` 里定位播放器对象与调度器，见 §3.8/§5.1/§6.4），自研扫描退为后备。本文档的证据、上游对照与验收标准仍然有效，§6 的完成情况以顶部更新注记为准。

---

## 1. 三个构建先分清（用户实测口径）

| 构建 | 路径 | 大小 / 版本 / SHA256 前 16 位 | 值不值得信 |
| --- | --- | --- | --- |
| **1.4.3（好）** | `E:\PcApp\WorkBuddy\2026-10-14-20-18-19\LyricsBar-dist-backup\LyricsBar-1.4.3.exe` | 186,189,463 B / 1.4.3.0 / `39C026E72F59E3DD` | 用户实测：**网易云能正确匹配、基本功能完善**。对应 dev 提交 `0bc5dcc`、tag `v1.4.3`（与线上 Release 资产同一构建） |
| **1.4.4（疑）** | `E:\PcApp\WorkBuddy\2026-10-14-20-18-19\LyricsBar\dist-144\LyricsBar.exe` | 186,374,017 B / 1.4.4.0 / `AC800D303F7EA297` | 用户实测：**用网易云会卡住**。对应 dev 提交 `a2021c2`（只改了网易云队列 id 反查 + 一行日志） |
| 1.4.3（现装） | `…\LyricsBar\dist\LyricsBar.exe` | 186,189,463 B / 1.4.3.0 | 就是上表第一行；当前 `dist\` 里装的是它 |
| 更早备份 | `LyricsBar-dist-backup\LyricsBar-1.4.2-palette.exe` / `-1.4.2-pre-fix.exe` / `-1.4.2-precascadefix.exe` / `-1.4.1-previous.exe` / `LyricsBar-cascade-web.exe` | 1.4.2 / 1.4.1 | 只为回溯，不是参考实现 |

> 关键事实：**1.4.3 与 1.4.4 的位置/同步/渲染代码完全相同**。1.4.4 只动了 `NeteaseQueueService` 的 id 反查规则（歌手从软条件改成硬条件）与 `LyricsCoordinator` 的一行换歌日志。
> 因此"1.4.4 卡住"**不可能**由这次改动直接造成（详见 §3.4），更可能是同一条内存通道在不同时刻的运气差异 —— 但必须实测确认，不要凭这句话结案。

---

## 2. 三个症状（用户口径 + 日志锚点）

日志文件：`C:\Users\meinky\AppData\Local\LyricsBar\lyricsbar.log`（截至 2026-10-16 13:18:53 共 972,782 B / 8,385 行）。
本次会话跑过的版本：1.4.4（`[App] LyricsBar 启动` 于 10-15 22:41:27、10-16 12:51:58、10-16 13:10:50）。

### S1 网易云歌词不同步（1.4.3、1.4.4 都有）
用户原话："目前网易云音乐歌词无法同步的问题依旧存在"。
机制见 §3：只要内存通道没锁上，位置就退化成**本地秒表**（`SmtcMediaReader.cs:461-470`），秒表跟真实播放位置的偏差会累积，越听越不对。

### S2 1.4.4 用网易云歌词会卡住
用户原话："现在 1.4.4 版本用网易云音乐歌词会卡住"。
**日志里没有任何证据**：没有未处理异常，没有长时间停顿（唯一的 50,711 秒空档是 10-15 22:46 → 10-16 12:51 的关机/睡眠），`歌词栏显示/隐藏` 只在**可见性跳变**时打印（`TaskbarLyricsWindow.xaml.cs:710-721`），所以"画面卡住但仍在可见状态"这种情况现在完全查不到 —— 这是**可观测性缺口**，第一件该补的事（见 §6.1）。
"卡住"有两个可能，必须先分辨：① 整个窗口/进程无响应（UI 线程被占）；② 进程活着、歌词停在某一行不动（位置不推进）。两者的日志特征不同，补上逐行日志后一次播放即可分辨。

### S3 擦亮反复跳 / 不能依次擦亮（1.4.3 也有，用户反复提到）
日志里有直接证据：`[Media] 检测到播放位置跳变: A 秒 → B 秒，歌词行已跟随新位置。`（`SmtcMediaReader.cs:413-415`）

- 总跳变 **84** 次；向后 **74** 次，向前 10 次；
- **74 次向后跳全部落在 3 秒以内**（`192.9 → 0.5`、`59 → 1.1`、`28.5 → 0.4`、`12 → 0.9`、`220 → 0`…）；
- 位置是**整段采纳**的，注释里写得很清楚："位置是整段采纳的，跳变下一秒就会反映到歌词行上"（`SmtcMediaReader.cs:408-412`）—— 也就是说：**没有任何单调钳制 / 迟滞 / 离群过滤**。这一条要重点记住。
- ⚠️ **行里打印的 A / B 是 SMTC 上报的值**（`reportedPosition`），**不是**内存通道的值。所以这批跳变首先指向"网易云报的 SMTC 时间轴本身是脏的" —— 机制与证据见 §3.4，这是本文档最关键的结论，别读成"内存通道在乱跳"。

### S4 顺带发现的另一个问题：匹配到了却拿不到歌词
同一份日志里各来源的结局（`来源取词结果: source=… status=…`）：

| 来源 | FailedOrUnmatched | Available |
| --- | --- | --- |
| Netease（按 id） | 179 | 93 |
| Kugou | 163 | **0** |
| QQMusic | 143 | 143 |
| NeteaseSearch | 90 | 79 |
| SodaMusic | 70 | **0** |
| LRCLIB | 42 | 23 |

- **Kugou 与 SodaMusic 一次都没成功过**，值得单独查（接口失效？解析失败？被风控？）。
- 385 次 `取词结束` 里 75 次 `source=none`（19%）。
- 注意 `FailedOrUnmatched` 是**混在一起**的：既包含"确实没有歌词"（纯音乐，例：13:14 那首 `青石巷 — 魏琮霏`，QQ 音乐匹配到 90 分但没有歌词正文），也包含"接口失败"。这一行日志分辨不了两者 —— 想查来源健康度得先把它们分开（`LyricsService.cs:99-100` 附近）。

---

## 3. 位置是怎么来的（链路 + 代码锚点）

### 3.1 四级取值顺序（`src\LyricsBar\Classes\Services\SmtcMediaReader.cs:404-471`）
1. **播放器自己报的时间轴**：`reportedPosition > 0 && _stalledPolls < StalledPollThreshold` → 直接采信（`SmtcMediaReader.cs:420-428`）。**网易云永远走不到这里**，它的时间轴恒为 0。
2. **网易云进程内存通道**：`NeteasePosition.TryGetPosition(sourceId, out memoryPosition, out memorySampledAt)`（`SmtcMediaReader.cs:446-459`），成功就用它，并把**采样时刻**当外推基准（注释原话："位置每秒才更新一次，上层由此补齐两次更新之间的零头"）。
3. **退回本地秒表**：`_fallbackClock.Elapsed + _localClockOffsetSeconds`（`SmtcMediaReader.cs:467-470`），同时打一行 `网易云内存位置暂时读不到，已退回本地计时。`（`:464`）。日志里出现 **5** 次。
4. 秒表在换歌时复位、拖动进度条后用 `ResetLocalClock()` / `NudgeLocalClock()` 对齐（`SmtcMediaReader.cs:480-489`）。

### 3.2 内存通道的参数（`src\LyricsBar\Classes\Services\NeteasePositionService.cs:32-96`）
进程名 `cloudmusic`（`:35`）、候选进程 ≤3（`:38`）、单区域 ≤64 MB（`:41`）、扫描缓冲 4 MB（`:44`）、**两次采样间隔 2000 ms**（`:47`）、**轮询 400 ms**（`:50`）、连续失败上限 4（`:53`）、**重扫冷却 20 s**（`:56`）、丢失后 1.5 s 重扫（`:65`）、闲置 10 分钟关通道（`:68`）、位置有效区间 0.2 s – 6 h（`:70-71`）、扫描推进容差 1.4 s（`:80`）、复核推进容差 0.45 s（`:87`）、成簇容差 2.5 s（`:90`）、**最小簇 3**（`:93`）、最多复核 3 个簇（`:96`）。
入口 `TryGetPosition(...)`（`:115`），锁定/失效日志在 `:213` / `:224` / `:339` / `:346`。

### 3.3 真机数据说明它有多不稳
- 扫描结局：`网易云内存位置扫描未通过` **28** 次，`网易云内存位置已找到` 36 次；
- 每次锁定的地址数：3、6、8、9、12、13、14、17、18、24、26、32、33、35、36、37、38、39、41、44、45、**113**（同一个进程、同一天！）；
- `已改用网易云进程内存中的播放位置` **35** 次（= 通道反复建立/丢失）；
- `网易云内存通道已失效，将重新扫描。` **0** 次 —— 通道**从不自我作废**，一旦锁到错的地址就会一直用下去，直到下一次被动重扫。
- 锁定的地址数少得可怜：在只锁到 **3** 个地址的情况下（`MinimumClusterSize = 3` 是下限），`SelectPosition` 的"中位数附近取最大"就没有冗余可言（见 §5.6）。

### 3.4 真正的主嫌：SMTC 报上来的位置会周期性塌回 0（有直接日志证据）

`检测到播放位置跳变` 这行打印的是 **SMTC 上报的 `reportedPosition`**（取值路径：`SmtcMediaReader.cs:254-257` 从 `GetTimelineProperties()` 算出来，随后在 `ResolvePosition` 的 `:413-415` 打日志）。它**不是**内存通道的值。实测证据：

```
22:21:53.918 [Media] 已改用网易云进程内存中的播放位置：288.2 秒。      ← 内存通道说：288.2 秒
22:21:55.188 [Media] 检测到播放位置跳变: 28.5 秒 → 0.4 秒               ← SMTC 说：0.4 秒
22:21:59.320 [Media] 网易云内存位置扫描未通过…                          ← 内存通道又掉线
22:22:01.703 [Media] 检测到播放位置跳变: 6.7 秒 → 49.2 秒               ← SMTC 又跳到 49.2 秒
```
同一时刻两条通道相差 **288 秒**；而这个时刻的播放器**确定是网易云**（`来源取词结果: source=Netease…` 与 `网易云本地队列: 命中歌曲 ID=…` 在同一分钟里）。所以：

> **`SmtcMediaReader.cs:46-59` 的注释（"网易云音乐的 SMTC 时间轴全是零，Start/End/Position/MinSeek/MaxSeek 均为 0"，2026-10-14 实测）在真机上不成立**：网易云确实会报位置，但报出来的是**会周期性塌回 0–1.5 秒的脏值**（也可能是"只有某个字段在动"）。必须重新实测并改掉这条注释。

**仲裁缺陷（这就是可修的那一行）**：
```csharp
// src\LyricsBar\Classes\Services\SmtcMediaReader.cs:420-428
var trustReported = reportedPosition > 0 && _stalledPolls < StalledPollThreshold;   // StalledPollThreshold = 8（:35）
PlayerReportsTimeline = trustReported;
if (trustReported) { … return (reportedPosition, reportedDuration, reference); }
```
只要 SMTC 报一个 **> 0** 的数，它就赢过内存通道 —— 没有任何"是否可信"的校验（不比对内存值、不比对本地秒表、不允许向后跳）。于是：

- **"擦亮反复跳"**：SMTC 从 59 秒塌到 1.1 秒 → 位置被整段采纳 → 行号回到第一行（`LyricLineIndexPolicy` 是纯函数，没有迟滞/单调，见 §6.2-1）→ 下一拍 SMTC 回到真值 → 行号又跳回去。84 次跳变里 **74 次是向后跳、全部落在 3 秒以内**，正是"塌回开头"的形状。
- **"有时候不能够依次擦亮"**：如果 SMTC 停在一个**小的非零值**（例如 0.4 → 0.5 → 0.6 来回抖），`reportedAdvanced` 判定 `|Δ| ≥ 0.01` 成立 → `_stalledPolls` 永远被清零（`:418`）→ **SMTC 永远被信任在"开头附近"**，本地秒表和内存通道都没有机会接管 —— 歌词就钉在第一行不动。
- 84 次跳变里只有 **7** 次发生在内存通道已锁定的时刻（其余 77 次时内存通道没锁上，位置完全依赖这个脏 SMTC 值或本地秒表），说明**"内存通道没锁上"是常态**，而不是例外。

### 3.5 为什么"1.4.4 卡住"不能用这次改动解释
`a2021c2` 与 1.4.3（`0bc5dcc`）的源码差异只有 **4 个文件**（`git diff --name-only 0bc5dcc a2021c2 -- src` 可直接复核）：
```
src\LyricsBar\Classes\Services\Lyrics\Providers\NetEaseLyricsProvider.cs   （只加注释，行为未变：MatchScore 仍是 100）
src\LyricsBar\Classes\Services\LyricsCoordinator.cs                        （+7 行：换歌日志 + 反查接线）
src\LyricsBar\Classes\Services\NeteaseQueueService.cs                      （+69 行：歌手硬条件 + 日志）
src\LyricsBar\LyricsBar.csproj                                             （版本号 1.4.3 → 1.4.4）
```
`git diff --name-only 0bc5dcc a2021c2 -- …/SmtcMediaReader.cs …/NeteasePositionService.cs …/Interop …/Views` 输出为空 —— **位置层、渲染层、窗口层一行都没动**。
实测日志也证明 1.4.4 的 id 反查在用户的真实曲目上全都命中：
`换歌: 想你的夜 — 关喆（网易云音乐）` → `网易云队列命中「想你的夜 — 关喆」，按 id 精确取词：ID=88926`（13 次换歌、13 次命中，另 17 行是探针的构造用例）。
**但"用户说卡"是事实**，所以下一步必须实测复现（§6.1），而不是靠这段推理结案。

**一个尚未被证实的、说得通的解释**（来自代码走查）：1.4.4 去掉了"歌手对不上也给 id"的兜底。若某首歌在队列里的歌手写法与 SMTC 报的歌手写法不一致（`MatchesArtist` 用的是"归一化后互为子串"，罗马音/别名/多歌手的差异会导致不匹配），这条路就没了 id，只剩"标题+歌手搜索"（`LyricsCoordinator.cs` 的 `FetchRetryDelay = 15 s` / `MaxFetchRetries = 3`）。搜索若一直失败，栏目就保持上一首/空白歌词、而位置照跑 —— **看起来就是"卡住"**。
反证：本次日志里 1.4.4 的 13 次换歌**全部命中** id（`换歌:` 与 `网易云队列命中` 一一对应），所以这条在已观测的曲目上没有触发。要结案仍需真机复现。

### 3.6 渲染/投影侧的已知问题
`LyricsPresentationProjector.Project(snapshot, settings, DateTimeOffset.UtcNow)`（调用点 `TaskbarLyricsWindow.xaml.cs:690`）承担**位置外推 + 选行 + 第二行语义**（`:676-681` 注释原文），它用快照里的 `TimelineUpdatedAt` 当基准外推。
后果：位置基准一旦被上面那些跳变污染，外推出来的行号也会跟着跳 —— 位置层的缺陷会以"歌词乱跳"的形式呈现，很容易被误判成"歌词/匹配坏了"。**排查时先看 `[Media]` 再看 `[Lyrics]`。**

---

### 3.7 扫描锁到全局计时器：一种新的失效形态（2026-10-16 真机日志，v1.4.7 的直接动因）

v1.4.6 发到真机后，用户报「网易云歌词匹配不准，且不会动了」。日志（`lyricsbar.log` 197 行，14:00 段）显示网易云内存位置变成 **4776–4969 秒**的荒谬值，且**换歌不归零**（六次换歌，位置从 4776.86 一路涨到 4969.43）：

```
13:58:32.880 网易云内存位置已找到：候选 60849 个，粗筛通过 44 个，成簇 44 个，复核通过 37 个。   ← 健康锁定：37 个地址
13:58:32.888 已改用网易云进程内存中的播放位置：163.1 秒。                                        ← 与所唱一致（我是真的爱上你）
13:58:43.054 网易云内存通道已失效（锁定后与本地计时的推进速度持续不符），将重新扫描。            ← v1.4.6 看门狗误报（基线早于 pin，见 §6 递归注记）
13:58:48.856 网易云内存位置已找到：候选 154562 个，粗筛通过 4878 个，成簇 4815 个，复核通过 3360 个。 ← 垃圾锁定：3360 个地址
13:58:48.960 行切换: 第 52 行「我是真的爱上你」（播放位置 4776.86 秒）                            ← 位置开始荒谬
13:59:21.141 行切换: 第 102 行「So let's start giving」（播放位置 4808.56 秒）                    ← 换到 We Are The World，位置不归零
14:00:18.013 已改用网易云进程内存中的播放位置：4866.1 秒                                         ← 再锁 4950 个地址仍是垃圾
```

**这是什么**：一个**从当天 12:39:12 起算、严格 1 倍速、内存里有数千份副本**的全局计时器（"开始播放至今"之类）。
两个独立数据点互证零点：`13:58:48.96 − 4776.86 ≈ 12:39:12`、`14:00:18.013 − 4866.1 ≈ 12:39:12`。
**进程启动时间实测 05:06:20（uptime 32337 秒），排除"进程运行时长"猜想**（`Get-Process`/wmic 在本机不可用，
用 Python ctypes 调 `CreateToolhelp32Snapshot` + `GetProcessTimes` 拿到）。它为什么能通过扫描：也按 1 倍速前进，
与真实位置的判据（"恰好前进了这两秒"）完全一致——扫描分不出"当前播放位置"和"随便什么计时器"。

**为什么呈现为用户的症状**：每首新歌都从同一个递增计数器选行，直接越过所有行尾时间戳——歌词钉在最后一行
不动、行次与所唱内容对不上（「匹配不准」+「不会动了」）。读失败判据（连续 4 拍读不到候选值）对它完全无效：
地址一直都读得到。

**识别它的两条曲目性质**（v1.4.7 `MemoryLockSanityPolicy`，探针 27 项断言里有 11 个形状取自本节数据）：
① 新锁定的位置必须与本地计时相差 ≤ 900 秒——本地计时基准挂在最近采信的真实位置上，正常偏差几秒，
app 启动时歌已播过半也就几百秒；计时器与当前曲目无关，一锁上就差几十分钟（本例 4862 秒）。
② 换歌后位置必须在 3 秒内落回 20 秒以内——新歌从零唱是铁律，计时器不理睬换歌。恢复手段：
拒绝的那拍把内存值当"读不到"（发布权交回本地计时，它换歌归零、1 倍速跟唱），并带 30 秒退避重扫
（此前 1.5 秒短冷却导致 13:58–14:02 每 10 几秒白扫一次 430MB、每次还是垃圾）。

**遗留疑问**：那个 12:39 起算的计时器到底是什么字段、健康锁定（37 个地址）为什么时隐时现（同一次播放里
13:58:32 扫得到、13:58:48 起就只剩计时器簇）——要回答得 dump 一次内存对照，属于 §6.4 的前置调查。

### 3.8 特征码通道实测：命中，而且数值可以逐毫秒互证（2026-10-16，`tools/SignatureProbe`）

§6.4 的第 1 条不再是纸面推演。新探针 `tools/SignatureProbe` 把上游那两条特征码**原样**搬到本机正在运行的
网易云上（`D:\LenovoSoftstore\Install\wangyiyunyinle\cloudmusic.dll`，2026-09-18 22:45，36.0 MB，
基址 `0x7FF9CB640000`）：

```
[1] AudioPlayerPattern  ：命中（.text +0x10138B5）
[2] AudioSchedulePattern：命中（.text +0xBD53B）
[3] AudioPlayer 指针 = 0x7FF9CD8546D0        [4] Scheduler 指针 = 0x7FF9CD7E74D8
[4b] 当前歌曲 id: 153784（原始串 153784_IHZ0DX，std::wstring 布局与上游一致）
#1…#8 位置 174.550 → 181.600 秒（Δ 1.000 / 0.990 / 1.020 …）  时长 261.538 秒  状态 1（Playing）  音量 0.18
[6] 7.1 秒里推进 7.050 秒，速率 1.00×，落在上报时长之内，状态字段可信 → RESULT: PASS
```

- **数值互证（这条最关键）**：通道读到的时长 `261.538 秒`，与网易云接口里 id 153784（「一生中最爱」— 谭咏麟）
  的 `duration_ms = 261537` 只差 **1 毫秒**；同一时刻位置在 7.1 秒里推进 7.05 秒。也就是说这条通道一次给出
  **真实位置 + 真实时长 + 播放状态 + 当前歌曲 id**，而自研扫描通道连时长都给不出来
  （网易云场景下 `MediaSnapshot.Duration` 一直是 0）。
- 采样可以做到 100 毫秒一次（上游就是 100 毫秒），现在是 400 毫秒量化取值 —— §6.3 的前提 ①（量化抖动）随之消失。
- 代价：特征码只在附加时匹配一次（两个全局指针），之后每拍只读 8 字节，比扫 430 MB 便宜几个数量级。
  风险：网易云升级 `cloudmusic.dll` 后特征码可能失效，所以**必须**保留"匹配失败就退回扫描通道"的兜底，
  并把匹配结果/失效写进日志。
- 许可仍未决（特征码源自 Kxnrl/NetEase-Cloud-Music-DiscordRPC，见 §10 第 5 条）：不影响自用，
  但决定这份探针能不能进公开仓库。

---

## 4. 取词侧（顺带，与同步问题分开）

### 4.1 网易云按 id 精确取词（v1.4.4 改动）
`NeteaseQueueService`（只读 `%LOCALAPPDATA%\NetEase\CloudMusic\WebData\file\playingList` 与 `fmPlay`）按"曲名（含别名）归一化后完全相等 + **歌手对得上**"反查歌曲 id；命中则 `Netease` 来源按 id 取词，`NetEaseLyricsProvider` 给它 `MatchScore = 100`（`NetEaseLyricsProvider.cs:35`），并且 `LyricsRetrievalPolicy.Select` 对"当前播放器自己的来源"无条件优先 —— 所以**这条路的错配以前能一路赢到底**（"放 A 显示 B 的歌词"，v1.4.4 已修：歌手对不上、或同名曲多首时一律不给 id，退回搜索路径）。
判定过程现在会打日志（`NeteaseQueueService.cs:100/116/124/128`），四种结果见 §7 的锚点清单。

### 4.2 队列文件现状（会影响 id 覆盖率）
- `playingList` 14,148 B / **6 首**（青石巷 — 魏琮霏、Travelers' encore — Andrew Prahlow、なんでもないや (movie ver.) — RADWIMPS、Past Lives / Promise — sapientdream / Slushii、孤单心事 (爱你是孤单的心事) — 刘思思、星茶会 — 灰澈）；
- `fmPlay` 6,814 B / 1 首；
- `lastTimePlayingList` 1,114,550 B（2026-03-06，旧的大队列）；
- 10-15 22:32 那次是 593 首。
**含义**：队列里有几首，id 路径就只能覆盖几首；不在队列里的曲目只能走搜索路径（当天多次 `已载入网易云播放队列：9 首` / `6 首` 就是这么来的）。

---

## 5. 上游 AF Media Bar 的实现（可借鉴，重点）

上游源码在本机：`E:\PcApp\WorkBuddy\2026-10-14-20-18-19\_dl\AFMediaBar-src`（本项目是它的精简移植，`HANDOFF.md` §一.7 记过移植范围）。

**上游把网易云当成一个完整的"媒体源"来实现**，不是只补一个位置数字：
```
src\AFMediaBar\Classes\Services\Media\Sources\NetEase\
    NetEase.cs
    NetEaseMediaProvider.cs          ← 媒体源提供者（曲目 + 时间轴一起交付）
    NetEaseMemoryReader.cs           ← 进程内存读取
    NetEaseMemoryContinuity.cs       ← 连续性/防跳（本项目缺的很可能就是这一层）
    NetEaseTrackMetadataReader.cs    ← 从内存读曲目元数据（不只是位置）
    NetEaseSourcePolicy.cs
tests\AFMediaBar.Layout.Tests\NetEaseTimelineDeliveryTests.cs   ← 时间轴交付的测试
```
> `HANDOFF.md:232` 早就记过一句："如果队列反查命中率不够高，可以移植上游 `NetEaseMemoryReader.cs`（需要维护内存偏移，网易云更新后可能失效）" —— 但**从没人去看 `NetEaseMemoryContinuity.cs`**，而"反复跳回 0 秒 / 不能依次擦亮"正是连续性问题的典型表现。

本项目的对应实现是自己的一套：`src\LyricsBar\Classes\Services\NeteasePositionService.cs` + `Classes\Interop\ProcessMemory.cs`（`HANDOFF.md:266` 曾被标为"实测通过、不要动"）。

### 5.1 上游怎么拿网易云的位置：特征码 + 固定偏移，不扫地址

上游**完全不用 SMTC 拿网易云的位置**（其它应用才走 SMTC：`MediaSnapshotBuilder.cs:183-186`）。它的做法是：

1. 用**窗口类名**定位进程（不是进程名）：
   ```csharp
   // src\AFMediaBar\Classes\Services\Media\Sources\NetEase\NetEaseMemoryReader.cs:24-26
   var hwnd = NativeMethods.FindWindow("OrpheusBrowserHost", null);
   if (hwnd != IntPtr.Zero) NativeMethods.GetWindowThreadProcessId(hwnd, out processId);
   ```
2. 在 `cloudmusic.dll` 的 **PE `.text` 段**里用两条 AOB 特征码定位两个全局指针（RIP 相对寻址 + 位移）：
   ```csharp
   // src\AFMediaBar\Classes\Services\Media\Sources\NetEase\NetEase.cs:41-44
   private const string AudioPlayerPattern   = "48 8D 0D ? ? ? ? E8 ? ? ? ? 48 8D 0D ? ? ? ? E8 ? ? ? ? 90 48 8D 0D …";
   private const string AudioSchedulePattern = "66 0F 2E 0D ? ? ? ? 7A ? 75 ? 66 0F 2E 15";
   // NetEase.cs:73-86
   if (Memory.FindPattern(AudioPlayerPattern, pid, address, out var app)) {
       var textAddress = nint.Add(app, 3);
       var displacement = process.ReadInt32(textAddress);
       _audioPlayerPointer = textAddress + displacement + sizeof(int);
   }
   ```
3. 位置 = **直接读调度器里的那个 double**（不是估、不是扫描），时长/状态/音量/歌曲 id 读同一个对象的固定偏移：
   ```csharp
   // src\AFMediaBar\Classes\Services\Media\Sources\NetEase\NetEase.cs:289-302
   private double GetSchedule()       => _process.ReadDouble(_schedulePointer);          // ← 播放位置（秒）
   private PlayStatus GetPlayerStatus() => (PlayStatus)_process.ReadInt32(_audioPlayerPointer, 0x60);
   private double GetSongDuration()  => _process.ReadDouble(_audioPlayerPointer, 0xa8);
   ```
   其它偏移：状态 `+0x60`(int)、当前音量 `+0x64`(float)、曲末音量 `+0x68`(float)、时长 `+0xa8`(double)、播放信息指针 `+0x50`；歌曲 id 在 `+0x50` 指向的 `std::wstring`-风格对象里（`NetEase.cs:304-345`，取第一个 `_` 之前的部分，SSO 情况单独处理）。

**和本项目自研通道的关键差别**：上游**不需要猜"哪些地址是位置"**，因此不存在"锁到 113 个地址 / 只锁到 3 个地址"这种随机性；代价是**特征码与偏移随网易云版本失效**（失败会抛 `EntryPointNotFoundException("Failed to find AudioPlayer"/"Failed to find Scheduler")`，`NetEase.cs:91-99`）。

### 5.2 连续性保护：读不到就冻结 3 秒，而不是外推

```csharp
// src\AFMediaBar\Classes\Services\Media\Sources\NetEase\NetEaseMemoryContinuity.cs:27-32
if (_last is null || now - _missingSince.Value >= TimeSpan.FromSeconds(3))
{ _last = null; return null; }
return _last with { IsPlaying = false, PlaybackRate = 0, IsStale = true };
```
因为外推函数只在 `IsPlaying` 时外推（见 5.3），`IsPlaying=false + PlaybackRate=0` 就等于**把画面钉在最后一秒、最长 3 秒**，读完再恢复 —— 本项目现在遇到读不到就直接落到本地秒表（会越跑越偏），没有这个"冻结窗口"。

### 5.3 位置怎么交付（快照字段 + 外推公式）
`NetEaseMediaProvider` 每 **100 ms**（空闲时 2000 ms）轮询一次（`NetEaseMediaProvider.cs:26/:34/:203-205`；注意文件里"233ms"的注释是过期的），把内存值直接放进快照：
```csharp
// src\AFMediaBar\Classes\Services\Media\Sources\NetEase\NetEaseMediaProvider.cs:332-351（节选）
new MediaSnapshot(true, !info.Pause, …, lyrics, info.Schedule /* → Position */, info.Duration, …, 1 /* PlaybackRate */, readAt /* TimelineUpdatedAt */);
```
唯一的外推在 UI 层（本项目对应 `TaskbarExperiencePolicy.GetPosition`，逻辑几乎一样）：
```csharp
// src\AFMediaBar\Classes\Services\Taskbar\TaskbarExperiencePolicy.cs:256-269
if (snapshot.Duration <= 0) return 0;
var position = snapshot.Position;
if (snapshot.IsPlaying && snapshot.TimelineUpdatedAt != DateTimeOffset.MinValue)
    position += Math.Max(0, (now - snapshot.TimelineUpdatedAt).TotalSeconds) * (snapshot.PlaybackRate <= 0 ? 1 : snapshot.PlaybackRate);
return Math.Clamp(position, 0, snapshot.Duration);
```
⚠️ 注意 `Duration <= 0 → return 0`：**上游在时长未知时直接返回 0**。本项目网易云的 `Duration` 也常常是 0，所以不能照抄这一行（本项目现在是 `Duration > 0 ? Clamp : Max(0, position)`）。

### 5.4 逐字（YRC）怎么映射到"该亮哪个字"
模型是**秒**（`LyricWord(double Start, double End, string Text)`，`LyricDocument.cs:12`），解析边界统一 `/1000d`（`LyricsTextParser.cs:92/111/219`）。YRC 行格式由正则识别：行头 `[行起,行时长]` + 逐字三元组 `（字起,字时长,保留值）`（`LyricsFormatDetector.cs:69-73`），检测顺序 KRC → YRC → Lyricify Syllable → QRC → Lines → LRC（`:129-154`）。
**关键设计：不是"当前第几个字"，而是一个 0–1 的比例**（字符数加权插值）：
```csharp
// src\AFMediaBar\Classes\Services\Lyrics\Presentation\LyricHighlightPolicy.cs:90-133（节选）
foreach (var word in words) totalCharacters += word.Text.Length;
if (positionSeconds <= words[0].Start) return 0;
if (positionSeconds >= words[^1].End)  return 1;
… sungCharacters += word.Text.Length * (positionSeconds - word.Start) / (word.End - word.Start);   // :127 ← 决定行
return Math.Clamp(sungCharacters / totalCharacters, 0, 1);
```
这个比例跨进程传到前端，变成 CSS 的 `clip-path` 擦亮（`app.js:486` 写 `--word-scan-progress`，`style.css:411-421` 两层文字分别 `inset` 裁剪）。**好处**：擦亮是"渲染宽度百分比"，所以简繁转换不会错位（`LyricsPresentationProjector.cs:99-103` 的注释）。

### 5.5 上游的防抖（本项目基本没有，值得逐条对照）
| 层 | 做法 | 出处 |
| --- | --- | --- |
| CSS 过渡 | `--word-scan-progress` 用 **90 ms linear** 过渡，把 50 ms 的离散帧抹平 | `style.css:343-349` |
| **连续性判据（核心）** | 后一帧比前一帧**后退超过 2%** 或**前进超过 35%** 时，**放弃平滑、直接落地** | `app.js:464-479` |
| 暂停/恢复 | 暂停时冻结，恢复时用 **180 ms** smoother-step 补差，而不是直接跳 | `app.js:62/:295-303` |
| 定时器存活 | 隐藏时也继续跑定时器（因为选行靠墙钟，且有的播放器时间轴恒 0） | `LyricsPresentationRefreshPolicy.cs:8-49` |
| 陈旧源冻结 | 读取失败时把快照标记 `IsStale`、停止推进（3 秒窗口） | `NetEaseMemoryContinuity.cs:27-32` |
| 行间转场 | 同一曲同一行的 progress 走"补丁"，换行/换曲走"滚动"（560 / 760 ms） | `presentation.js:51-57, 255-266` |

> 对照本项目：**只有一处在做平滑** —— `LyricsNativeRenderer.MeasuredRow.SetScanTarget`（`LyricsNativeRenderer.cs:1360-1384`），常量 `ScanSmoothingMaxJump = 0.35`（:122）、`ScanSmoothingBackwardTolerance = 0.02`（:123）、`WordScanSmoothingDuration = 90 ms`（:117）。它和上游的 0.35 / 0.02 / 90 ms 是同一套数字（同源），**但本项目把它用在"渲染器内部"**，位置层的抖动依然会原样传到选行逻辑（`LyricLineIndexPolicy` 无迟滞）—— 所以行号该跳还是会跳。

### 5.6 哪些该抄、哪些不该抄
**建议抄（按性价比）**
1. **位置来源换成特征码 + 偏移**（§5.1）：一次性消灭"地址集合随机"这个根本不确定性；代价是要维护特征码，且要先确认 `_schedulePointer` 的语义（见下"未验证"）。**这是用户点名的"借鉴上游"方向。**
2. **陈旧源冻结**（§5.2）：读不到就冻结若干秒，而不是落到会跑偏的本地秒表。
3. **连续性判据 + 短过渡**（§5.5 前两条）：把"后退 >2% 直接落地"反过来用 —— 在位置层就拒绝后退，而不是让擦亮头倒着爬。
4. **"id 优先于搜索"**：本项目已有（`NetEaseLyricsProvider.cs:35` 的 `MatchScore = 100`），保持。

**不要抄**
- 用 `Duration <= 0 → return 0` 的外推（本项目网易云时长常为 0，会退化成"永远 0 秒"）；
- WebView2 + 2428 行 JS 歌词引擎（本项目用原生 WPF 渲染已经很轻）；
- 多来源评分/合并/缓存那一整套（本项目只需要一条网易云取词路径）；
- 直接照搬内存偏移而不做版本校验（上游自己也没有校验，失效就抛异常）。

**未验证 / 风险**
- 上游的内存偏移来自第三方项目 `Kxnrl/NetEase-Cloud-Music-DiscordRPC`（`NetEase.cs:1` 注明），**`THIRD-PARTY-NOTICES.md` 里没有它的署名，许可证未核实** —— 移植前必须先确认许可证并补署名。
- 上游把 `_schedulePointer` 的 double 当作"当前播放位置"，但树内没有换算代码（不减起点、不缩放），**该字段语义需要一次真机实验确认**（若它其实是绝对时间戳，本项目 `[0, Duration]` 的钳制会在第一行之后全部错位）。
- 上游的网络请求与 YRC 分词都在 NuGet 包 `Lyricify.Lyrics.Helper 0.2.0`（Apache-2.0）里（`NetEaseLyricFetcher.cs:48-53` 并发调 `GetLyric` + `GetLyricNew`，前者给行级、后者给逐字级），**仓库里没有端点/签名实现可抄**。

---

## 6. 建议的修复顺序（从便宜到贵）

### 6.1 先补可观测性（半天，必须先做）
`TaskbarLyricsWindow.xaml.cs:683-733` 的 `UpdateFrame()` 每拍都会拿到新 `_frame`（`:690`），但只在**可见性跳变**时打日志（`:710-721`）。改成：
- `_frame.CurrentLineIndex` 变化时打一行：`行切换: {行下标} ← 位置 {position:0.0} 秒（来源 {来源}）`；
- 位置来源每拍或每秒打一行（内存/秒表、采样时刻、原始值），别只在切换时打。

这样 S2 的"卡住"能一次播放就判定：是位置不动，还是行号不动，还是渲染不刷新。

### 6.2 修仲裁规则（针对 S3，最便宜、最可能立刻见效）
**第一刀就砍在 `SmtcMediaReader.ResolvePosition` 的信任判据上**（`:420`）：把"`reportedPosition > 0` 就信"改成"**要么它和另一条通道对得上，要么它单调**"。三种可选强度：
1. **向后即不信（最小改动）**：`reportedPosition < _lastReportedPosition - 1.5` 时不采信（继续用内存通道/秒表），只记 pending；下一次若它继续向前再恢复信任。这条能直接干掉 74 次"塌回开头"。
2. **双通道互相校验**：网易云场景下，只要内存通道锁着，就以内存值为准；SMTC 值与内存值相差 > 2–3 秒时判 SMTC 不可信（现在的代码恰好相反：`> 0` 就赢）。
3. **加"可信度"状态机**：连续 N 拍与本地秒表一致才把 SMTC 标记为可信；一旦出现塌回/大跳就降级为不可信若干秒。
另外把 `StalledPollThreshold = 8`（`:35`）的"停摆"判据补一条：**值不推进不算停摆，但值在小范围内来回抖也要算停摆**（现在 `|Δ| ≥ 0.01` 就把停摆计数清零，见 §3.4 的"钉在第一行"机制）。

### 6.3 位置层加保护和可观测（针对 S1、S3）
1. **单调钳制**：向后跳只在"确认是 seek"时接受（现在 `>3 秒` 的跳变只打日志、照样采纳，`SmtcMediaReader.cs:408-415`）。
2. **行号迟滞**：`LyricLineIndexPolicy.FindIndex` 是纯函数、无滞后（`LyricLineIndexPolicy.cs:21-37`），而渲染器的 `SetScanTarget` 明确"向后 >0.02 就立刻落地"（`LyricsNativeRenderer.cs:122-123,1376-1381`）。要么在位置侧钳住，要么在选行侧允许"同一行内不回退"。
   —— **2026-10-16 已实施（v1.4.9）**：选了"在选行侧"这条路，新增 `Classes/Services/Lyrics/Presentation/LyricLineCursor.cs`（纯策略，行号不回退 + 同一行内擦亮位置只增不减，`BackwardSeekToleranceSeconds = 0.6` 秒内的小幅回退被吸收；真回拖、换歌、行集合变化立即重置），`LyricsPresentationProjector.Project` 增加可选参数 `LyricLineCursor? cursor`，`TaskbarLyricsWindow` 持有常驻实例。做法与上游 §5.5 的连续性判据（`normalized >= previousProgress - 0.02`）同源，但把"允许回退 0.02"扩大到 0.6 秒的位置容差，并额外保证行号不回退。探针 `tools/LineCursorProbe` 16 项断言 `RESULT: PASS`（含"不传迟滞器照样退 / 传了就不退 / 真回拖仍换行"的端到端投影对比）。
3. **通道自证**：内存通道锁定后连续 N 拍与本地秒表对照，偏差超阈值就作废重扫（现在 `网易云内存通道已失效` 一次都没打过，说明没有任何自证机制）。
4. **兜底策略**：秒表只适合短时间顶替，超过若干秒（例如 30 秒）应改为"冻结行号"而不是继续跑偏 —— 上游的做法见 §5.5（`IsPlaying=false, PlaybackRate=0` 冻结 3 秒）。

### 6.4 位置来源本身（针对 S1，最根本）
按代价排序：
1. 把上游 AF Media Bar 的机制搬过来（见 §5）：它**不扫内存、不猜地址**，而是对 `cloudmusic.dll` 做特征码匹配拿到两个全局指针（播放器对象 + 调度器），位置是**直接读调度器里的 double**，并且外层还有 3 秒的"读不到就冻结"连续性保护 —— 这正是本项目缺的两件事。
   —— **2026-10-16 已实测可行**（§3.8，`tools/SignatureProbe` PASS，位置/时长/状态/id 四项互证）。
   实施口径：特征码通道作为网易云位置的**首选**，匹配失败或读不到时**退回**现有扫描通道；两个通道都给不出
   才落到本地计时。附加成功后把真实时长一并交给快照（网易云现在时长恒为 0）。
   —— **2026-10-16 已实施（v1.4.8）**：`Classes/Services/NeteaseSignatureChannel.cs` + `NeteasePositionService` 里的
   首选切换（100 毫秒一拍，读不到打一行日志回退）；`SmtcMediaReader` 对特征码通道跳过健全性检查与内存看门狗、
   并采用它给出的真实时长。待真机确认（见 `HANDOFF.md` §三.9）。用特征码读到的歌曲 id 接进取词路径仍是下一版的事。
2. 若网易云新版本能稳定上报 SMTC 时间轴，就把 SMTC 提为主通道、内存通道降为兜底；
3. 保留现在的自研内存通道，但做 §6.3 的自证 + 收敛（成本最低，风险是地址集合本身选错）。

### 6.5 取词侧（与同步解耦，别混着改）
- 查 Kugou / SodaMusic 为什么 0 成功率；
- 把"无歌词（纯音乐）"与"接口失败"在日志/状态里分开；
- `LyricsMatchStrictness` 当前是 `Lenient`（minimum=50），用户是在放宽严格度来救取词 —— 别把这个当成取词正常的证据。

---

## 7. 验收方法与锚点（都要落到日志/探针，不能只靠肉眼）

**构建 / 发布 / 自检**
```powershell
# 隔离 SDK 构建（HANDOFF.md §五）
$env:DOTNET_ROOT="$PWD\..\.dotnet"; ..\.dotnet\dotnet.exe build src\LyricsBar\LyricsBar.csproj
# 单文件发布（注意：运行中的实例会锁住 dist\LyricsBar.exe，先退出或换 -o 目录）
dotnet publish src\LyricsBar\LyricsBar.csproj -c Release -r win-x64 --self-contained true -p:PublishSingleFile=true -o dist-XXXX
# 离屏预览（13 张 PNG，含 08-pure-music）与诊断（写进日志，不写 stdout）
LyricsBar.exe --render-preview D:\out\lyr
LyricsBar.exe --diagnose "歌名" "歌手"
# 探针
dotnet run --project tools\SettingsRoundTrip   # 设置窗口双向读写
dotnet run --project tools\PureMusicProbe      # 纯音乐/无歌词呈现矩阵
dotnet run --project tools\MatchProbe          # 网易云队列同名曲/歌手校验（用真实队列文件）
```
注意：`--diagnose` 是 GUI 子系统程序，**输出只在 `lyricsbar.log` 里**；`Diagnostics.cs:52` 用的也是同一个 `SmtcMediaReader`，但它构造请求时 `NetEaseSongId: null`（`Diagnostics.cs:75/195`），因此**诊断路径永远走不到"按 id 精确取词"**，查 id 相关问题必须靠真机日志。

**日志锚点清单（grep 这些字符串）**
| 字符串 | 含义 | 源头 |
| --- | --- | --- |
| `换歌: ` | 当前曲目（唯一能把画面和歌对上的凭据） | `LyricsCoordinator.cs:136` |
| `网易云队列命中` / `歌手与当前曲目对不上` / `首同名曲` | id 反查的四种判定 | `NeteaseQueueService.cs:100/116/124/128` |
| `检测到播放位置跳变` | 位置向后/向前跳（S3 的证据） | `SmtcMediaReader.cs:415` |
| `已改用网易云进程内存中的播放位置` / `暂时读不到，已退回本地计时` | 位置来源切换 | `SmtcMediaReader.cs:452/464` |
| `网易云内存位置扫描未通过` / `已找到` / `已锁定 N 个播放位置地址` / `通道已失效` | 内存通道状态 | `NeteasePositionService.cs:213/224/339/346` |
| `网易云内存通道已失效（…原因），将重新扫描` | 看门狗作废了内存锁定（v1.4.6 起；健全性作废也走这行，锚点前半段不变） | `NeteasePositionService.cs`（`InvalidateChannel` 路径） |
| `网易云内存锁定未通过健全性检查：…本拍不采用` | 新锁定与计时相差 >900 秒 / 换歌后 3 秒不归零（v1.4.7，全局计时器形状） | `SmtcMediaReader.cs`（`MemoryLockSanityPolicy`） |
| `本地计时已连续顶替 … 冻结播放位置` / `真实位置通道已恢复，解除本地计时冻结` | 本地计时顶替冻结与恢复（v1.4.6） | `SmtcMediaReader.cs` |
| `歌词栏显示` / `歌词栏隐藏` | 可见性跳变（**不是**逐行日志） | `TaskbarLyricsWindow.xaml.cs:718-720` |
| `取词结束: source=… status=…` | 一轮取词的结局 | `LyricsService.cs:125-127` |
| `来源取词结果: source=… status=…` | 单个来源的结局 | `LyricsService.cs:99-100` |

**判定标准（建议写进下一版的验收清单）**
1. 连续播放同一首网易云歌曲 ≥ 30 分钟：`检测到播放位置跳变` 中向后跳变 = 0；
2. 位置与网易云界面显示的时间差 ≤ 0.5 秒（对数次采样）；
3. 逐行日志里行下标单调不减（除 seek）；
4. 无"镜像"现象：切到下一首后 5 秒内出现该曲的 `换歌:` 且行下标从 0 开始；
5. **新日志必须是"逐行级"的**（`行切换: …`），否则"卡住"永远只能靠肉眼争论（§6.1）。

---

## 8. 仓库、发布与文档约定（别踩）

- **两个仓库**：开发库 `…\2026-10-14-20-18-19\LyricsBar`（含内部文档）；上传库 `…\LyricsBar-github-upload`（用户发布用，只放用户文档）。
- **用户在 GitHub 上删掉了四份内部文档**：`HANDOFF.md`、`SOFTWARE-STATUS.md`、`RENDERER-REWRITE.md`、`UPLOAD-CHECKLIST.md`。**不要再把它们传回公开库**，README 也不得再引用它们（`README.md` / `README.zh-CN.md` 已经改成只引用 `CHANGELOG.md` / `THIRD-PARTY-NOTICES.md` / `LICENSE`）；这些文档只在开发库保留，历史版本可从 git 里取。
- **版本号**：`src\LyricsBar\LyricsBar.csproj` 的 `<Version>`；随版本要同步 `CHANGELOG.md`、`HANDOFF.md`、`SOFTWARE-STATUS.md`（开发库）、`README.md` 的版本行、上传库的 `docs/github-upload-manifest.csv`（用上传库的 `tools\regen-upload-manifest.ps1` 重新生成，`docs\_mdcheck.js` 做 markdown 检查）。
- **发布流程**：上传库提交 → 推送 `main` → 打 `vX.Y.Z` 注解 tag → 用 `CHANGELOG.md` 对应段落做 GitHub Release 正文 → 上传 `LyricsBar.exe` 资产（运行中的实例会锁住 `dist\LyricsBar.exe`，先 `dotnet publish` 到临时目录再上传）。
- **探针约定**：新行为尽量落成 `tools\` 下的探针（可 `dotnet run`、打印 `RESULT: PASS/FAIL`），而不是只靠临时脚本；`SettingsRoundTrip` 会在结束时还原用户的 `settings.json`。
- **当前未发布**：1.4.4 只提交在本地（开发库 `a2021c2`、上传库 `3efba72`），**没有推送、没有 tag、没有 Release**，等真机确认。

---

## 9. `HANDOFF.md` 里已经过期的一条（重要）

`HANDOFF.md:266` 原文（完整一行，含后半句）：

> - **不要动**：`Classes/Services/NeteasePositionService.cs` + `Classes/Interop/ProcessMemory.cs`（网易云播放位置的只读内存通道，实测通过）；`Classes/Services/Lyrics/**` 的取词/解析/匹配/繁简转换。

**这条的前半句按今天的证据作废**：内存通道正是"不同步 / 反复跳"的最大嫌疑（28 次扫描失败、35 次重锁、84 次跳变、地址数 3–113 乱跳、从不自我作废）。
上一轮之所以没人碰它，就是因为这条"实测通过"的约定；而"实测通过"很可能只是**在某一首歌上、某一段时间里**通过。
后半句（`Classes/Services/Lyrics/**` 取词/解析/匹配/繁简转换）仍然有效，改动仍需谨慎 —— 但注意 v1.4.4 已经动过 `NeteaseQueueService`（它不属于 `Lyrics/**`）。
接手后请连带修改 `HANDOFF.md:266`，写明"位置层可改，但必须带 §7 的验收"。

---

## 10. 未决问题（交给下一位）
1. "1.4.4 卡住"到底是 UI 无响应还是歌词停在某行？（§6.1 补日志后一次播放即可定性）
2. 内存通道锁定的地址集合为什么在 3–113 之间乱跳？其中混了哪些字段？（上游用特征码+偏移绕开了这个问题，见 §5.1）
   —— **v1.4.7 补**：乱跳的上界其实是 5000 上下。网易云更新后进程里出现一个 12:39 起算的全局计时器，数千份
   副本全部按 1 倍速前进，与真实位置的判据完全一致，扫描分不出（§3.7）。要彻底回答需 dump 内存对照；
   当前做法是锁好后用"与本地计时的关系 / 换歌归零"两条性质识别并拒绝，治本仍看 §6.4。
   —— **v1.4.8 已绕开**：位置不再依赖扫描（特征码通道首选，扫描只作后备），这个问题只影响后备通道的可用性。
3. 网易云报的 SMTC 位置为什么会在真值与小值之间反复塌陷？（§3.4 只证明了现象）它是否与"拖动进度条 / 切换播放模式 / 每首歌开头"有关？
4. Kugou / SodaMusic 为什么 0 成功率？
5. 移植上游的 `_schedulePointer` 之前，必须先验证那个 double 就是"当前播放位置"（§5.6 未验证项），以及第三方偏移来源的许可证。
   —— **前半已答（2026-10-16，§3.8）**：调度器 double 就是播放位置（1.00× 推进率 + 时长与接口逐毫秒一致 + 状态字段=Playing）。
   **许可证仍未决**：特征码源自 Kxnrl/NetEase-Cloud-Music-DiscordRPC，在查清之前 `tools/SignatureProbe` 与移植代码只留在开发仓库。
6. 本地秒表兜底要不要设"最大顶替时长"？（现在可以一直顶替下去；上游的做法是冻结 3 秒，见 §5.2）
   —— **v1.4.6 已做**：`LocalClockStandInGuard` 连续顶替满 30 秒冻结位置，等真实通道恢复（见 §6 状态注记）。
7. 移植上游特征码方案前，需要先确认用户当前网易云版本的 `cloudmusic.dll` 里两条特征码是否仍然匹配。
   —— **已答（2026-10-16，§3.8）**：两条都命中（`.text +0x10138B5` / `.text +0xBD53B`），可以直接用。
8. §3.7 那个 12:39 起算的全局计时器到底是什么字段？健康位置簇为什么时隐时现（同一次播放里 13:58:32 扫得到、
   之后只剩计时器簇）？要不要给扫描加"候选值必须与本地计时的量级相容"的粗筛（例如 >3600 秒的候选直接丢）？
   —— **v1.4.8 后优先级下降**：`MemoryLockSanityPolicy` 已能识别并拒绝它，且位置首选源已不是扫描。
9. **把特征码通道读到的歌曲 id 接进取词路径**（v1.4.8 只作为可观测能力）：`NeteaseSignatureChannel.TryGetSongId`
   已能拿到播放器自己记的 id（`153784` 经官方接口核对正确），接上后"同名曲给错 id"这类问题就不用再依赖
   队列文件的歌手匹配（§4.1）；接线前要跑 `tools/MatchProbe` 与纯音乐/占位行相关探针，确认回退路径不变。
