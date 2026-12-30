# LyricsBar Rust 重写版与 C# 1.7.0 差异说明（DIFFERENCES）

## 1. 主动精简与架构移除项

1. **彻底移除 WebView2 渲染路径**
   - 删去 WebView2 运行时检查、`msedgewebview2` 子进程宿主、`Web/Lyrics/**` 前端页面。
   - **设置字段影响**：读写 `settings.json` 时保留与 C# 版兼容的其余全部字段（枚举以名称序列化，保留 `null`），并按交接契约在读取时忽略、写回时移除以下 4 个 WebView2 字段：
     - `LyricsRendererEngine`
     - `DisableWebView2Gpu`
     - `WebView2CompatibilityMode`
     - `WebView2RendererTier`
   - 原生 Win32 设置窗（[`src/win/settings_window.rs`](src/win/settings_window.rs)）移除了渲染引擎切换与 GPU/兼容降级开关。

2. **依赖零第三方网络/解压/繁简库**
   - **HTTP**：以 Windows 原生 `WinHTTP`（[`src/net/http.rs`](src/net/http.rs)）替代 `ureq`/`.NET HttpClient`，自动支持系统代理与 TLS，避免把 `rustls` 或额外加密栈编进二进制。
   - **密码与压缩**：使用 Windows `BCrypt`（AES/MD5/Random）+ 纯 Rust 无填充 RSA 与 3DES-ECB + 纯 Rust zlib/DEFLATE 解压器（[`src/net/crypto.rs`](src/net/crypto.rs)、[`src/net/inflate.rs`](src/net/inflate.rs)）。
   - **中文简繁转换**：以 Windows 原生 `LCMapStringEx`（[`src/lyrics/convert.rs`](src/lyrics/convert.rs)）配合 256 条 LRU 缓存替代外部 OpenCC 词典，零词典常驻内存。

## 2. 渲染与解析细节差异

1. **纯文本无时间轴歌词（`Unsynced`）适配**
   - C# 版对 `RawFormat::Unsynced` 仅标记同步类型，Rust 版在 [`src/lyrics/parse.rs`](src/lyrics/parse.rs) 中同时按非空行顺序补齐基准行以便纯文本歌词亦可呈现在首行/双行。
2. **分层窗口文字光栅化与模糊近似**
   - 分层窗口（`UpdateLayeredWindow`）下采用 Direct2D 灰度抗锯齿而非 WPF ClearType，字形笔触观感重约 3%；文字阴影与悬停磨砂遮罩以 CPU 三遍可分离盒式模糊实现。
   - `--render-preview` 中的 `12-roll-mid` 按 C# 源码常量 140ms 推进（实机 C# 因帧间隔闸门约推进 128ms）。
3. **QQ 音乐匿名搜索回落**
   - 当 `u.y.qq.com/cgi-bin/musicu.fcg`（`DoSearchForQQMusicDesktop`）因匿名访问返回空列表或登录码 `2001` 时，[`src/lyrics/qq.rs`](src/lyrics/qq.rs) 自动回落至 `smartbox_new.fcg` 搜索候选并照常通过 QRC 解密/jsonp 接口取词。
4. **设置窗界面形态**
   - 从 WPF 卡片页改写为纯 Win32 原生控件 6 分类分页窗口（不引入任何 GUI 框架），涵盖全部保留的显示、排版颜色、曲目信息、宽度位置、歌词源与帧率/自启动设置，改动即时生效并原子落盘。
