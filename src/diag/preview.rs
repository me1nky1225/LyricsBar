//! 离屏预览：把歌词渲染器画成一叠 PNG，用来在没有第二块屏、也不方便一直盯着任务栏的情况下核对观感。
//!
//! 用法：`lyricsbar.exe --render-preview [输出目录]`，不传目录就写进 `%TEMP%\lyricsbar-preview`。
//!
//! 换成原生自绘之后，排版、逐字擦亮、水平滚动、换行上滚全部是手写的，改坏了不会有任何编译期信号，
//! 只有人眼看着任务栏才知道。这组图把每种情形各截一张（居中 / 左右分离 / 译文 / 超长行滚动 / 字距 /
//! 截断省略号 / 悬停磨砂 / 换行上滚的三帧）。
//!
//! 与 C# 版的唯一差别：动画不靠 `await Task.Delay` 等真实的定时器，而是用固定步长推进 `Renderer::step`，
//! 所以每张图的时刻是确定的（悬停 260ms、上滚中途 140ms、收尾再 700ms），重跑一次图不会变。

use std::fs;
use std::path::PathBuf;

use crate::log;
use crate::render::color::Color;
use crate::render::{Frame, LyricsStyle, OverlayRegion, Renderer};

/// 预览用的底色，与 C# 版宿主的 `Color.FromRgb(0x20, 0x20, 0x20)` 一致。
const HOST_BACKGROUND: Color = Color::rgb(0x20, 0x20, 0x20);

/// 推进动画的固定步长（毫秒）。缓动只看累计时长，所以步长只影响"跑几圈"，不影响画出来的结果。
const STEP_MS: f64 = 16.0;

/// 找到 `--render-preview` 就跑完并返回 `true`（调用方据此直接退出，不启动界面）。
pub fn try_run(args: &[String]) -> bool {
    let index = match args
        .iter()
        .position(|argument| argument.eq_ignore_ascii_case("--render-preview"))
    {
        Some(index) => index,
        None => return false,
    };

    let directory = match args.get(index + 1) {
        Some(argument) => PathBuf::from(argument),
        None => std::env::temp_dir().join("lyricsbar-preview"),
    };

    if let Err(error) = run(&directory) {
        log::error(
            log::category::PREVIEW,
            format!("离屏预览失败: {error}"),
        );
    }

    true
}

fn run(directory: &PathBuf) -> Result<(), Box<dyn std::error::Error>> {
    fs::create_dir_all(directory)?;

    render_static(
        directory,
        "01-center",
        base_style(),
        700,
        48,
        Some(("In My Head", "Lil Tjay")),
        frame("And girl, I don't know what to call it (Call)", "我不知道该叫它什么", false, 0.5, Some(0.35), 7),
    )?;

    render_static(
        directory,
        "02-split",
        LyricsStyle { text_alignment: "Split".to_string(), ..base_style() },
        700,
        48,
        Some(("In My Head", "Lil Tjay")),
        frame("多少人为生命在努力勇敢的走下去", "我们是不是该知足", false, 0.5, Some(0.35), 7),
    )?;

    render_static(
        directory,
        "03-translation",
        base_style(),
        640,
        48,
        Some(("インドア系ならトラックメイカー", "Yunomi")),
        frame("NEWハウス エレクトロハウス", "my house 是纸房子", true, 0.4, Some(0.6), 7),
    )?;

    render_static(
        directory,
        "04-long-scroll",
        base_style(),
        420,
        48,
        None,
        frame(
            "这是一行特别特别长的歌词用来验证超长行在可视宽度不够时会水平滚动起来",
            "下一句",
            false,
            0.5,
            Some(0.8),
            7,
        ),
    )?;

    render_static(
        directory,
        "05-letter-spacing",
        LyricsStyle { character_spacing_percent: 20.0, ..base_style() },
        700,
        48,
        None,
        frame("字距拉开二十个百分点", "Spaced out", false, 0.5, None, 7),
    )?;

    render_static(
        directory,
        "06-no-cover-left",
        LyricsStyle {
            text_alignment: "Left".to_string(),
            show_cover: false,
            ..base_style()
        },
        600,
        48,
        None,
        frame("靠左对齐，无封面", "left aligned", false, 0.5, Some(0.2), 7),
    )?;

    render_static(
        directory,
        "07-trimmed",
        base_style(),
        300,
        48,
        None,
        frame("这一行太长了放不下所以应该出现省略号而不是换行", "下一句", false, 0.5, None, 7),
    )?;

    // 纯音乐 / 无歌词：可见但两行都空。这一帧是"栏必须留着"的视觉证据——它应该只剩封面，
    // 而不是整条栏淡出。
    render_static(
        directory,
        "08-pure-music",
        LyricsStyle { text_alignment: "Left".to_string(), ..base_style() },
        300,
        48,
        None,
        frame("", "", false, 0.0, None, 7),
    )?;

    render_overlay(directory)?;
    render_roll(directory)?;

    log::info(
        log::category::PREVIEW,
        format!("离屏预览已输出到 {}", directory.display()),
    );
    Ok(())
}

/// 悬停磨砂：淡入本身是 140ms 的动画，所以必须等它走完再截图，否则截到的还是没上雾的那一帧。
fn render_overlay(directory: &PathBuf) -> Result<(), Box<dyn std::error::Error>> {
    let mut scene = Scene::build(base_style(), 700, 48, Some(("In My Head", "Lil Tjay")))?;
    scene.present(
        &frame("And girl, I don't know what to call it (Call)", "我不知道该叫它什么", false, 0.5, Some(0.35), 7),
        false,
    );
    scene.save(directory, "09-overlay-before")?;

    scene.renderer.set_overlay(OverlayRegion::Lyrics);
    scene.advance(260.0);
    scene.save(directory, "10-overlay")?;

    // 指针挪到曲目信息那一块上：这一块被糊掉，歌词恢复清晰。两张图摆在一起就是"只糊指针所在的那一块"的证据。
    scene.renderer.set_overlay(OverlayRegion::Info);
    scene.advance(260.0);
    scene.save(directory, "14-info-overlay")
}

/// 起一次真实的换行上滚，并在中途与收尾各截一帧。
fn render_roll(directory: &PathBuf) -> Result<(), Box<dyn std::error::Error>> {
    let style = LyricsStyle { text_alignment: "Split".to_string(), ..base_style() };
    let mut scene = Scene::build(style, 700, 48, Some(("In My Head", "Lil Tjay")))?;

    scene.present(
        &frame("多少人为生命在努力勇敢的走下去", "我们是不是该知足", false, 0.9, None, 5),
        false,
    );
    scene.save(directory, "11-roll-before")?;

    scene.present(
        &frame("我们是不是该知足", "珍惜一切就算没有拥有", false, 0.1, None, 6),
        true,
    );
    scene.advance(140.0);
    scene.save(directory, "12-roll-mid")?;

    scene.advance(700.0);
    scene.save(directory, "13-roll-after")
}

fn render_static(
    directory: &PathBuf,
    name: &str,
    style: LyricsStyle,
    width: i32,
    height: i32,
    track_info: Option<(&str, &str)>,
    frame: Frame,
) -> Result<(), Box<dyn std::error::Error>> {
    let mut scene = Scene::build(style, width, height, track_info)?;
    scene.present(&frame, false);
    scene.save(directory, name)
}

/// 一块垫了底色的预览宿主：渲染器 + 尺寸。
struct Scene {
    renderer: Renderer,
    width: f64,
    height: f64,
}

impl Scene {
    fn build(
        style: LyricsStyle,
        width: i32,
        height: i32,
        track_info: Option<(&str, &str)>,
    ) -> Result<Self, Box<dyn std::error::Error>> {
        let mut renderer = Renderer::new()?;
        renderer.apply_style(&style);
        if let Some((title, artist)) = track_info {
            renderer.set_track_info(title, artist, 140.0);
        }
        renderer.set_cover("", "A", "hsl(210, 42%, 36%)");

        Ok(Self {
            renderer,
            width: width as f64,
            height: height as f64,
        })
    }

    fn present(&mut self, frame: &Frame, animate_transition: bool) {
        self.renderer.present(frame, animate_transition);
    }

    fn advance(&mut self, total_ms: f64) {
        let mut remaining = total_ms;
        while remaining > 0.0 {
            let step = remaining.min(STEP_MS);
            self.renderer.step(step);
            remaining -= step;
        }
    }

    fn save(&mut self, directory: &PathBuf, name: &str) -> Result<(), Box<dyn std::error::Error>> {
        let output = self.renderer.render(
            self.width,
            self.height,
            1.0,
            None,
            Some(HOST_BACKGROUND),
        )?;

        let path = directory.join(format!("{name}.png"));
        crate::render::png::write_bgra(&path, output.width_px, output.height_px, self.renderer.pixels())?;
        Ok(())
    }
}

/// 与 C# 版 `RenderPreview.Frame` 同源：译文模式下"下一句"那个参数其实是当前行的译文。
fn frame(
    current: &str,
    next: &str,
    translation_mode: bool,
    progress: f64,
    word_scan: Option<f64>,
    line_index: i32,
) -> Frame {
    Frame {
        is_visible: true,
        track_id: "track-1".to_string(),
        current_line_index: line_index,
        current: current.to_string(),
        next: if translation_mode { String::new() } else { next.to_string() },
        current_translation: if translation_mode { next.to_string() } else { String::new() },
        next_translation: String::new(),
        translation_mode,
        line_progress: progress,
        word_scan_progress: word_scan,
        is_playing: true,
    }
}

/// 与 C# 版 `RenderPreview.BaseStyle` 同源（该版没有拉丁 / 中文字体族之分）。
fn base_style() -> LyricsStyle {
    LyricsStyle {
        font_family: "Microsoft YaHei UI".to_string(),
        font_size: 14.0,
        font_weight: 400,
        character_spacing_percent: 0.0,
        line_gap_percent: 0.0,
        text_alignment: "Center".to_string(),
        primary_color: "#FFFFFFFF".to_string(),
        secondary_color: "rgba(255, 255, 255, 0.68)".to_string(),
        translation_color: "rgba(255, 255, 255, 0.68)".to_string(),
        word_scan_base_color: "rgba(255, 255, 255, 0.45)".to_string(),
        word_scan_overlay_color: "#FFFFFFFF".to_string(),
        text_shadow: "0 0 3px rgba(0, 0, 0, 0.85)".to_string(),
        show_cover: true,
        cover_size_dip: 34.0,
        font_italic: false,
        track_info_font_family: String::new(),
        track_info_font_weight: 0,
        track_info_font_italic: false,
        track_info_font_scale_percent: 100.0,
        track_info_color: String::new(),
        track_info_text_shadow: String::new(),
    }
}
