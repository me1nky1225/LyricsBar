# LyricsBar 1.7.1

把歌词贴在 Windows 任务栏上，逐字跟唱。原生 WPF 自绘，单文件免安装。

## 下载

| 包 | 大小 | 适用 |
|---|---|---|
| **完整版** `LyricsBar.exe` | 约 178MB | 推荐。自带 .NET 10 运行时，下载即用 |
| 精简版 `LyricsBar-fx.exe` | 约 30MB | 目标机已装 [.NET 10 桌面运行时](https://dotnet.microsoft.com/download/dotnet/10.0) 时用 |

**完整版网盘地址：** https://1841219280.share.123pan.cn/123pan/kxNRTd-vjQS （提取码 `s8yv`）

> 为什么完整版不在附件里：Gitee 发行版单个附件上限 100MB，自带运行时的单文件包是 178MB，挂不上。
> 附件里只放 30MB 左右的精简版。精简版从 `dist-fx` 出包，构建产物默认也叫 `LyricsBar.exe`，
> **挂附件时改名成 `LyricsBar-fx.exe`**，免得和网盘里的完整版同名。

## 安装

1. 下载 `LyricsBar.exe`，放到任意**可写**目录（如 `D:\Tools\LyricsBar\`）
2. 双击运行。**不会弹出主窗口**：任务栏上出现歌词栏，托盘出现音符图标
3. 放歌即可。托盘图标左键单击 = 打开设置，右键 = 菜单

**升级**：托盘右键「退出」→ 用新 exe 覆盖旧的。设置与日志在 `%LOCALAPPDATA%\LyricsBar\`，不会丢。

**系统要求**：Windows 10 1809+ / Windows 11，x64。默认渲染路径不需要 WebView2。
发布包未签名，Windows 会提示「未知发布者」，选「仍要运行」。

## 本版更新（1.7.1）

- **设置窗口改版**：七张竖排卡片 → 左栏六个分类（显示 / 排版与颜色 / 曲目信息 / 位置与宽度 / 歌词来源 / 高级），
  每页一屏、切换不滚动；开关换成整行滑钮。
- **修：播放时 CPU / 内存偏高**。渲染循环原先按显示器刷新率触发、没有节流（165Hz 屏每秒白画 165 次），
  现在加了 50ms 闸门：播放中 CPU 25–40% → 约 6%，私有工作集 86MB → 约 71MB。
- **增：帧率档位**（高级 → 帧率）：省电 12 / 标准 20 / 流畅 30 / 高刷 60 / 最高（跟随显示器）。
- **改：没在播放时不再每秒重画 20 次**，轮询间隔也跟着状态走；没有播放器时闲置内存约 33MB → 约 6MB。
- **增：曲目信息的文字对比阴影独立成开关**（原先只能跟歌词共用）。
- **修**：打开设置时误写「已切换歌词渲染引擎」状态提示。

详见 [CHANGELOG.md](../../CHANGELOG.md)。

## 已知限制

- 只支持横向任务栏（屏上 / 屏下），竖向任务栏未实现；多显示器只用主显示器任务栏
- 只有简体中文界面
- 播放控制只有上一首 / 下一首 / 播放 / 暂停，没有音量

## 反馈

问题与建议请到 [Issues](https://gitee.com/Weimeng6/lyricsbarrenwulange/issues) 提，附上日志最省事：
托盘右键 →「打开日志」，或 `%LOCALAPPDATA%\LyricsBar\lyricsbar.log`。

---

MIT License · 衍生自 [AF Media Bar](https://github.com/Fervent-Tempo/AF-Media-Bar)（MIT）
