# LyricsBar 工作交接文档 / Handoff

> 生成时间：2026-10-16
> 当前版本：1.5.1（`src/LyricsBar/LyricsBar.csproj` `<Version>1.5.1</Version>`）

---

## 一、本次会话已完成的工作

### 0. 界面三件事：分块磨砂、曲目信息宽度、字体与颜色（v1.5.0，最新）

用户提了三条（原文见下），都在这一版落地。三条的共同点是"设置窗口写、宿主读"，所以每一条都配了探针或往返断言。

- **① 栏分成两块，指针压在哪一块就只糊哪一块**（原来是整条栏一起磨砂）：新判定
  `Classes/Services/Lyrics/Presentation/LyricsHoverRegionPolicy.cs` 是**纯函数**——先把「封面 + 曲目信息」这一块的
  宽度算出来（封面占「边长 + 间距」，曲目信息占「宽度 + 间距」，各自关掉时贡献 0），再拿指针相对内容左沿的位置
  跟它比：分界点**左侧（含左侧内边距）算信息块**、右侧（含右侧内边距）算歌词。内边距只有几 DIP，就近归给相邻块，
  悬停因此没有死区。指针位置读不到（NaN / 无穷）时判成 `None`，两边都不糊。
  渲染器接口随之把 `SetOverlay(bool)` 换成 `SetOverlay(LyricsOverlayRegion)`（`None` / `Info` / `Lyrics`）：
  原生渲染器给封面与曲目信息、歌词两块**各挂一个 `BlurEffect`**，换块时旧块淡出、新块淡入（7 DIP、140 毫秒），
  淡出结束后才摘掉效果与黑膜（否则模糊会一直留在已经清晰的文字上）；网页渲染器发 `{ region }`，
  `Web/Lyrics/app.js` 给布局加 `overlay-visible` / `info-overlay-visible`，`style.css` 只给对应的那一块加
  `filter: blur(7px)`，不再给整条栏上膜。
- **② 指针停在曲目信息上时提示「鼠标滚轮上下曲」**：新增 `InfoHintPanel`（`TaskbarLyricsWindow.xaml` 里 row 0 /
  col 0，平时 `Tag=Hidden`，命中测试关闭所以不抢滚轮），只有信息块被悬停时才由 `UpdateTransportTag` 改成 `Shown`；
  文案是那七个字，11px。
- **③ 曲目信息宽度可调**：设置窗口新增滑块（`0 = 自适应`，`40–400 DIP`），规则写在
  `Classes/Services/Lyrics/Presentation/LyricsTrackInfoWidthPolicy.cs`（自适应模式上限 `AutoMaximumDip = 160`）。
  滑块下限是 0 而规则只认 0 或 ≥40，所以停在 10/20/30 会被夹到 40、**并且把滑块自己推回 40**——不然标签显示 10、
  实际生效 40。宿主侧 `ResolveTrackInfoWidthDip` 先看手动宽度，再退回 `min(自然宽度, 160)`。
- **④ 字体只留常用几种 + 加粗/斜体**：新 `Classes/Settings/LyricsFontCatalog.cs` 列 15 款
  （雅黑 / 等线 / 宋体 / 楷体 / 黑体 / Segoe UI / Arial / Times New Roman / Consolas）。原来是把
  `Fonts.SystemFontFamilies` 全塞进下拉，一打开先看到几百个图标字体与语言包字体；下拉仍是**可编辑**的，清单外
  字体直接输名字即可，所以只是"常用项靠前"，不是白名单。新增「加粗」「斜体」两个开关
  （`LyricsFontBold` / `LyricsFontItalic`），渲染器把它们合进 `ResolveTypeface(family, weight, italic)`，对**两行歌词
  与曲目信息的标题/歌手一起生效**；字体族没有斜体字形时由 WPF 合成倾斜。
- **⑤ 文字颜色预设**：新 `Classes/Settings/LyricsTextColorPalette.cs` 给 9 个浅色
  （纯白 / 暖白 / 淡金 / 天蓝 / 湖绿 / 樱粉 / 浅紫 / 浅灰 / 深灰——栏本身半透明，太饱和或太暗会跟壁纸糊在一起），
  设置窗口画成色块，点一下即写进颜色框；颜色框没动，`#RRGGBB` 与颜色名照样能手输。**注意**：v1.4.2 曾经加过色板
  又回退（见 §一.5），这次是重新加回来，并且明确保留 RGB 手输这条路。
- **验证**：新增 `tools/HoverRegionProbe`（**38 项断言**：分界点宽度的加减与负间距、正好压在分界点上算信息块、
  左右内边距就近归属、`NaN`/无穷的指针判 `None`、宽度规则的 0/负/NaN 视为自适应与 10 → 40、400 上限、
  字体与颜色清单的重复与格式）；`tools/SettingsRoundTrip` 增加加粗 / 斜体 / 宽度滑块 / 色板的往返断言
  （含"滑块停在 10 会被夹到 40 且回弹到 40"、重新打开窗口能读回）；`--render-preview` 增加 `14-info-overlay`
  （现在 **14 张**）——它与 `10-overlay` 互为证据：一张歌词被糊、信息清晰，一张反过来。七条旧探针全部回归
  `RESULT: PASS`；构建 0 警告 0 错误。
- **待真机确认（`dist-150`）**：指针在栏上左右移动时只有指针所在的那半被糊、另一侧立刻恢复清晰；信息块上的提示
  文案是「鼠标滚轮上下曲」；拖宽度滑块时曲目信息跟着变宽且不被裁掉；加粗/斜体、字体清单与色块在真机上生效。

用户原文：**①** 「将封面、曲目信息和歌词分成2个部分，且当鼠标指针放到其中之一上时只有该部分模糊其他正常显示，并且可以调节曲目信息的宽度。鼠标指针放在曲目信息上面的时候模糊后提示信息为鼠标滚轮上下曲。」**②** 「字体选择方面：保留常用的几种即可，再加上字体加粗、斜体等功能。」**③** 「字体颜色：添加几种常用的颜色选项。保留通过RGB代码自定义颜色。」

### 0.1 擦亮三件事：上滚收尾不再把擦亮拉回开头、行级歌词也擦亮、日志说清拿到的是哪种歌词（v1.4.10）

用户在真机测 1.4.9 时报「有些歌词是可以逐字擦亮的，有些歌词不行」和「有些歌词逐字擦亮的时候会在每一句开头擦亮
一两个词后就会跳回开头重新开始再唱完这句歌词」。这是两个独立的问题，都在这一版修掉。

- **① 上滚收尾把擦亮拉回开头（真 bug）**：`LyricsNativeRenderer.StartRoll` 的收尾回调原来落地的是**起滚那一帧**
  （闭包捕获的 `frame`），而它是换行瞬间的快照、`WordScanProgress` ≈ 0；渲染端又规定"倒退立即落位"
  （`MeasuredRow.SetScanTarget`：`clamped < previous - ScanSmoothingBackwardTolerance` 时直接改写 `ScanDisplay`），
  于是主行的扫描头被拉回 0 再扫一遍。同一处还有第二个后果：上滚途中的帧只刷新升格行、不会更新 `_lastFrame`，
  收尾补齐进度帧时 `sameLine` 判定为假，**同一句会被滚两次**。修法：收尾落**最新一帧**（同曲同行的排队帧），
  并把 `_lastFrame` 一起补上；只有排队帧属于"再下一句"时才接着滚。上滚时长（560 / 760 毫秒）、位移与缓动全部未动，
  因此这是回到上游 `queueLatest` 的语义，不是新的动效设计。
- **② 行级歌词也擦亮（用户明确要的）**：`LyricHighlightPolicy.ResolveProgress` 在**没有逐字时间轴**时不再返回
  null，改为按整行窗口线性摊到整行（新增 `ResolveSyntheticProgress`）：`LineScanSecondsPerCharacter = 0.22` 秒/字、
  下限 `MinimumLineScanSeconds = 0.9` 秒，取 `min(行窗口, 估算值)` 作有效时长，估完保持全亮——长尾句（间奏、
  拖长尾音）不会让扫描头慢慢爬。有真实逐字时间轴的行走**原路**，一个字都没改。设置文案同步为
  「逐字擦亮（有逐字时间轴就逐字，没有就按整行时间推算）」，`AppSettings.LyricsSyllableHighlightEnabled` 的注释也改了。
- **③ 可观测性**：`行切换` 那行现在带 `歌词 来源/格式/同步级别（分 …）` 与 `本行 逐字 N 段/M 字`——"为什么有的歌
  擦亮、有的不擦亮"从此在日志里直接可见（网易云只对一部分曲目给 YRC，其余只有 LRC）。另外新增 `擦亮倒退` 告警：
  同一行内投影进度回退超过 `ScanRegressionTolerance = 0.05` 就记一条（每行最多一条），它是"扫描头跳回开头"的
  现场证据，修好之后这条日志应当**完全不出现**。
- **探针**：`tools/LineCursorProbe` 16 → **20 项断言**（新增行级合成擦亮 0 → 约一半 → 1 → 保持 1、长尾行按估算
  保持全亮、行窗口缺失（`End` 未补齐）仍按字数估算、有逐字时间轴的行不受影响）；六条旧探针全部回归 PASS；
  构建 0 警告 0 错误。
- **真机确认（2026-10-16 16:14–16:19，`dist-1410` 已通过）**：用户答复"没问题"——每一句都是连续擦亮、不再
  跳回开头，行级歌词同样擦亮；该次会话 706 条 `行切换`，`擦亮倒退` 0 条，`[Error]`/`[Warn]` 0 条，
  两类歌词都跑到了（44 条 `Yrc` 逐字 + 18 条 `Lrc/LineSynced` 行级）。详见 §三.11。

### 0.2 选行迟滞：位置抖动不再把画面往回带（v1.4.9）

v1.4.8 把位置换成"读播放器自己的字段"之后，位置这条线已经准了；这一版补的是 `HANDOFF-NETEASE-SYNC.md` §6.3 的
最后一条（行号迟滞），也就是 v1.4.3 时代「擦亮反复跳 / 有些时候不能依次擦亮」的最后一道保险：**位置偶尔抖一下，
画面也不许往回走**。

- **新增 `Classes/Services/Lyrics/Presentation/LyricLineCursor.cs`**（选行迟滞器，两条规则）：
  ① 行号不回退——位置在本行内抖动、甚至掉到行首之前不到 `BackwardSeekToleranceSeconds = 0.6` 秒，仍旧显示同一行；
  ② 擦亮位置不回退——同一行内，用于算行内进度与逐字擦亮的位置只增不减。
  真往回拖（位置退到当前行起点之前超过 0.6 秒）时两条规则立即让路；换歌、或同一首歌重新取到歌词导致行集合变化时
  状态整体重置，迟滞绝不跨曲生效。
- **接线**：`LyricsPresentationProjector.Project` 增加可选参数 `LyricLineCursor? cursor`（不传 = 旧的纯函数行为），
  行内进度与逐字擦亮改用 `LyricLineSelection.ScanSeconds`。`TaskbarLyricsWindow` 持有常驻实例
  （`private readonly LyricLineCursor _lineCursor = new();`）并在每帧投影时传入；`--diagnose` 与各探针不传，
  于是"迟滞生效"与"旧行为"两条路都还能各自被验证。
- **可观测性收尾（§6.3 第 1 条）**：`NeteasePositionService` 每秒读一次播放器自己记的歌曲 id，换歌才写一行
  `网易云特征码通道读到歌曲 id: …（播放器自己记的 id）。`；退回扫描通道或空闲关机时清掉这份记忆，
  "通道断过一截"在日志里看得出来。这个 id 是下一版接进取词路径、根治同名曲错配的凭据。
- **新增探针 `tools/LineCursorProbe`**（16 项断言，`RESULT: PASS`）：容差常量未被改动、正常前进不受影响、
  行内抖动（10.5→9.9 秒）与容差内回退（9.5 秒）都不回退、同一行擦亮位置单调、真回拖（9.3 秒）与回拖到开头
  立即让路、"前奏"与"位置早于首行"两种边界、换歌与行集合变化都重置、连续抖动 10 拍零回退、`Reset()` 从零开始；
  最后三项是端到端投影：不传迟滞器时行内进度照样退（旧行为），传了就不退，真回拖仍立刻换行。
- 回归：`PureMusicProbe`、`SettingsRoundTrip`、`MatchProbe`、`PositionProbe`、`PositionGuardProbe`、
  `SignatureProbe` 全部 `RESULT: PASS`；构建 0 警告 0 错误。
- **待真机确认**：网易云放歌时歌词应逐句按序擦亮、不往回跳；换歌后日志里应出现
  `网易云特征码通道读到歌曲 id: …`。

### 0.3 位置改成读播放器自己的字段（v1.4.8）

用户把 v1.4.3 定为"基本能用"的基准，而 1.4.4–1.4.7 连续四版都没能稳定超过它——这条线索把问题从**取词**挪回**位置**：那条内存扫描通道治不好（§一.0.4 的全局计时器就是它的新失效形态），于是按 `HANDOFF-NETEASE-SYNC.md` §6.4 换成上游 AF Media Bar 的做法。

- **新增 `Classes/Services/NeteaseSignatureChannel.cs`**：在 `cloudmusic.dll` 的 `.text` 段里按上游那两条特征码
  （`AudioPlayerPattern` / `AudioSchedulePattern`，与上游字符串逐字节一致）定位两个 RIP 相对全局指针，
  位置就是调度器指针上的那个 double；同一个播放器对象上 `+0xa8` = 时长、`+0x60` = 播放状态（`Playing` 等五态）、
  `+0x50` → `+0x10` 是播放器自己记的歌曲 id（std::wstring，短串 SSO，取第一个 `_` 之前）。
  **不是猜**：上游从 Kxnrl 的 DiscordRPC 抄来的固定偏移，本机实测直接可用。
- **真机实测（本机 `D:\LenovoSoftstore\Install\wangyiyunyinle\cloudmusic.dll`，2026-09-18 构建）**：两条特征码
  都命中；一台候选进程先失败（解析出的调度器地址读不到合理值），换下一个候选即
  `网易云特征码通道已附加：…（调度器读数 228.78 秒）。`，附加约 100 毫秒；`--diagnose` 报
  「特征码通道可用（用时约 0.5 秒，时长 231.9 秒，播放状态 播放中）」，间隔 1 秒三次读数
  229.22 → 230.17 → 231.26 秒（1 倍速）。时长与网易云接口核对：261.538 秒对 261537 毫秒（差 1 毫秒）。
- **接线（位置来源顺序）**：`NeteasePositionService.LoopAsync` 先 `_signature.TryRead(...)`，成功就
  `SetPosition(..., true)`、停用扫描通道（清地址、释放读者句柄）、按 `SignaturePollIntervalMilliseconds = 100`
  睡一拍；读不到（网易云没跑 / 特征码失效 / 读失败累计 5 次）打一行
  `网易云特征码通道读不到位置，退回内存扫描通道。` 后走原来的扫描通道，两条通道的作用与冷却全部保留。
- **两条看门狗对特征码通道不适用（关键接线细节）**：`MemoryLockSanityPolicy` 与 `MemoryChannelWatchdog`
  是为"扫描可能锁到全局计时器"设计的；特征码读的是播放器自己的字段，中途开始播放时位置本来就与本地计时
  差一大截，硬套会把正确值判成垃圾。`SmtcMediaReader` 新增 `_lastFromSignature`，特征码工作时整段跳过健全性
  检查与看门狗（切换那一拍 `Reset()` 两者，免得旧窗口的账留到下次结算）。
- **顺带补上真实时长**：网易云 SMTC 上报的时长通常为 0（进度条一直空着）；`+0xa8` 是准的，现在随快照发布
  （`effectiveDuration`），Memory / Player / 本地计时三条分支都带上；本地计时分支另有 `standInDuration` 兜底。
- **id 读得到但本版不接线**：`TryGetSongId` 三种读法依次试探、只在解出 `<数字>_…` 时接受，本版只作可观测能力
  ——它是下一版根治同名曲的手段（`HANDOFF-NETEASE-SYNC.md` §10 里有交代）。
- `Diagnostics.WaitForNeteaseMemoryAsync` 改成先等特征码通道（5 秒），不可用才等扫描锁定（20 秒）。
- 日志锚点：`网易云特征码通道已附加：…（调度器读数 … 秒）。` /
  `网易云位置改用特征码通道（…），不再扫描内存。` /
  `已改用网易云播放器的位置字段（特征码通道）：… 秒，时长 … 秒，播放状态 播放中。` /
  `网易云特征码在当前 cloudmusic.dll 上未命中（AudioPlayer 命中/未命中，AudioSchedule 命中/未命中），退回内存扫描通道。…`。
  另外注释里修掉一处笔误：`NeteasePositionService` 类头 doc 里"播放位置通道"的说明现在写明扫描是后备。
- 探针 `tools/SignatureProbe`（独立、不引用 LyricsBar：自己找窗口类 `OrpheusBrowserHost` 的进程、自己解 PE、
  自己比特征码，采样 8 拍判 1 倍速与时长/状态合理性）→ `RESULT: PASS`；`PositionProbe`、`PositionGuardProbe`、
  `PureMusicProbe`、`SettingsRoundTrip`、`MatchProbe` 回归全 PASS；构建 0 警告 0 错误。
- **风险（已记入 `HANDOFF-NETEASE-SYNC.md` §10）**：① 特征码与偏移来自上游，上游注明改自
  `Kxnrl/NetEase-Cloud-Music-DiscordRPC`，其许可证未核实、不在 `THIRD-PARTY-NOTICES.md` 里；② 网易云升级后
  特征码可能失效——失效会打"未命中"并自动退回扫描通道，不影响可用性。
- **待真机确认**：网易云放歌时日志应出现 `网易云位置改用特征码通道`；此后的 `播放器上报的位置跳变` 不该再有
  0.x 秒的塌回形状；擦亮应连续、不反复跳，换歌后位置归零（调度器读数直接归零，不再靠判据猜）。

### 0.4 真机测试揪出的两个问题与修复（v1.4.7）

v1.4.6 发到 `dist-146` 后用户真机测试网易云，报「歌词匹配不准，且不会动了」。日志（14:00 段）一次说清：

- **看门狗误报健康锁定（v1.4.6 接线 bug）**：13:58:32 锁定 37 个健康地址、位置 163 秒与所唱一致，
  10 秒后却被判「推进速度持续不符」作废。根因：看门狗的窗口基线拍采集于**钉基线之前**——内存采到 163.1
  时时钟基线还是旧值（计时 12.7），而 pin 当拍就把时钟改成 ≈163，窗口结算时算出时钟"推进"150 秒、
  内存只推进 10 秒。误报→重扫→第二次扫描锁中垃圾簇，此后再回不到正常锁定。
  修法：`SmtcMediaReader` 里看门狗调用移到 pin **之后**，注释记了这段来龙去脉。
- **扫描锁到全局计时器（网易云更新后的新失效形态）**：内存位置变成 4776–4969 秒，零点在当天 12:39:12
  （严格 1 倍速、数千份副本、单次锁定 4192–5161 个地址，健康锁定只有 37 个），**换歌不归零**——每首新歌
  都从同一个递增计数器选行、越过所有行尾时间戳，歌词钉在最后一行不动。进程启动时间实测 05:06
  （uptime 32337 秒），**排除**"进程运行时长"猜想。读失败判据无效（地址一直读得到）。
  修法：新增 `Classes/Services/MemoryLockSanityPolicy.cs`，在仲裁之前把关——① 新锁定的位置必须与本地计时
  相差 ≤ `LockAgreementSeconds = 900` 秒（计时基准挂在最近采信的真实位置上，正常差几秒；计时器与当前曲目
  无关，一锁上就差几十分钟；只查新锁定那一拍，已建立的锁定允许拖进度条的阶跃）；② 换歌后位置必须在
  `TrackResetGraceSeconds = 3` 秒内落回 `TrackResetCeilingSeconds = 20` 秒以内（新歌从零唱是铁律；
  app 启动后第一首不布防）。不过就把它当作"读不到"，发布权交回本地计时。作废走
  `InvalidateChannel(reason, sanityBackoff: true)`：30 秒冷却，不吃 1.5 秒短冷却（真机 13:58–14:02
  每 10 几秒白扫一次 430MB 全是垃圾）。
- 新日志锚点 `网易云内存锁定未通过健全性检查：…`；探针 `tools/PositionGuardProbe` 扩到 **27 项断言**
  （11 个健全性形状全部取自日志实测数据）；四条旧探针回归 PASS；构建 0 警告 0 错误；
  `dist-147/LyricsBar.exe` 已发布并冒烟（`--render-preview` 13 张图）。**待真机确认**：不应再出现
  `已改用网易云进程内存中的播放位置：4xxx 秒` 这种量级。

### 0.5 位置层两个看门狗（v1.4.6，其一看门狗调用点在 v1.4.7 修过）

按 `HANDOFF-NETEASE-SYNC.md` §6.3 补上 v1.4.5 之后仍缺的两处保护，各自抽成纯策略 + 探针：

- **内存通道看门狗**（新增 `Classes/Services/MemoryChannelWatchdog.cs`）：锁定之后，内存位置必须与本地计时
  **同步推进**——10 秒窗口内两条通道的推进量之差持续超过 5 秒，就作废重扫。补的缺口：真机日志里内存通道
  一天重锁 35 次、锁定地址数 3–113 乱跳，而「通道已失效」一次都没打过——旧失效判据（连续 4 拍读不到候选值）
  抓不到"锁到别的东西"。比的是**推进量**不是绝对值：绝对值分歧是仲裁每拍都在处理的正常现象，
  用户拖进度条时两条通道一起跳，都不误伤；暂停期间位置不动，不判定（分不清卡死与暂停）。
  作废经 `NeteasePositionService.InvalidateChannel(...)` 落到轮询循环里清地址并重扫（复用换歌那条 1.5 秒
  短冷却，不吃 20 秒失败退避）。
- **本地计时顶替上限**（新增 `Classes/Services/LocalClockStandInGuard.cs`）：本地计时连续顶替满 30 秒仍无真实
  通道，就把位置**冻结**在最近一次采信的真实位置上，等通道恢复再解除。补的缺口：秒表与真实位置之间没有反馈，
  两条真实通道同时长时间缺席时（内存扫描失败一天 28 次、上报值又脏）秒表越跑越偏。只统计播放中的顶替
  （暂停时位置不动，无偏差可积累）；用户手动同步/微调立即解冻。
- 日志：`网易云内存通道已失效（…原因），将重新扫描。`（锚点不变）/ `本地计时已连续顶替 30.0 秒仍无真实通道，
  冻结播放位置（N 秒），等待通道恢复。` / `真实位置通道已恢复，解除本地计时冻结（N 秒）。`
- 新探针 `tools/PositionGuardProbe`（16 项断言）`RESULT: PASS`；四条旧探针回归全 PASS；构建 0 警告 0 错误。
- **待真机确认**：两者都是"通道异常才显形"的保护，正常播放不产生新日志。附带领带修了
  `NeteasePositionService` 类注释里"SMTC 时间轴恒为零"的旧结论（§3.4 已证伪：会周期性塌回 0–1.5 秒）。

### 1. 原生歌词渲染器（v1.4.0 主线）

按 `RENDERER-REWRITE.md` 把歌词渲染层从 WebView2 换成了原生 WPF 自绘：

- **新增 `ILyricsRenderer` 接口**（`Classes/Services/Lyrics/ILyricsRenderer.cs`）：统一原生与 WebView2 两套实现的公开面。
- **新增 `LyricsNativeRenderer`**（`Classes/Services/Lyrics/Presentation/LyricsNativeRenderer.cs`，~1100 行）：
  - 两行歌词、换行上滚（单行 560ms / 译文对 760ms）
  - 逐字擦亮（两遍绘制 + 渐变不透明度遮罩）
  - 超长行按 65% 锚点水平滚动
  - 封面交叉淡入淡出 + 首字母色块
  - 曲目信息块
  - 悬停磨砂（原生 `BlurEffect`）
  - 四种对齐（含左右分离）
  - 物理像素对齐（`SnapToPhysicalPixel`）
- **宿主接入**：`TaskbarLyricsWindow` 按 `AppSettings.LyricsRendererEngine` 选择渲染器，默认原生。
- **内存优化**：`LyricsBar.csproj` 关闭 `EnableCompressionInSingleFile`，实测空闲 **~28MB**、播放中 **~57MB**（之前压缩单文件是 112–148MB）。

### 2. 网易云位置周期塌陷导致的「擦亮反复跳」：修好了（v1.4.5）

**背景（用户反馈）**：用户从 1.4.3 起反复说网易云「擦亮反复跳」「有些不能依次擦亮」。先前一直当成渲染层的问题，直到 1.4.4 的排查把日志补全后才发现证据一直躺在日志里。

**根因（真机日志实证，2026-10-15/16，8385 行）**：网易云上报的 SMTC 时间轴会**周期性塌回 0–1.5 秒**。同一时刻内存通道读到 **288.2 秒**，而上报值在 0.4 / 3.4 / 49.2 / 33.5 之间乱跳。全日志 84 次位置跳变里 **74 次向后跳、且全部落在 3 秒以内**（`检测到播放位置跳变` 那行打印的是上报的原始值，不是采纳值，所以以前看着像"用户一直在拖进度条"）。旧规则是"只要上报值 > 0 就整段采纳"，并且**内存通道与上报值从不互相印证**（读到了就用内存，读不到才用上报）——于是脏值直接变成播放位置，歌词行被拽回第一行再追回来，擦亮进度条与行下标同时倒退。

**改了什么**：

- 新增 `Classes/Services/PositionArbitrationPolicy.cs`（纯策略，不碰 Win32）：把三条通道（播放器上报 / 进程内存 / 本地计时）的取舍独立出来，规则是 ① 内存可用时必须与上报值互相印证，相差超过 `AgreementToleranceSeconds = 3` 秒采用内存值；② 只有上报值可用时，"上一拍 > `CollapseCeilingSeconds = 5` 秒而落点 ≤ 5 秒"的向后跳**先按本地计时顶住**，同一落点连续 `BackwardConfirmationPolls = 3` 拍（约 0.75 秒）才承认真实跳转；③ 向前跳与其它位置的向后跳（真 seek）立即采纳。`Reset()` 与曲目身份一起清历史，换歌回到开头不会被误判成塌回。
- `Classes/Services/SmtcMediaReader.cs`：`ResolvePosition` 尾部改为调用仲裁；本地计时**常开**（播放中始终累加，暂停冻结），其基准 `_localClockBaselineSeconds` 挂在最近一次采信的真实位置上——这样它顶替那几拍给出的是"真实位置附近"的值，而不是"从换歌起算"的值（后者会在"程序启动时歌已经在播"的场景里把歌词直接拉回第一行，反而制造出它要防的跳变）。新增 `LogPositionDecision`：位置来源切换、与内存值相差过大、塌回判定各记一行，并把这些行里打印的原始值与采纳结果区分清楚。
- `Views/TaskbarLyricsWindow.xaml.cs`：新增 `LogLineChange()`，每次换行记一行 `行切换: 第 N 行「…」（播放位置 X 秒，来源 …）`，位置取投影时真正用来选行的那个值（含外推），因此两边日志可以直接对照。
- `Presentation/LyricsPresentationProjector.cs`：顺手修掉 `BuildTrackInfoFrame` 签名后多出来的一个空格（`…)    {` → `…)` 换行 `{`），纯格式。

**验证**：新增 `tools/PositionProbe` 把仲裁的 13 个形状固定成断言（一致 / 不一致 / 只上报塌回 / 连续三拍确认 / 向后 seek 到 60 秒 / 向前 seek / 换歌清历史 / 脏值恢复清候选 / 暂停不判定 / `Reset` 后清空 …），`RESULT: PASS`；`tools/PureMusicProbe`、`tools/SettingsRoundTrip`、`tools/MatchProbe` 仍 `RESULT: PASS`（`MatchProbe` 的同名曲用例在当前播放队列里没有同名曲，由探针自行 `SKIP`）；构建 0 警告 0 错误。

**待真机确认**：这一条**只能在真机上验证**——探针证明的是仲裁在给定输入下选了哪条通道，不能证明用户看到的不再是"擦亮反复跳"。验收看两行日志：`播放器上报的位置塌回开头…`（说明脏值被挡住了）与 `行切换: 第 N 行…`（看行下标是否单调递增）。

**教训**：把"数据脏"当成"渲染错"排查了两天。日志里那行跳变一直在报，但只打印**原始值**、不打印"最终用了谁"，于是完全误导了判断——**排障日志必须写清"输入是什么、最后采纳了什么"**。

### 3. 网易云同名曲下「放 A 显示 B 的歌词」：修好了（v1.4.4）

**背景（用户反馈）**：「oh不歌词匹配机制又出错了」。追问确认症状是**歌词与曲目对不上**（放着一首歌，显示的是另一个歌手的另一首歌的歌词），但用户没给具体歌名——这一轮是从日志与代码反推的。

**排查为什么难**：日志 7608 行里**没有一行记录当时在放什么歌**，无法把界面上的歌词和曲目对上；能定位的只有"哪一轮取词以什么来源、什么分数结束"。于是先确认取词链路本身没坏（`--diagnose` 用真实播放器逐首试取：`暖暖 / 梁静茹` 命中 `NeteaseSearch` 67 行 Yrc，「晴天 / 周杰伦」走 `LRCLIB` 42 行 Lrc），再看错配从哪来。

**根因**：`Classes/Services/NeteaseQueueService.cs` 的 `TryResolveSongId(title, artist)` 是网易云**按 id 精确取词**的唯一入口。它按"曲名（含别名）归一化后完全相等"在队列里找，而歌手是**软条件**——原实现注释写着"同名不同歌手的概率很低，真的出现时曲名完全相等仍然比什么都不给更有价值"，于是同名多首时它把**最后一条候选**交了出去。这个错误被另外两条既有机制放大：`NetEaseLyricsProvider` 对按 id 取到的结果一律 `result with { MatchScore = 100 }`；`LyricsService` 又在"偏好来源达到提前结束分"时**当场结束这一轮**。于是另一个 id 的歌词以满分胜出，还把其它来源全挡在门外，界面上完全看不出错。

**实证**：用户队列（593 首）里确实存在同名曲——「好きだから。」两首（`1856722728` 『ユイカ』 / `1889339132` 『ユイカ』/れん）、「いつも何度でも」两首、「美梦」两首、「爱的就是你」两首、「泪桥」两首、「LIES」两首、「Call of Silence」三首。新建探针 `tools/MatchProbe` 拿**这份真实队列文件**直接调 `TryResolveSongId`，7 项断言里 3 项失败：唯一曲名 + 错误歌手照样给 id、同名 + 歌手完全对不上照样给 id、同名 + 歌手为空照样给 id。修前输出 `RESULT: FAIL（3 项不符合预期）`。

**改了什么**：

- `Classes/Services/NeteaseQueueService.cs`：歌手从软条件改成**硬条件**。歌手对得上 → 立刻确认并返回 id；对不上先记进 `unconfirmed`。循环结束后：`unconfirmed` **不是恰好一条** → 不给 id（同名多首时另记一行日志）；恰好一条且（当前歌手为空或队列条目没有歌手信息）→ 没有歧义，给 id；恰好一条但双方歌手都有值又对不上 → 不给 id 并记日志。最坏情况就是退回原来的搜索路径，也就是修复前的正常表现。类注释里"歌手只是第二层校验"的说法一并改掉，并写明**同名里随便挑一首正是"另一首歌的歌词"的来源**。
- 同文件新增 `Describe(QueueTrack)` 与 `LogResolution(string)`（配 `_lastResolution`：同一首歌被反复解析时只写一行）：命中的 id、以及"为什么这次跳过按 id 取词"都进日志。
- `Classes/Services/LyricsCoordinator.cs`：`OnMediaSnapshotChanged` 的换歌分支加一行 `换歌: 曲名 — 歌手（来源）`。这类问题此前**根本无法事后对照**，现在日志里既有"当时在放什么"，也有"用了哪个 id"。
- `Classes/Services/Lyrics/Providers/NetEaseLyricsProvider.cs`：`MatchScore = 100` 处补注释，写明满分的前提是 id 真的属于当前曲目——即上面那条硬条件。

**验证**：`tools/MatchProbe` 7 项断言全部 `ok`、`RESULT: PASS`（修前 FAIL 3 项）；`tools/PureMusicProbe`、`tools/SettingsRoundTrip` 仍 `RESULT: PASS`；构建 0 警告 0 错误。

**教训**：软条件 + 命中即满分 + 提前结束这三件事叠在一起，会把"猜"变成"锁定错误答案"，而用户完全看不出来。凡是"命中即满分"的来源，它前面的识别必须是硬条件。

### 4. 纯音乐 / 无歌词时整条栏消失：修好了（v1.4.3）

**背景（用户反馈）**：「为什么纯音乐不显示内容啊，有些显示有些不显示。」附带截图：网易云在放《Bloom of Youth》（纯音乐），设置里「在封面右侧显示曲目信息块」与「纯音乐 / 无歌词时显示曲名与歌手」都开着，而任务栏上只剩下歌词栏的背景——封面与曲目信息块一起不见了。

**根因（两处，互相独立）**：

1. **投影器把"无条件可显示"直接当成"隐藏"**。`LyricsPresentationProjector.Project` 在歌词行为空时走一个三岔口：兜底开关关（或取词还没完成）就返回 `LyricsPresentationFrame.Hidden`。而 `Hidden` 在宿主侧等于 `SetBarVisible(false)`——**整条栏淡出**。封面与曲目信息块虽然不走歌词帧、各自单独下发，却都画在这条栏里，栏一淡出它们跟着消失。用户截图正好命中这一路：曲目信息块开着，兜底路径被有意让开（避免同一份曲名印两遍），于是返回 `Hidden`。
2. **占位行的短行规则会误杀真歌词**。`LyricPlaceholderPolicy` 原判定是"整行等于标记词，或**整行不超过 24 字符**且含标记词"。「纯音乐，请欣赏这一首歌」规范化后是 11 字符，于是整句被当成占位丢掉——同一首歌里出现这种句子就会少一行，看起来像"有些显示有些不显示"。同类的还有来源的各种变体（「该歌曲为纯音乐」「這是一首純音樂」…）原先不在标记表里。

**改了什么**：

- `Presentation/LyricsPresentationProjector.cs`：兜底开关命中时照旧返回曲名/歌手帧；**其余情况一律返回新的 `BuildEmptyFrame(snapshot)`**——可见、两行都是空串、`TrackId` 与 `IsPlaying` 照常。空行不占宽度（自动宽度量到 0），剩下封面与曲目信息块自己的宽度。`Hidden` 现在只表示"没有媒体会话 / 用户在设置里关掉了歌词 / 连曲名都没有"。
- `Presentation/LyricPlaceholderPolicy.cs`：判定从"整行长度上限"改成"**标记词之外只剩几个字**"（`MaximumTrailingCharacters = 2`，逐条标记取最长匹配后算残留）；标记表补齐简繁变体「该歌曲为纯音乐 / 該歌曲為純音樂 / 此歌曲为纯音乐 / 此歌曲為純音樂 / 该歌曲为没有填词的纯音乐 / 該歌曲為沒有填詞的純音樂 / 这首歌是纯音乐 / 這首歌是純音樂 / 这是一首纯音乐 / 這是一首純音樂 / 没有歌词 / 沒有歌詞 / 无歌词 / 無歌詞 / 暂无歌词信息 / 暫無歌詞信息 / 暂无歌词内容 / 暫無歌詞內容」。`MaximumContainedMarkerLength` 随之删除。
- `Classes/Settings/AppSettings.cs` + `Views/SettingsWindow.xaml`：把那个开关的说明改准确——关掉它只是**不再占用歌词行**（只剩封面，开了曲目信息块时还有那一块），不再是"什么都不显示"。
- `src/LyricsBar/RenderPreview.cs`：新增 `08-pure-music` 帧（可见 + 两行空，300×48，只剩封面），磨砂与上滚帧各自后移一位，现在是 **13 张、编号 01–13 连续无重复**。
- `tools/PureMusicProbe/`（新）：纯音乐呈现探针，把"这一首没有歌词"的各种组合直接投成帧再看结果，并顺带钉住占位行过滤（真歌词不能被误杀、带括号/书名号的占位行仍要被拦下）。

**验证**：探针 `RESULT: PASS`（6 组呈现矩阵 + 第二行开关 + 12 条占位变体 + 2 条反例）；`--render-preview` 13 张图，`08-pure-music.png` 目视确认只剩封面；构建 0 警告 0 错误。

### 5. 「文字颜色」常用颜色色板：v1.4.2 加了又回退，v1.5.0 重新加回

**背景**：用户要求"在文字颜色那里添加几种常用颜色"。

**做过什么（v1.4.2）**：`Views/SettingsWindow.xaml` 外观区颜色输入框下面加一行「常用颜色」，`Views/SettingsWindow.xaml.cs` 里用 `ColorPresetPanel` 铺出 **9 个色块**——纯白 `#FFFFFF` / 米白 `#FFF6E5` / 浅金 `#FFE082` / 天蓝 `#8FD3FF` / 青绿 `#8CE8C8` / 樱粉 `#FFB3C7` / 浅灰 `#C9CDD4` / 深灰 `#6B7280` / 纯黑 `#000000`；点一下写进 `ColorBox`、即时生效并存盘。验证沿用独立探针 `tools/SettingsRoundTrip`：9 个色块逐个 `Measure`/`Arrange`/渲染并**读回中心像素**，9 个色值逐字节一致，再对「天蓝」发一次真实 `Click`，核对 `ColorBox.Text` / 内存设置 / `settings.json` / `ColorPreview.Background` 四处一致，`RESULT: PASS`。

**为什么回退**：用户看过真机截图后明确要求「回退到没有添加几种常用文字颜色的版本」，不需要这组色块。

**回退范围（同属 v1.4.2）**：

- `Views/SettingsWindow.xaml`：删掉「常用颜色」标签行、`ColorPresetPanel`、以及"点一下常用颜色即可填入…"的 `CardHint`。
- `Views/SettingsWindow.xaml.cs`：删掉 `ColorPresets` 常量表、`BuildColorPresets()`、`ParsePresetColor()`、构造函数里的 `BuildColorPresets();` 调用及随之无用的 `using`。
- `tools/SettingsRoundTrip/Program.cs`：删掉 `VerifyColorPresets()` 与 `MeasureButtonColor()`（下拉框往返那部分探针保留，仍 `RESULT: PASS`）。
- **保留**：`ColorBox` 本身（自由填 `#RRGGBB` 或颜色名）与 `ColorPreview` 预览块，与 v1.4.1 及更早版本一致；`RenderPreview.cs` 的帧编号重排与色板无关，也保留。

**v1.5.0 重新加回**：用户这次明确要求「字体颜色：添加几种常用的颜色选项。保留通过RGB代码自定义颜色。」——所以色板回来了，而且换了实现：预设表移到 `Classes/Settings/LyricsTextColorPalette.cs`（9 个浅色：纯白 `#FFFFFF` / 暖白 `#FFF3E0` / 淡金 `#FFE082` / 天蓝 `#90CAF9` / 湖绿 `#80CBC4` / 樱粉 `#F8BBD0` / 浅紫 `#CE93D8` / 浅灰 `#E0E0E0` / 深灰 `#9E9E9E`，都挑"压在任何壁纸上都还能读"的浅色），界面侧不再用 `Button`（本文件里 `Button` 的模板会在悬停/按下时改底色，会让色块显示成错误的颜色）而是 22×22 的 `Border` 色块，点一下只做一件事：`ColorBox.Text = preset.Hex`（`TextChanged` 已经负责预览与存盘）。`tools/SettingsRoundTrip` 里对应的断言也回来了：色块数量、点一下后 `ColorBox` 文字与磁盘一致、重新打开窗口仍生效。

### 6. 左右分离「依次亮起」的尝试与回退（v1.4.2，已回退）

**背景**：用户要求左右分离下逐字亮起时**依次亮起**——擦亮头从主行一路走到第二行，而不是把下一句搬到左上角再滚一次（改之前一换行就把第二行整句搬上去，同一句歌词要亮两遍）。

**做过什么**：帧里加 `CascadeHighlight` / `NextWordScanProgress` 两个字段，原生渲染器命中时不做上滚（`ApplyInPlace`）而把第二行的扫描目标设成它自己的轨迹，网页渲染器同帧取消在途动画直接落位；`--render-preview` 加过 `12-cascade-split` 帧，另建 `tools/CascadeProbe`（32 项断言）钉住投影器的判定。

**为什么回退**：

1. 投影器第一版把判定写在**下一句**挑出来的来源上（`nextSecondary`），只要下一句带译文/音译就整帧自关。用户那首歌第二行顺序是「音译 → 翻译 → 下一句」，于是该功能几乎从不生效——用户实测反馈就是"无效"。
2. 改判**当前句**的来源（`currentSecondary`）后断言探针 32/32 通过，但**用户真机再看仍然是"不行"**。教训：探针只能证明"帧里的判定算对了"，证明不了两帧之间擦亮头的观感；这类连续位移的观感改动，没有真机确认就不算验证通过——而真机确认只能由用户做。

**回退范围**（`git checkout HEAD --` 对下列文件是权威基线，注意 `Presentation/LyricsNativeRenderer.cs` 当时还未入版本库、是手工回退的）：

- `Presentation/LyricsPresentationProjector.cs`：删掉两个帧字段及其计算，`Hidden` / `Project` / `BuildTrackInfoFrame` 三处构造恢复。
- `Presentation/LyricsNativeRenderer.cs`：删掉 `IsSplitCascade` 与 `PresentCore` 里的落位分支、`ApplyInPlace` 与上滚途中的第二行扫描同步。
- `LyricsWebViewRenderer.cs`、`Web/Lyrics/presentation.js`、`Web/Lyrics/app.js`、`Web/Lyrics/index.html`、`Web/Lyrics/style.css`：`git checkout HEAD --` 整体还原（`index.html` 的 `#incomingLineScanText`、`app.js` 的 `setSecondaryWordScanProgress`/`clearSecondaryWordScanProgress` 与 `applyFrame` 的落位分支、`style.css` 里被放宽的 `.next-line.word-scanning` 选择器都随之消失）。
- `RenderPreview.cs`：删掉 `12-cascade-split` 帧与 `RenderCascadeAsync`；**保留**编号重排这一项修复。
- `tools/CascadeProbe/`：整个删除。

**保留下来的一项**：离屏自检的编号重排（原先 `08`–`13` 两套重复编号，`12` 还被两张图共用）。回退当时是 **12 张图、编号 01–12 连续无重复**：`01` 居中 / `02` 左右分离 / `03` 译文对 / `04` 超长行滚动 / `05` 字距 / `06` 无封面靠左 / `07` 省略号 / `08-overlay-before` + `08-overlay` 磨砂前后 / `09-roll-before` + `10-roll-mid` + `11-roll-after` 上滚三帧。**v1.4.3 又在第 8 位插入 `08-pure-music`（纯音乐留栏帧）**，磨砂与上滚各自后移一位，现在是 **13 张图、编号 01–13 连续无重复**：`08-pure-music` / `09-overlay-before` + `10-overlay` 磨砂前后 / `11-roll-before` + `12-roll-mid` + `13-roll-after` 上滚三帧。

### 7. 两个 UI BUG 修复

- **设置窗口下拉框点不开**：自定义 ComboBox 模板漏了 `ToggleButton`（WPF 靠它切换 `IsDropDownOpen`），补上后字体/对齐/中文转换/停靠位置四个下拉框正常展开。
- **左右分离时新行先出现在右侧**：`Split` 对齐下 `.next-line.promoting` 没提前改成靠左，导致升格行在 560ms 上滚全程贴在右边。补了 CSS 规则与原生渲染器的对等处理。

### 8. AF Media Bar 歌词匹配分析 + 移植

用户反馈 AF Media Bar 歌词匹配更准确、能选第二句优先级。分析结论：

| 差异点 | AF Media Bar | LyricsBar（改之前） |
|---|---|---|
| 网易云歌曲 ID | 从进程内存读取（`NetEaseMemoryReader`） | **永远是 null**，没有网易云媒体源 |
| 匹配严格度 | 有「宽松/适中/严格」三档设置 | **只有一档**（固定 55 分门槛） |
| 第二行顺序 | 用户可调整翻译/音译/下一句的优先级 | **硬编码**（翻译→音译→下一句） |

已落地的改进：

- **网易云队列反查服务** `NeteaseQueueService.cs`：
  - **不碰进程内存**，只读网易云本地队列文件（`%LOCALAPPDATA%\NetEase\CloudMusic\WebData\file\playingList` 与 `fmPlay`）
  - 按曲名（含别名）+ 歌手反查歌曲 ID；**歌手是硬条件**（v1.4.4）：对不上、或队列里同名曲不止一首时一律不给 ID
  - 命中后填充 `LyricsRequest.NetEaseSongId`，走网易云「按 id 精确取词」路径（100 分命中）；跳过原因与所用 ID 都写进日志
  - 已接入 `LyricsCoordinator`，换歌时自动尝试
- **匹配严格度**：
  - 新增 `LyricsMatchStrictness` 枚举（`Lenient`/`Balanced`/`Strict`）
  - 新增 `LyricsMatchStrictnessPolicy`：三档对应不同的最低匹配分与首选源采纳门槛
  - `LyricsService`、`LyricsSearch`、`QQMusicLyricsProvider` 都已接入
- **第二行优先级**：
  - 设置窗口新增「第二行优先」下拉框：翻译优先 / 音译优先 / 下一句优先
  - 映射到 `LyricsSecondaryLineSettings.Order` 数组
- **诊断增强**：`--diagnose` 现在会报告「网易云本地队列」命中状态

### 9. 内存：附加特征码通道时不再整段读 `.text`（v1.5.1）

用户反馈"后台占用在 130–140 MB 区间"。先确认不是泄漏：私有工作集在 99–131 MB 之间随播放起伏，句柄 1109–1143、
线程 26–32 都稳定，日志里只有一条闲置交还（`程序已闲置超过 1 分钟，将闲置工作集交还操作系统。`）——那条来自
`WorkingSetTrimmer`，只在**没在播放**时触发一次，所以播放中的数字它管不着。真正的问题是**附加特征码通道那一刻有一个
+55 MB 的私有提交台阶**：`NeteaseSignatureChannel.ReadTextSection` 按段大小 `new byte[27,188,323]` 把
`cloudmusic.dll` 的 `.text`（本机 25.9 MB）整段读进来，再加每块 4 MB 的临时数组、`Array.Copy` 进大数组、
块尾 `Array.Resize`——触及约 31 MB、提交约 55 MB，而且那个大数组是 LOH 垃圾，不触发 gen 2 回收就一直算常驻；
候选进程里第一个位置读数不合理时还会再整读一遍。

改动：`ReadTextSection` 拆成 `FindTextSection`（只按 PE 头拿段地址与长度）+ `ScanTextSection`（一个 4 MB 缓冲反复用，
块与块之间用一个 `bridge` 拼上"上一块的尾巴 + 这一块的头"、重叠 `needle-1` 字节，跨块的特征码照样命中），
`FindPattern` 多了 `length` 参数——缓冲是复用的，尾部的旧数据不算数。触及页面从约 31 MB 降到约 4 MB，也不再产生 LOH。

实测（同一条 `--diagnose` 路径，20 毫秒采样私有提交）：**峰值 95.2 MB → 43.2 MB**，附加那一刻的台阶消失；
附加用时仍约 0.5 秒，位置 / 时长 / 播放状态读数不变、歌曲 id 照读。`tools/SignatureProbe` 新增 [2b] 自检：
用同一份真实 `.text`，把块大小压到特征码正好骑在块边界上（7 组：`4 KB` 与两个偏移 ±1 / ±8 / ±19 / ±(len-1)），
要求流式扫描与整段扫描给出同一个偏移；探针仍 `RESULT: PASS`。

---

## 二、文件改动清单

### 新增文件

| 文件 | 说明 |
|---|---|
| `src/LyricsBar/Classes/Services/Lyrics/ILyricsRenderer.cs` | 渲染器接口 + `LyricsWebStyle` |
| `src/LyricsBar/Classes/Services/Lyrics/Presentation/LyricsNativeRenderer.cs` | 原生 WPF 渲染器；**v1.4.10 收尾落地最新一帧**（原来落起滚帧，会把擦亮拉回 0 并让同一句滚两次，见 §一.0.1） |
| `src/LyricsBar/Classes/Services/Lyrics/Presentation/LyricHighlightPolicy.cs` | 逐字擦亮策略：有逐字时间轴按字算，**v1.4.10 起没有时间轴时按整行窗口合成擦亮**（每字 0.22 秒、下限 0.9 秒，见 §一.0.1） |
| `src/LyricsBar/Classes/Services/Lyrics/LyricsMatchStrictnessPolicy.cs` | 匹配严格度策略 |
| `src/LyricsBar/Classes/Services/NeteaseQueueService.cs` | 网易云队列反查；v1.4.4 起歌手是**硬条件**（歌手对不上或同名多首一律不给 id），并记录"用了哪个 id / 为什么跳过"（见 §一.3） |
| `src/LyricsBar/Classes/Services/PositionArbitrationPolicy.cs` | 位置仲裁策略：三条通道互相印证、塌回开头延后采纳（见 §一.2） |
| `src/LyricsBar/Classes/Services/MemoryChannelWatchdog.cs` | 内存通道看门狗：锁定后推进速度与本地计时持续不符就作废重扫（见 §一.0.5；调用点早于 pin 的误报已在 v1.4.7 修复） |
| `src/LyricsBar/Classes/Services/LocalClockStandInGuard.cs` | 本地计时顶替上限：连续顶替 30 秒冻结位置（见 §一.0.5） |
| `src/LyricsBar/Classes/Services/MemoryLockSanityPolicy.cs` | 内存锁定健全性检查：新锁定与计时相差 >900 秒、或换歌后 3 秒不归零 → 拒绝并带 30 秒退避重扫（见 §一.0.4；v1.4.8 起特征码通道工作时整段跳过） |
| `src/LyricsBar/Classes/Services/NeteaseSignatureChannel.cs` | **位置主力通道（v1.4.8）**：按上游两条特征码在 `cloudmusic.dll` 的 `.text` 里定位播放器对象与调度器，读位置 / 时长 / 播放状态 / 歌曲 id（见 §一.0.3）；**v1.5.1 不再整段读 `.text`，改流式扫描（一个 4 MB 缓冲反复用、块间重叠 `needle-1` 字节），附加时的私有提交从约 55 MB 台阶降到约 8 MB**（见 §一.9） |
| `src/LyricsBar/Classes/Services/Lyrics/Presentation/LyricLineCursor.cs` | **选行迟滞（v1.4.9）**：行号与擦亮位置都不回退，真回拖 / 换歌 / 行集合变化时才重置（见 §一.0.2） |
| `src/LyricsBar/Classes/Services/Lyrics/Presentation/LyricsHoverRegionPolicy.cs` | **悬停分区（v1.5.0）**：纯函数判定指针在「封面 + 曲目信息」还是「歌词」那一块上——算出信息块的 footprint（封面「边长 + 间距」、曲目信息「宽度 + 间距」，各自关掉贡献 0），分界点左侧算信息块、右侧算歌词；指针读不到时返回 `None`（见 §一.0） |
| `src/LyricsBar/Classes/Services/Lyrics/Presentation/LyricsTrackInfoWidthPolicy.cs` | **曲目信息宽度规则（v1.5.0）**：`0` = 自适应，否则夹到 `MinimumDip = 40` … `MaximumDip = 400`；自适应模式上限 `AutoMaximumDip = 160`（见 §一.0） |
| `src/LyricsBar/Classes/Settings/LyricsFontCatalog.cs` | **常用字体清单（v1.5.0）**：15 款随 Windows 分发且中文正常的字体族 + 「系统默认」标签；下拉仍可编辑，清单外字体照样能输（见 §一.0） |
| `src/LyricsBar/Classes/Settings/LyricsTextColorPalette.cs` | **文字颜色预设（v1.5.0）**：9 个浅色预设（`LyricsColorPreset(Name, Hex)`），设置窗口画成色块；颜色框仍支持 `#RRGGBB` 与颜色名（见 §一.0；v1.4.2 曾加过又回退，见 §一.5） |
| `src/LyricsBar/RenderPreview.cs` | `--render-preview` 离屏自检（**v1.5.0 起 14 张图**，编号 01–13 + `14-info-overlay`） |
| `tools/SettingsRoundTrip/` | 独立 net10 控制台探针：真实实例化 `SettingsWindow` 驱动下拉框往返（见 §三.2） |
| `tools/PureMusicProbe/` | 独立 net10 控制台探针：纯音乐 / 无歌词的呈现矩阵与占位行过滤（见 §一.4） |
| `tools/MatchProbe/` | 独立 net10 控制台探针：拿真实网易云队列验同名曲与歌手校验（见 §一.3） |
| `tools/PositionProbe/` | 独立 net10 控制台探针：位置仲裁的 13 个形状（见 §一.2） |
| `tools/PositionGuardProbe/` | 独立 net10 控制台探针：内存通道看门狗 + 本地计时顶替上限的 16 个形状（见 §一.0.5）+ 健全性检查的 11 个形状（见 §一.0.4），共 27 项断言 |
| `tools/SignatureProbe/` | 独立探针（**不引用 LyricsBar**）：自己找 `OrpheusBrowserHost` 进程、自己解 PE、自己比特征码，采样 8 拍判 1 倍速与时长/状态是否合理（见 §一.0.3）；**v1.5.1 增加 [2b] 跨块自检**——拿同一份真实 `.text`，用 7 组块大小（含把特征码正好压在块边界上的偏移）要求流式扫描与整段扫描同偏移（见 §一.9） |
| `tools/LineCursorProbe/` | 独立 net10 控制台探针：选行迟滞 + 行级合成擦亮的 **20 项断言**，含"不传迟滞器照样退 / 传了就不退 / 真回拖仍换行"的端到端三帧投影对比（见 §一.0.2） |
| `tools/HoverRegionProbe/` | **独立 net10 控制台探针（v1.5.0）**：悬停分区的 **38 项断言**——分界点宽度的加减与负间距、正好压在分界点上算信息块、左右内边距就近归属、指针 `NaN`/无穷判 `None`、宽度规则的 0/负/NaN 视为自适应与 10 → 40、400 上限、字体与颜色清单的重复与格式（见 §一.0） |

### 修改文件（核心）

| 文件 | 改动 |
|---|---|
| `LyricsBar.csproj` | 版本 1.5.1；关闭 `EnableCompressionInSingleFile` |
| `SmtcMediaReader.cs` | v1.4.5 接入仲裁与逐行日志；v1.4.6 接入两个看门狗；v1.4.7 修看门狗调用点（移到 pin 之后）并接入 `MemoryLockSanityPolicy`（仲裁前挡掉垃圾锁定，见 §一.0.4）；v1.4.8 特征码通道工作时跳过健全性检查与看门狗，并发布特征码给出的真实时长（见 §一.0.3） |
| `NeteasePositionService.cs` | v1.4.6 新增 `InvalidateChannel`；v1.4.7 增加 `sanityBackoff` 参数（健全性作废走 30 秒冷却）；**v1.4.8 位置首选特征码通道、100 毫秒一拍，读不到才退回扫描通道**（见 §一.0.3）；v1.4.9 每秒读一次播放器自己记的歌曲 id 并只在换歌时记一行（见 §一.0.2）；类注释里"SMTC 恒为零"的旧结论已更正 |
| `AppSettings.cs` | 新增 `LyricsRendererEngine`、`LyricsMatchStrictness`；修正 `LyricsShowTrackInfoWhenNoLyrics` 的说明（关掉只是不占歌词行，栏仍留着）；**v1.4.10 `LyricsSyllableHighlightEnabled` 注释改为“有逐字时间轴就逐字、没有就按整行推算”**；**v1.5.0 新增 `LyricsFontBold` / `LyricsFontItalic` / `LyricsTrackInfoWidthDip`，宽度经 `LyricsTrackInfoWidthPolicy.NormalizeManual` 归一（见 §一.0）** |
| `LyricsRetrievalPolicy.cs` | 严格度阈值策略 |
| `LyricsService.cs` | 应用严格度到取词流程 |
| `LyricsSearch.cs` | 严格度影响最低匹配分 |
| `LyricsCoordinator.cs` | 接入 `NeteaseQueueService`；v1.4.4 起换歌时记一行 `换歌: 曲名 — 歌手（来源）`（见 §一.3） |
| `TaskbarLyricsWindow.xaml(.cs)` | 宿主支持双渲染器切换；v1.4.5 起每次换行记一行 `行切换: …`；**v1.4.9 持有常驻 `LyricLineCursor` 并在每帧投影时传入**（见 §一.0.2）；**v1.4.10 `行切换` 增记歌词来源/格式/同步级别与本行逐字片段数，并新增 `擦亮倒退` 告警**（见 §一.0.1） |
| `SettingsWindow.xaml(.cs)` | 新增「歌词渲染」「匹配严格度」「第二行优先」三个下拉框（曾加的「文字颜色」常用颜色色板已在 v1.5.0 重新加回，见 §一.5；v1.5.0 `ColorBox` 本身未动）；**v1.5.0 字体下拉改为 `LyricsFontCatalog` 常用清单、`FontBoldCheck` / `FontItalicCheck` / `TrackInfoWidthSlider` / `ColorPresetPanel`（见 §一.0）**；`NoLyricsInfoCheck` 的文案与提示改准确（见 §一.4）；**v1.4.10 `SyllableCheck` 文案与提示改为“有逐字时间轴就逐字、没有就按整行时间推算”，并说明网易云只对一部分曲目提供逐字时间轴** |
| `Diagnostics.cs` | 新增网易云队列诊断；v1.4.8 位置通道检查改成先等特征码通道（5 秒）、不可用才等扫描锁定（20 秒）（见 §一.0.3） |
| `LyricsOverlayRegion`（`ILyricsRenderer.cs`） | **v1.5.0 `SetOverlay(bool)` → `SetOverlay(LyricsOverlayRegion)`**：`None` / `Info` / `Lyrics`，网页侧发 `{ region: "info" / "lyrics" / "none" }`（见 §一.0） |
| `LyricsPresentationProjector.cs` | 无歌词时返回可见的空歌词帧 `BuildEmptyFrame` 而不是 `Hidden`（见 §一.4）；**v1.4.9 增加可选参数 `LyricLineCursor? cursor`，行内进度与逐字擦亮改用迟滞后的位置**（不传 = 旧行为，见 §一.0.2） |
| `LyricPlaceholderPolicy.cs` | 占位行判定改成"标记词之外只剩 ≤2 字"，标记表补齐简繁变体（见 §一.4） |
| `RenderPreview.cs` | 把 `08`–`13` 的编号按输出顺序重排成连续无重复（v1.4.2），v1.4.3 插入 `08-pure-music` 后为 01–13（v1.5.0 新增 `14-info-overlay`，与 `10-overlay` 互为"只糊指针那一块"的证据，现共 14 张；曾新增 `12-cascade-split` 帧，已随回退删除） |
| `style.css` | 修复 `Split` 下 `.next-line.promoting` 对齐；**v1.5.0 不再给整条栏上膜**，改为 `.layout.overlay-visible .lyrics` / `.layout.info-overlay-visible .cover, .track-info` 各自 `filter: blur(7px)`，并给这两块加 140 毫秒淡入淡出（见 §一.0） |

### 文档更新

| 文件 | 改动 |
|---|---|
| `SOFTWARE-STATUS.md` | 新增 3.5/3.6 节，更新版本历史、验证记录 |
| `README.md` | 更新内存数据、系统要求、排查指南 |
| `RENDERER-REWRITE.md` | 标记已完成，保留原文作为依据 |
| `THIRD-PARTY-NOTICES.md` | 说明 WebView2 变为可选依赖 |

---

## 三、待验证 / 待收尾

### 1. 网易云队列反查的端到端验证 —— ✅ 已通过（2026-10-15 19:31，真实播放）
真实播放 **爱一点 — 莫艳琳** 时，生产日志出现：

```
已载入网易云播放队列: 593 个候选（跳过 3 条无标题或 ID 的条目）
取词结束: source=Netease score=100 / 39 行
```

同期歌词栏显示的就是这首歌自己的歌词（「看地上有个人 还睡不着」正是其第 4 个带时间戳的行）。`score=100` 只有**精确 ID 路径**会给出，搜索路径的 source 是 `NeteaseSearch`，所以反查命中链路闭环成立。

**两个要注意的地方（都会让人误判）：**

1. **`网易云本地队列: 命中歌曲 ID=xxx，将走精确取词路径` 这行在生产版日志里不出现** —— 它目前只写进 `--diagnose` 的裁决输出。所以生产日志里"看不到这行"不代表没命中，判据应看 `source=Netease` + `score=100`。
2. **`--diagnose` 本身验证不了这条路径**：它的自检取词把 `NeteaseSongId` 显式置为 `null`，走的是搜索兜底。因此同一天 18:44:09 与 19:31:32 两次自检都取到**别人的歌**（实测把「爱一点」搜成了周杰伦的《爱一点》），这是自检构造决定的，不是回归；诊断输出里的「命中歌曲 ID=276035」来自**播放队列反查**，也不能当作搜索路径可取到同名歌的证据（同名不同曲才是此处的关键点）。要单独跑诊断验证，得给它传 `songId`。

若要复现：独立复核队列文件的命令见 SOFTWARE-STATUS.md 验证记录（`FileShare.ReadWrite` 共享读 `playingList`，按 `id` 命中 `276035 / 爱一点 / 莫艳琳`；590 条 + 跳过 3 条 = 593）。

### 2. 设置窗口新控件的实际点击测试 —— 大部分已覆盖，剩一步人工

- 已做（2026-10-15 19:35，独立宿主真实实例化 `SettingsWindow` 做读写往返）：`StrictnessCombo` 改选「宽松」→ 落盘 `LyricsMatchStrictness: "Loose"`；改回「严格」→ 落盘回 `Strict`；两个下拉框实际宽度 326.0 / 189.0px 且开合前后不变，确认是真实可视控件而非空占位。
- 已做（2026-10-15 21:40，同一个探针扩了色板用例，「常用颜色」9 个色块逐个渲染并读回中心像素，9 个色值逐字节一致；点「天蓝」后 `ColorBox.Text` / 内存设置 / `settings.json` / `ColorPreview.Background` 四处都是 `#8FD3FF`，`RESULT: PASS`）。**该色板用例已随色板的回退一起删除**，现在探针只做下拉框往返。
- 剩一步：**真实鼠标展开下拉列表**没做 —— 本机沙箱下宿主用 `SendInput` 投递报 `ACCESS_DENIED`。人工点一次即可确认（v1.4.0 已修过"自定义 ComboBox 模板漏 ToggleButton 导致点不开"的根因）。

### 3. 发布产物的完整性 —— 已复核

最后一次 `dotnet publish` 报了一个 SDK 内部错误（`MSB4018`），但 `dist/LyricsBar.exe` 文件已写出（186MB）。

**已复核（2026-10-15）**：删掉 `dist/` 重跑发布，**`MSB4018` 未再出现**（此后每次发布都干净），产物与"关闭压缩后体积"一致。`dist\LyricsBar.exe --render-preview` 每次都把全部 PNG 出图（v1.4.2 是 12 张、01–12；v1.4.3 插入 `08-pure-music` 后是 13 张、01–13：01 居中 / 02 左右分离 / 03 译文对 / 04 超长行滚动 / 05 字距 / 06 无封面靠左 / 07 省略号 / 08-pure-music 纯音乐留栏 / 09-overlay-before + 10-overlay 磨砂前后 / 11–13 上滚三帧），无空白帧。该项可以视为关闭。

### 4. 左右分离「依次亮起」—— 已回退，不再做

2026-10-15：用户实测两轮都判"不行"，该功能**整体回退**（详见 §一.6 的复盘）。回退后不再有"差一次真机确认"这件事。留下的教训写进了 §一.6：这类连续位移动效的观感改动，自动化探针证明不了观感，必须由用户真机拍板；既然用户不要了，就不要再提。

### 5. 纯音乐 / 无歌词的呈现 —— 已修，真机路径已在日志里确认

2026-10-15：用户反馈"纯音乐不显示内容，有些显示有些不显示"。根因与改动见 §一.4；探针 `tools/PureMusicProbe` 全绿、`08-pure-music` 帧目视正确。

**2026-10-15 晚补记**：新构建（1.4.3）在真机上跑起来后，日志里 21:59:17 / 22:16:20 / 22:21:09 三处都出现 `歌词栏显示: 「」（行下标 -1）`——即"没有歌词可唱但栏留着"这条新路径确实在真机生效（修复前这些时刻是 `歌词栏隐藏`，整条栏淡出）。用户此后未再提纯音乐的问题。**若要彻底闭环，仍值得人眼确认一次**：放一首纯音乐，应看到封面（开着曲目信息块时还有曲名/歌手那一块）。

### 6. 网易云位置周期塌陷（「擦亮反复跳」）—— 已修，等一次真机确认

2026-10-16：用户从 1.4.3 起反复说"擦亮反复跳、有时不能依次擦亮"。根因是网易云上报的 SMTC 时间轴周期性塌回 0–1.5 秒（同一时刻内存读到 288.2 秒），而旧规则"上报值 > 0 就整段采纳"，且内存与上报值从不互相印证；改动见 §一.2，探针 `tools/PositionProbe` 13 项断言 `PASS`。

**待用户真机确认**：放一首网易云的歌，看两行日志——`播放器上报的位置塌回开头…`（脏值被挡住）与 `行切换: 第 N 行…`（行下标应当单调递增，不再成片回退）。

### 7. 网易云同名曲的歌词错配 —— 已修，等一次真机确认

2026-10-15：用户反馈"歌词匹配机制又出错了"（追问确认是歌词与曲目对不上）。根因是 `NeteaseQueueService.TryResolveSongId` 里歌手只是软条件，同名多首时会把最后一条候选按"精确 id"交出去，配上满分与提前结束就成了"锁定错误答案"；改动见 §一.3，探针 `tools/MatchProbe` 拿用户真实队列从 `FAIL（3 项）` 转 `PASS`。

**待用户真机确认**：放一首在队列里有同名曲的歌（例如「好きだから。」「いつも何度でも」「Call of Silence」），歌词应当来自**当前这一首**；如果又对不上，日志里现在有 `换歌: 曲名 — 歌手（来源）` 与 `网易云队列…按 id 精确取词：ID=…` 两行可以直接对照。

### 8. 位置层看门狗与健全性检查（v1.4.6→1.4.7）—— 探针全绿，v1.4.7 待真机确认

`HANDOFF-NETEASE-SYNC.md` §6.3 的剩余两项在 v1.4.6 落地（看门狗 + 顶替冻结），真机测试又揪出两件事并在 v1.4.7 修掉（详见 §一.0.4）：看门狗窗口基线采集早于 pin 导致误报健康锁定；网易云更新后扫描会锁到全局计时器（4776–4969 秒、换歌不归零）——后者由新增的 `MemoryLockSanityPolicy` 在仲裁前挡掉。`tools/PositionGuardProbe` 27 项断言 `RESULT: PASS`，四条旧探针回归全 PASS。

**待用户真机确认（dist-147）**：网易云放歌时日志不应再出现 `已改用网易云进程内存中的播放位置：4xxx 秒` 这种量级；若通道再锁错，应看到 `网易云内存锁定未通过健全性检查：…` 一行、随后位置由本地计时接手（歌词从本首歌开头跟唱）；看门狗与冻结仍只在异常时显形（`内存通道已失效（…推进速度持续不符）` / `冻结播放位置` / `解除本地计时冻结`）。

### 9. 位置改成读播放器字段（v1.4.8）—— 探针与 `--diagnose` 都过，等一次真机确认

2026-10-16：按 `HANDOFF-NETEASE-SYNC.md` §6.4 把位置来源换成上游的特征码方案（新增 `Classes/Services/NeteaseSignatureChannel.cs`，详见 §一.0.3）。本机实测两条特征码都命中，`--diagnose` 报出真实时长 231.9 秒、1 倍速推进；`tools/SignatureProbe` 与其余五条探针全部 `RESULT: PASS`；构建 0 警告 0 错误。

**待用户真机确认（`dist-148`）**：网易云放歌时应出现 `网易云位置改用特征码通道（…），不再扫描内存。`；此后不应再看到 `已改用网易云进程内存中的播放位置：…`，也不该再有 0.x 秒的塌回跳变；歌词擦亮连续、换歌归零；若日志出现 `未命中 … 退回内存扫描通道。`，说明这台机器的 `cloudmusic.dll` 与上游特征码不符，把该行连同模块路径一并反馈。

### 10. 选行迟滞（v1.4.9）—— 探针 16 项全绿，真机已确认

2026-10-16：`HANDOFF-NETEASE-SYNC.md` §6.3 的最后一条（行号迟滞）落地，新增 `Classes/Services/Lyrics/Presentation/LyricLineCursor.cs`，`LyricsPresentationProjector.Project` 增加可选参数 `LyricLineCursor? cursor`，`TaskbarLyricsWindow` 持有常驻实例；同时把特征码通道读到的歌曲 id 每秒记一次（换歌才写日志）。详见 §一.0.2，探针 `tools/LineCursorProbe` 16 项断言 `RESULT: PASS`，其余六条探针回归全 PASS。

**真机确认（`dist-149`，2026-10-16 由 v1.4.10 会话侧证）**：网易云放歌时歌词逐句按序擦亮、不往回跳（该次 706 条
`行切换` 里 `擦亮倒退` 0 条，且用户反馈的唯一"往回跳"是上滚收尾落错帧那个 bug，已在 §三.11 修掉）；换歌后日志里
出现 `网易云特征码通道读到歌曲 id: …`（本次三次换歌各一条）。"拖进度条往回拖立刻换行"由用户实测确认无异议。

### 11. 擦亮三改（v1.4.10）—— 探针 20 项全绿 + **真机已确认**

2026-10-16：用户报「有的歌擦亮、有的不擦亮」与「每句开头擦一两个词又跳回开头重来」。前者是数据决定的（网易云只对
一部分曲目提供逐字时间轴），这一版让**行级歌词也按整行窗口合成擦亮**，于是"擦不擦亮"不再取决于歌曲；后者是真
bug（`LyricsNativeRenderer` 上滚收尾落错帧，把擦亮拉回 0，同一句还会滚两次），已按上游 `queueLatest` 语义修掉。
同时给 `行切换` 日志补上歌词格式/同步级别/本行逐字片段数，并新增 `擦亮倒退` 告警。详见 §一.0.1；`tools/LineCursorProbe`
扩到 20 项断言 `RESULT: PASS`，六条旧探针全部回归 PASS，构建 0 警告 0 错误。

**真机确认（2026-10-16 16:14–16:19，用户跑 `dist-1410\LyricsBar.exe`）**：用户答复「没问题」——每一句都是连续
擦亮、不再跳回开头，行级歌词（`Lrc/LineSynced`）同样擦亮。日志侧证据：`[Error]`/`[Warn]` 0 条；特征码通道
16:14:08 附加成功；706 条 `行切换`；歌词格式分布 **44 条 `Netease/Yrc/MixedSynced`（逐字）+ 18 条
`Netease/Lrc/LineSynced`（行级，逐字 0 段）**，两类都在真机上跑过；`擦亮倒退` **0 条**（注意它盯的是投影出来的
进度，只能证明选行/位置这一侧干净，上滚收尾那个修复靠用户目视确认）。用户同时确认"匹配已经很准"，因此
"优先选带逐字时间轴的来源"这条**不做**。

### 12. 界面三件事（v1.5.0）—— 探针 38 项全绿，等一次真机确认

2026-10-16：用户提的三条（① 分块悬停磨砂 + 曲目信息宽度可调 + 信息块提示「鼠标滚轮上下曲」；② 字体只留常用几种
并加粗体/斜体；③ 文字颜色给常用预设且保留 RGB 自定义）全部落地，详见 §一.0。验证：新增 `tools/HoverRegionProbe`
38 项断言 `RESULT: PASS`；`tools/SettingsRoundTrip` 增加加粗/斜体/宽度滑块/色板的往返断言后仍 `RESULT: PASS`；
`--render-preview` 出 14 张，`10-overlay` 与 `14-info-overlay` 互为证据（前者歌词被糊、信息清晰，后者反过来）；
构建 0 警告 0 错误。

**待真机确认（`dist-150`）**：① 指针在栏上左右移动时，只有指针所在的那一半被糊，另一半立刻恢复清晰；
② 指针停在封面/曲目信息上时，提示文案是「鼠标滚轮上下曲」；③ 拖「曲目信息宽度」滑块时曲目信息跟着变宽、
不被裁掉，设成 0 时回到自适应；④ 加粗/斜体对两行歌词与曲目信息标题/歌手都生效；⑤ 字体下拉只有常用那几款
（仍可手输别的），色块点一下能改文字颜色、手输 `#RRGGBB` 也照样生效。

### 13. 可能的后续优化

| 方向 | 说明 |
|---|---|
| 把特征码读到的歌曲 id 接进取词路径 | 已能读到播放器自己的 id（本机实测 `153784` = 一生中最爱），接上后同名曲不必再依赖队列文件的歌手匹配（`HANDOFF-NETEASE-SYNC.md` §10 第 9 条） |
| 网易云进程内存读 ID | 如果队列反查命中率不够高，可以移植上游 `NetEaseMemoryReader.cs`（需要维护内存偏移，网易云更新后可能失效） |
| 更细粒度的第二行顺序 | 现在是三档预设；AF Media Bar 支持拖拽排序，实现更复杂 |
| 歌词来源各自独立严格度 | 目前所有来源共用同一档严格度；AF Media Bar 支持按来源分别设置 |
| 网页渲染器的分块磨砂 | v1.5.0 已实现（`overlay-visible` / `info-overlay-visible`），但真机走的是原生渲染器；切到 WebView2 时值得单独确认一次 |

### 14. 内存：附加特征码通道不再整段读 `.text`（v1.5.1）—— 自检全绿，等一次真机确认

2026-10-16：用户反馈"后台占用在 130–140 MB 区间"。定位到附加特征码通道那一刻的 +55 MB 私有提交台阶（整段读
25.9 MB 的 `.text`，见 §一.9），已改成 4 MB 缓冲流式扫描。验证：`--diagnose` 20 毫秒采样私有提交峰值
95.2 MB → 43.2 MB、台阶消失、附加仍约 0.5 秒；`tools/SignatureProbe` [2b] 跨块自检 7 组块大小全一致、
`RESULT: PASS`；构建 0 警告 0 错误。

**待用户真机确认**：换上新构建后，播放时后台的私有工作集应比 1.5.0 低约 40–50 MB（不再是 130–140 MB 这一档）。

---

## 四、快速启动命令

```bash
# 构建
cd "E:/PcApp/WorkBuddy/2026-10-14-20-18-19/LyricsBar"
DOTNET_ROOT="$PWD/../.dotnet" ../.dotnet/dotnet.exe build src/LyricsBar/LyricsBar.csproj

# 发布
cd "E:/PcApp/WorkBuddy/2026-10-14-20-18-19/LyricsBar"
rm -rf dist
DOTNET_ROOT="$PWD/../.dotnet" ../.dotnet/dotnet.exe publish src/LyricsBar/LyricsBar.csproj -c Release -r win-x64 --self-contained true -p:PublishSingleFile=true -o dist

# 离屏自检（不用启动界面，输出 14 张 PNG 到 .preview/）
cd "E:/PcApp/WorkBuddy/2026-10-14-20-18-19/LyricsBar"
DOTNET_ROOT="$PWD/../.dotnet" ./dist/LyricsBar.exe --render-preview "E:/PcApp/WorkBuddy/2026-10-14-20-18-19/LyricsBar/.preview"

# 诊断（查看当前播放曲目与取词链路）
cd "E:/PcApp/WorkBuddy/2026-10-14-20-18-19/LyricsBar"
DOTNET_ROOT="$PWD/../.dotnet" ./dist/LyricsBar.exe --diagnose

# 探针（八条，各自 RESULT: PASS 才算通过。SignatureProbe 需要网易云正在播放，否则打 SKIP）
cd "E:/PcApp/WorkBuddy/2026-10-14-20-18-19/LyricsBar"
../.dotnet/dotnet.exe run --project tools/SignatureProbe -c Release      # 原始特征码通道（直接对话播放器）
../.dotnet/dotnet.exe run --project tools/PositionProbe -c Release      # 位置仲裁 13 个形状
../.dotnet/dotnet.exe run --project tools/PositionGuardProbe -c Release # 看门狗 + 顶替上限 + 健全性 27 个形状
../.dotnet/dotnet.exe run --project tools/LineCursorProbe -c Release     # 选行迟滞 + 行级合成擦亮 20 项断言
../.dotnet/dotnet.exe run --project tools/HoverRegionProbe -c Release    # 悬停分区 + 宽度规则 + 字体/颜色清单 38 项断言
../.dotnet/dotnet.exe run --project tools/PureMusicProbe -c Release     # 纯音乐呈现矩阵 + 占位行过滤
../.dotnet/dotnet.exe run --project tools/SettingsRoundTrip -c Release  # 设置窗口控件往返（含 v1.5.0 加粗/斜体/宽度/色板）
../.dotnet/dotnet.exe run --project tools/MatchProbe -c Release         # 网易云同名曲与歌手校验

# 日志位置
%LOCALAPPDATA%\LyricsBar\lyricsbar.log
```

---

## 五、关键约定（改代码前先看）

- **位置层可以动（2026-10-15 修订，2026-10-16 再修订）**：`Classes/Services/NeteasePositionService.cs` + `Classes/Interop/ProcessMemory.cs` 曾被标为"实测通过、不要动"，但真机日志显示这条内存通道一天内扫描失败 28 次、重锁 35 次、位置跳变 84 次（74 次向后跳），网易云上报的 SMTC 时间轴本身也不可信 —— **改之前先读 `HANDOFF-NETEASE-SYNC.md`（专文，含证据、上游对照与验收标准）**。
- **网易云位置现在首选特征码通道（v1.4.8）**：`Classes/Services/NeteaseSignatureChannel.cs` 读的是播放器自己的字段，优先于内存扫描；改这条链路要跑 `tools/SignatureProbe`（需要网易云在播放）+ `PositionProbe` + `PositionGuardProbe`。两条看门狗（`MemoryChannelWatchdog` / `MemoryLockSanityPolicy`）只对扫描通道有效，特征码工作时会跳过——这是刻意的，别"修"回去。
- **仍然不要动**：`Classes/Services/Lyrics/**` 的取词/解析/匹配/繁简转换（改动需谨慎，且要保证既有探针仍然 PASS）。
- 加一个新设置的三步：`AppSettings` 加属性（含默认值 + `Normalize()` + `Clone()`）→ `SettingsWindow.xaml(.cs)` 加控件并在 `LoadFromSettings`/`ApplyFromUi` 读写 → 消费方读 `SettingsManager.Current`。
- 设置窗口里的控件要能被 `tools/SettingsRoundTrip` 驱动到：给它起一个 `x:Name`，并按 `LoadFromSettings` / `ApplyFromUi` 的双向语义接上。改完控件跑一次该探针（它会在结束时还原用户的 `settings.json`）。
- 构建用项目自带的隔离 SDK：`DOTNET_ROOT=$PWD/../.dotnet ../.dotnet/dotnet.exe build src/LyricsBar/LyricsBar.csproj`
