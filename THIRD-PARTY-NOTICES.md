# 第三方依赖与许可说明（THIRD-PARTY-NOTICES）

本 Rust 重写版（`rust` 分支）基于 MIT 许可，按行为契约独立重写，**未引入任何 GPL-3.0 源码（例如 C# 版曾引用的 `LruCache.cs`）、WebView2、浏览器内核或外部动态链接库**。

## Cargo 直接依赖

以下版本来自 [`Cargo.toml`](Cargo.toml) 与 [`Cargo.lock`](Cargo.lock)：

| Crate | 版本（lock） | 许可证 | 用途 |
|---|---|---|---|
| `windows` | `0.61.3` | MIT OR Apache-2.0 | Win32 窗口、Direct2D/DirectWrite、WIC、WinHTTP、BCrypt、注册表、只读进程内存、WinRT SMTC |
| `windows-numerics` | `0.2.0` | MIT OR Apache-2.0 | Direct2D `Matrix3x2` / `Vector2` 数值类型 |
| `serde` | `1.0.230` | MIT OR Apache-2.0 | `AppSettings` 与接口响应反序列化/序列化 |
| `serde_json` | `1.0.157` | MIT OR Apache-2.0 | JSON 解析与保留 `null`/枚举名的设置持久化 |
| `once_cell` | `1.21.4` | MIT OR Apache-2.0 | 线程安全的全局设置、日志器与上下文单例 |
| `pollster` | `0.4.0` | Apache-2.0 OR MIT | 阻塞等待 WinRT `IAsyncOperation` |

> 传递依赖同样仅包含 Rust 官方 `windows-*`（`windows-core`、`windows-future`、`windows-link` 等）、`serde_*`、`itoa`、`memchr`、`zmij`、`proc-macro2`/`quote`/`syn`/`unicode-ident`，全部为 MIT / Apache-2.0 双许可。

## 参考实现与开源渊源

- 设计与行为参考自[本仓库的 C# 版](https://github.com/me1nky1225/LyricsBar/tree/main/src/LyricsBar)，其核心原生渲染与位置通道衍生自 [AF Media Bar](https://github.com/Fervent-Tempo/AF-Media-Bar)（MIT License）。
- 本 Rust 版本所有 LRU 缓存（`lyrics/cache.rs`、`lyrics/convert.rs`）、zlib/DEFLATE 解压（`net/inflate.rs`）、大整数无填充 RSA（`net/crypto.rs`）、五源取词器与原生渲染器均为本项目独立重写，不存在 C# 版遗留的 GPL 文件污染。

## 歌词内容声明

运行期通过网易云音乐、QQ 音乐、酷狗音乐、汽水音乐及 LRCLIB 检索到的歌词与封面内容版权归各原始版权方与音乐平台所有；本程序仅用于实时检索展示，不打包、不持久化、不再分发歌词内容。
