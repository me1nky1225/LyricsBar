# 开发过程记录（内部文档）

这里的文件是开发过程中给自己看的记录：版本状态、技术改造笔记、历史发版说明。
**面向用户的内容不在这里** —— 用户看 [README](../../README.md)、[用户手册](../../USER-GUIDE.md)、
[更新日志](../../CHANGELOG.md) 就够了。

这些文档会随时过时，也不保证和当前代码完全对齐；需要准确行为时以源码和 `CHANGELOG.md` 为准。

| 文件 | 是什么 |
|---|---|
| [SOFTWARE-STATUS.md](SOFTWARE-STATUS.md) | 维护者视角的状态总览：各子系统实现到哪、验过什么、还剩什么坑 |
| [RENDERER-REWRITE.md](RENDERER-REWRITE.md) | 渲染层从网页引擎改写成原生 WPF 自绘的设计与取舍 |
| [HANDOFF.md](HANDOFF.md) | 交接笔记：工程结构、构建/发布流程、验收入口 |
| [HANDOFF-NETEASE-SYNC.md](HANDOFF-NETEASE-SYNC.md) | 网易云播放位置通道的交接说明（特征码 + 只读内存扫描） |
| [RELEASE-NOTES-1.4.3-to-1.5.1.md](RELEASE-NOTES-1.4.3-to-1.5.1.md) | 1.4.3 → 1.5.1 的发版说明存档 |
| [RELEASE-NOTES-1.5.1-to-1.6.3.md](RELEASE-NOTES-1.5.1-to-1.6.3.md) | 1.5.1 → 1.6.3 的发版说明存档 |
| [GITHUB-RELEASE-v1.5.1.md](GITHUB-RELEASE-v1.5.1.md) | 旧托管平台（GitHub）上的 1.5.1 发行版文案存档 |
| [GITHUB-RELEASE-v1.6.3.md](GITHUB-RELEASE-v1.6.3.md) | 同上，1.6.3 |
| [GITEE-RELEASE-v1.7.1.md](GITEE-RELEASE-v1.7.1.md) | **当前版本的 Gitee 发行版文案**（含下载表与网盘地址占位），创建发行版时整段粘进描述框 |
| [settings-redesign-preview.html](settings-redesign-preview.html) | 设置窗口改版（左栏分类）时的静态 HTML 预览稿 |

`archive/` 下是已被取代、但留着备查的东西：`USER-GUIDE-v1.7.0.md`（上一版用户手册，当前版见根目录
[USER-GUIDE.md](../../USER-GUIDE.md)）与 `settings-preview-1.7.0.png`（改版前的设置窗口截图）。

## 发版检查清单

1. `src/LyricsBar/LyricsBar.csproj` 里的 `<Version>` 与 `CHANGELOG.md` 顶部条目对齐
2. `dotnet publish ... -o dist` 出单文件，`--diagnose` 与 `--render-preview` 各跑一遍
3. 把 `GITEE-RELEASE-vX.Y.Z.md` 粘进 Gitee 的「创建发行版」，**确认网盘地址已替换**
4. 发行版附件挂精简版（约 30MB，**改名 `LyricsBar-fx.exe`**）；完整版（约 178MB）走网盘
5. 更新 `README.md` 顶部的版本徽章

## 不在版本库里的东西

- `.workbuddy-ai/` —— AI 协作过程的记忆文件，已在 `.gitignore` 中排除
- `bin/`、`obj/`、`dist/`、`releases/` —— 构建与发布产物

## 首次上传到 Gitee

用命令行推，**不要用网页的「上传文件」拖整个目录**——网页上传不认 `.gitignore`，
会把 `bin/`、`obj/`、`dist-*/` 一起传上去。

```bash
git remote add gitee https://gitee.com/Weimeng6/lyricsbarrenwulange.git
git add -A
git commit -m "docs: 文档改成面向 Gitee"
git push -u gitee HEAD:master
```

当前分支是 `workbuddy/master-92bdd4a4`，推到 Gitee 后落在默认的 `master` 上。

> 想连历史一起公开就照上面推；不想让旧提交里的 `.workbuddy-ai/` 被翻出来，就做一次「单提交导入」：
>
> ```bash
> git checkout --orphan gitee-import
> git add -A
> git commit -m "LyricsBar 1.7.1"
> git push gitee gitee-import:master
> ```
>
> 之后可以 `git branch -m gitee-import master` 把本地分支名理顺。
