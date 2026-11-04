using LyricsBar.Classes.Utils;

namespace LyricsBar.Classes.Settings;

/// <summary>
/// 帧率档位到具体数值的映射，只此一处。宿主用它设帧定时器，原生渲染器用它设重绘闸门——两边取同一个数，
/// 否则"设置里选了 30 帧、实际画 20 帧"这类不一致没人看得出来。
/// The mapping from a frame-rate level to actual numbers, in one place. The host uses it for the frame timer and the native
/// renderer for its repaint gate, so both read the same value; otherwise "picked 30 fps, actually paints 20" would be an
/// inconsistency nobody could see.
///
/// 固定档位到 60 为止：这条栏是分层窗口，WPF 对分层窗口走软件光栅，每帧都是整窗重画，60 帧已经是标准档的三倍开销。
/// 再往上只剩「最高」一档，它跟随显示器刷新率（165Hz 屏上就是 165 帧），那是留给"就是要最顺"的人的选择，
/// 默认不会落在那里。
/// The fixed levels stop at 60: this bar is a layered window that WPF rasterises in software, so every frame is a full-window
/// repaint and 60 fps already costs three times the standard level. Beyond that there is only the "max" level, which follows
/// the display refresh rate (165 fps on a 165 Hz panel) and exists for people who insist on the smoothest possible motion;
/// nothing defaults to it.
/// </summary>
public static class LyricsFrameRatePolicy
{
    /// <summary>省电档的帧率。/ Frames per second at the eco level.</summary>
    public const int EcoFps = 12;

    /// <summary>标准档的帧率，也是默认值。/ Frames per second at the standard level, which is the default.</summary>
    public const int StandardFps = 20;

    /// <summary>流畅档的帧率。/ Frames per second at the smooth level.</summary>
    public const int SmoothFps = 30;

    /// <summary>高刷档的帧率。/ Frames per second at the high-refresh level.</summary>
    public const int HighRefreshFps = 60;

    /// <summary>
    /// 把档位解成每秒帧数。「最高」档每次都要问一次显示器——刷新率是运行期才知道的，不能写成常量。
    /// Resolves a level into frames per second. The "max" level asks the display every time: the refresh rate is only known at
    /// runtime and cannot be a constant.
    /// </summary>
    /// <param name="level">帧率档位。/ The frame-rate level.</param>
    /// <returns>每秒帧数。/ Frames per second.</returns>
    public static int ResolveFps(LyricsFrameRate level) => level switch
    {
        LyricsFrameRate.Eco => EcoFps,
        LyricsFrameRate.Smooth => SmoothFps,
        LyricsFrameRate.HighRefresh => HighRefreshFps,
        LyricsFrameRate.Max => DisplayRefreshRate.CurrentHz,
        _ => StandardFps
    };

    /// <summary>把档位解成两帧之间应间隔的毫秒数。/ Resolves a level into the milliseconds between two frames.</summary>
    /// <param name="level">帧率档位。/ The frame-rate level.</param>
    /// <returns>间隔毫秒数。/ The interval in milliseconds.</returns>
    public static double ResolveIntervalMs(LyricsFrameRate level) => 1000.0 / ResolveFps(level);

    /// <summary>越界或未定义的值一律收敛到标准档，保证渲染层拿到的一定是可用档位。/ Out-of-range or undefined values fall back to the standard level.</summary>
    /// <param name="level">帧率档位。/ The frame-rate level.</param>
    /// <returns>合法的档位。/ A defined level.</returns>
    public static LyricsFrameRate Normalize(LyricsFrameRate level) =>
        Enum.IsDefined(level) ? level : LyricsFrameRate.Standard;
}
