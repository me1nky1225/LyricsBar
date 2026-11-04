using System.Runtime.InteropServices;

namespace LyricsBar.Classes.Utils;

/// <summary>
/// 当前主显示器的刷新率（Hz）。「最高」档按它取帧率——那个档位的意思就是"能画多快就画多快"，
/// 而渲染回调 <c>CompositionTarget.Rendering</c> 本来就跟着刷新率走，写死一个 165 在 60Hz 屏上只会白等。
/// The primary display's current refresh rate in Hz. The "max" frame-rate level resolves to it: that level means "as fast as
/// the compositor goes", and <c>CompositionTarget.Rendering</c> already follows the refresh rate — hard-coding 165 would just
/// waste waits on a 60 Hz panel.
///
/// 取值走 <c>EnumDisplaySettings(ENUM_CURRENT_SETTINGS)</c>，这是与「设置 → 显示 → 高级显示」里那一栏同源的数。
/// 读不到、或拿到 0/1（显卡驱动表示"硬件默认"）时回落 60：宁可保守，也不要让闸门算出个荒唐的间隔。
/// The value comes from <c>EnumDisplaySettings(ENUM_CURRENT_SETTINGS)</c>, the same number shown under
/// Settings → Display → Advanced display. When it cannot be read, or comes back as 0/1 (the driver's "hardware default"),
/// it falls back to 60: better conservative than letting the gate compute an absurd interval.
/// </summary>
public static class DisplayRefreshRate
{
    /// <summary>读不到时的兜底刷新率。/ Fallback refresh rate when the probe fails.</summary>
    public const int FallbackHz = 60;

    // 缓存一次就够：刷新率在一次运行里几乎不会变，而这条查询会出现在每帧都要读的路径上。
    // One probe is enough: the refresh rate practically never changes during a run, and this value sits on a per-frame path.
    private static readonly Lazy<int> _currentHz = new(Probe, isThreadSafe: true);

    /// <summary>当前主显示器的刷新率（Hz），读不到时为 <see cref="FallbackHz"/>。/ The current refresh rate, or the fallback.</summary>
    public static int CurrentHz => _currentHz.Value;

    private static int Probe()
    {
        try
        {
            var mode = new DevMode { Size = (short)Marshal.SizeOf<DevMode>() };
            if (!EnumDisplaySettingsW(null, CurrentSettings, ref mode))
                return FallbackHz;

            var hz = (int)mode.DisplayFrequency;
            // 0 / 1 是驱动报的"硬件默认"，不是真实值；低于 24 的也当异常处理（没有这种刷新率的屏）。
            // 0 and 1 are the driver's "hardware default" rather than a real value, and anything under 24 is nonsense.
            return hz >= 24 ? hz : FallbackHz;
        }
        catch (Exception)
        {
            // 枚举显示设置失败不该影响歌词栏启动，回落即可。
            // A failed display enumeration must not keep the bar from starting; fall back.
            return FallbackHz;
        }
    }

    private const int CurrentSettings = -1;

    [DllImport("user32.dll", CharSet = CharSet.Unicode, EntryPoint = "EnumDisplaySettingsW")]
    private static extern bool EnumDisplaySettingsW(string? deviceName, int modeNum, ref DevMode devMode);

    /// <summary>
    /// DEVMODEW 的显示器那一半。打印机那一半（dmOrientation / dmPaperSize 等）与显示模式共用同一段内存，
    /// 这里按显示器的字段排布，与 Win32 头文件里的 <c>DEVMODE</c> 对齐。
    /// The display half of DEVMODEW. The printer half (dmOrientation, dmPaperSize and friends) shares the same memory; the
    /// layout below follows the display fields, matching <c>DEVMODE</c> from the Win32 headers.
    /// </summary>
    [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
    private struct DevMode
    {
        [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 32)]
        public string DeviceName;

        public ushort SpecVersion;
        public ushort DriverVersion;
        public short Size;
        public short DriverExtra;
        public uint Fields;

        public int PositionX;
        public int PositionY;
        public uint DisplayOrientation;
        public uint DisplayFixedOutput;

        public short Color;
        public short Duplex;
        public short YResolution;
        public short TTOption;
        public short Collate;

        [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 32)]
        public string FormName;

        public ushort LogPixels;
        public uint BitsPerPel;
        public uint PelsWidth;
        public uint PelsHeight;
        public uint DisplayFlags;
        public uint DisplayFrequency;

        public uint IcmMethod;
        public uint IcmIntent;
        public uint MediaType;
        public uint DitherType;
        public uint Reserved1;
        public uint Reserved2;
        public uint PanningWidth;
        public uint PanningHeight;
    }
}
