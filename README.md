# LyricsBar（Rust / Win32 + Direct2D 原生版）

对应 C# **1.7.0**（及 1.7.1 帧率档位）的任务栏歌词工具 Rust 原生重写版：纯 Win32 + Direct2D/DirectWrite + WIC + WinRT SMTC，零 WebView2、零 .NET 运行时，静态链接 MSVC CRT 单文件可执行程序。

当前预览版 **1.8.0-beta.1**。验收报告和进度记录来自早期构建。切换前请备份设置，参阅 [配置差异](DIFFERENCES.md)。

本分支独立维护 Rust 版，直接在仓库根目录运行下方命令。C# / WPF 版请切换到 [main 分支](https://github.com/me1nky1225/LyricsBar/tree/main)。

## 环境要求与构建

- **平台**：Windows 10 1809+ / Windows 11（`x86_64-pc-windows-msvc`）
- **工具链**：Rust（edition 2021）+ Visual Studio Build Tools (x64 MSVC)
- 仓库 [`.cargo/config.toml`](.cargo/config.toml) 已固定启用 `-C target-feature=+crt-static`，发布产物不依赖外部 `vcruntime*.dll`。

```powershell
# 在 Developer PowerShell for VS / vcvars64 环境运行
cargo test
cargo build --release
```

发布可执行文件位于 `target/release/lyricsbar.exe`。

## 运行与命令行参数

| 命令 | 行为 |
|---|---|
| `lyricsbar.exe` | 正常启动，停靠到主显示器横向任务栏并创建托盘图标 |
| `lyricsbar.exe --no-dock` | 不停靠到任务栏，以 900×64 顶层窗口运行 |
| `lyricsbar.exe --diagnose [曲名] [歌手]` | 在单实例检查前执行环境/任务栏/SMTC/网易云通道/取词/呈现自检并写日志（默认 `晴天` `周杰伦`） |
| `lyricsbar.exe --render-preview [输出目录]` | 离屏渲染 14 张对拍预览 PNG 到指定目录（默认 `%TEMP%\lyricsbar-preview`）后退出 |

## 文件与注册表位置

- 配置文件：`%LOCALAPPDATA%\LyricsBar\settings.json`（原子写盘、枚举按名称序列化、保留 `null`）
- 日志文件：`%LOCALAPPDATA%\LyricsBar\lyricsbar.log`（超过 1 MB 自动清空重置）
- 登录自启动：`HKCU\Software\Microsoft\Windows\CurrentVersion\Run` 下的 `LyricsBar` 键值（启动时自愈旧路径）
- 单实例互斥体：`Local\LyricsBar.SingleInstance`

## 环境变量

- `LYRICSBAR_TRIM=0`：禁用闲置 1 分钟后的 `EmptyWorkingSet` 物理工作集裁剪（用于内存对照评测）。

## 已知限制

1. **仅支持主显示器横向任务栏**（与 C# 基线一致，竖向任务栏暂不支持）。
2. **仅简体中文界面**。
3. **字距百分比 > 0 时按字逐个排布**（DirectWrite 原生布局不支持 CSS `letter-spacing`），拉丁字母间距观感可能与浏览器略有差异。
4. **分层窗口文本渲染**：在 `UpdateLayeredWindow` 分层窗口上采用 Direct2D 灰度抗锯齿而非 ClearType（字形观感略重约 3%）；阴影与悬停磨砂模糊由 3 遍盒式模糊 CPU 实现。
5. **只读网易云通道**：严禁对 `cloudmusic.exe` 注入、写入或提权，仅使用 `PROCESS_QUERY_INFORMATION | PROCESS_VM_READ`；无权限时自动退回本地计时。
6. **平台接口可用性**：汽水音乐桌面搜索接口在部分无设备激活/签名环境下可能返回空；QQ 音乐桌面搜索匿名触发登录门槛（`code=2001`）时自动回落至 `smartbox_new.fcg`。
