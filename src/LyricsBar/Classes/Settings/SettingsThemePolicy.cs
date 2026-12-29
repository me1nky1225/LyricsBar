using System.Windows;
using System.Windows.Interop;
using System.Windows.Media;
using LyricsBar.Classes.Interop;
using Microsoft.Win32;

namespace LyricsBar.Classes.Settings;

/// <summary>
/// 设置窗口的 Windows OS 深浅色主题解析与 DWM 标题栏同步。
/// Resolves Light/Dark theme tokens (including following Windows Personalize settings) and updates DWM title-bar attributes.
/// </summary>
internal static class SettingsThemePolicy
{
    private const string PersonalizeKey = @"HKEY_CURRENT_USER\Software\Microsoft\Windows\CurrentVersion\Themes\Personalize";
    private const string AppsUseLightThemeValue = "AppsUseLightTheme";

    /// <summary>读取当前 Windows 应用主题是否为深色；读不到注册表时回落为浅色。/ Returns true when Windows apps use dark mode.</summary>
    internal static bool IsSystemDarkMode()
    {
        try
        {
            var value = Registry.GetValue(PersonalizeKey, AppsUseLightThemeValue, 1);
            return value is int intValue && intValue == 0;
        }
        catch
        {
            return false;
        }
    }

    /// <summary>根据主题模式解析当前是否应使用深色界面。/ Resolves whether dark mode should be active for a given mode.</summary>
    internal static bool ResolveIsDark(SettingsThemeMode mode) => mode switch
    {
        SettingsThemeMode.Light => false,
        SettingsThemeMode.Dark => true,
        _ => IsSystemDarkMode()
    };

    /// <summary>把浅色或深色 Win11 语义画刷写入窗口资源字典（DynamicResource 即时刷新）。/ Applies Light or Dark Fluent tokens to a resource dictionary.</summary>
    internal static void ApplyThemeResources(ResourceDictionary resources, bool isDark)
    {
        ArgumentNullException.ThrowIfNull(resources);

        if (isDark)
        {
            // Windows 11 Settings Dark Palette
            SetBrush(resources, "WindowBgBrush", 0x20, 0x20, 0x20);
            SetBrush(resources, "SidebarBgBrush", 0x20, 0x20, 0x20);
            SetBrush(resources, "SidebarBorderBrush", 0x2E, 0x2E, 0x2E);
            SetBrush(resources, "FooterBgBrush", 0x1C, 0x1C, 0x1C);

            SetBrush(resources, "SurfaceCardBrush", 0x2B, 0x2B, 0x2B);
            SetBrush(resources, "SurfaceCardHoverBrush", 0x32, 0x32, 0x32);
            SetBrush(resources, "SurfaceCardSecondaryBrush", 0x24, 0x24, 0x24);
            SetBrush(resources, "SurfaceStrokeBrush", 0x3A, 0x3A, 0x3D);
            SetBrush(resources, "DividerBrush", 0x37, 0x37, 0x3B);

            SetBrush(resources, "ControlFillBrush", 0x35, 0x35, 0x38);
            SetBrush(resources, "ControlFillHoverBrush", 0x3E, 0x3E, 0x42);
            SetBrush(resources, "ControlFillPressedBrush", 0x2D, 0x2D, 0x30);
            SetBrush(resources, "ControlFillDisabledBrush", 0x28, 0x28, 0x2B);
            SetBrush(resources, "ControlStrokeBrush", 0x48, 0x48, 0x4D);
            SetBrush(resources, "ControlStrokeHoverBrush", 0x58, 0x58, 0x5E);

            SetBrush(resources, "SubtleFillHoverBrush", 0x2E, 0x2E, 0x32);
            SetBrush(resources, "SubtleFillSelectedBrush", 0x30, 0x30, 0x35);
            SetBrush(resources, "SubtleFillPressedBrush", 0x29, 0x29, 0x2D);

            SetBrush(resources, "AccentBrush", 0x60, 0xCD, 0xFF);
            SetBrush(resources, "AccentHoverBrush", 0x74, 0xD4, 0xFF);
            SetBrush(resources, "AccentTextOnFillBrush", 0x00, 0x00, 0x00);

            SetBrush(resources, "TextPrimaryBrush", 0xF5, 0xF5, 0xF7);
            SetBrush(resources, "TextSecondaryBrush", 0xB8, 0xB8, 0xC0);
            SetBrush(resources, "TextTertiaryBrush", 0x8F, 0x90, 0x98);
            SetBrush(resources, "TextDisabledBrush", 0x6C, 0x6D, 0x74);

            SetBrush(resources, "CheckRingFillBrush", 0x2C, 0x2C, 0x2F);
            SetBrush(resources, "CheckRingStrokeBrush", 0x98, 0x98, 0xA0);
            SetBrush(resources, "CheckRingHoverStrokeBrush", 0xC2, 0xC2, 0xCA);

            SetBrush(resources, "SwitchTrackOffBrush", 0x2B, 0x2B, 0x2B);
            SetBrush(resources, "SwitchBorderOffBrush", 0x9A, 0x9A, 0xA2);
            SetBrush(resources, "SwitchBorderOffHoverBrush", 0xC0, 0xC0, 0xC8);
            SetBrush(resources, "SwitchThumbOffBrush", 0xCE, 0xCE, 0xD4);
            SetBrush(resources, "SwitchThumbOnBrush", 0x00, 0x00, 0x00);

            SetBrush(resources, "SliderTrackBrush", 0x54, 0x54, 0x5A);
            SetBrush(resources, "SliderThumbOuterBrush", 0x45, 0x45, 0x49);
            SetBrush(resources, "SliderThumbBorderBrush", 0x60, 0x60, 0x66);

            SetBrush(resources, "PopupBgBrush", 0x2C, 0x2C, 0x2F);
            SetBrush(resources, "PopupBorderBrush", 0x46, 0x46, 0x4C);
            SetBrush(resources, "ComboItemHoverBrush", 0x38, 0x38, 0x3D);
            SetBrush(resources, "ComboItemSelectedBrush", 0x40, 0x40, 0x46);

            SetBrush(resources, "ScrollThumbBrush", 0x64, 0x64, 0x6B);
            SetBrush(resources, "ScrollThumbHoverBrush", 0x82, 0x82, 0x8A);

            SetBrush(resources, "TooltipBgBrush", 0x2C, 0x2C, 0x2F);
            SetBrush(resources, "TooltipBorderBrush", 0x48, 0x48, 0x4E);
            SetBrush(resources, "SwatchBorderBrush", 0x6A, 0x6A, 0x72);
            SetBrush(resources, "DependencyAccentLineBrush", 0x4C, 0x4C, 0x52);
        }
        else
        {
            // Windows 11 Settings Light Palette
            SetBrush(resources, "WindowBgBrush", 0xF3, 0xF3, 0xF3);
            SetBrush(resources, "SidebarBgBrush", 0xF3, 0xF3, 0xF3);
            SetBrush(resources, "SidebarBorderBrush", 0xE5, 0xE5, 0xE8);
            SetBrush(resources, "FooterBgBrush", 0xEE, 0xEE, 0xF0);

            SetBrush(resources, "SurfaceCardBrush", 0xFF, 0xFF, 0xFF);
            SetBrush(resources, "SurfaceCardHoverBrush", 0xFA, 0xFA, 0xFB);
            SetBrush(resources, "SurfaceCardSecondaryBrush", 0xF9, 0xF9, 0xFA);
            SetBrush(resources, "SurfaceStrokeBrush", 0xE5, 0xE5, 0xE9);
            SetBrush(resources, "DividerBrush", 0xED, 0xED, 0xF0);

            SetBrush(resources, "ControlFillBrush", 0xFF, 0xFF, 0xFF);
            SetBrush(resources, "ControlFillHoverBrush", 0xF8, 0xF8, 0xFA);
            SetBrush(resources, "ControlFillPressedBrush", 0xF0, 0xF0, 0xF3);
            SetBrush(resources, "ControlFillDisabledBrush", 0xF4, 0xF4, 0xF6);
            SetBrush(resources, "ControlStrokeBrush", 0xD8, 0xD8, 0xDE);
            SetBrush(resources, "ControlStrokeHoverBrush", 0xBD, 0xBD, 0xC6);

            SetBrush(resources, "SubtleFillHoverBrush", 0xE9, 0xE9, 0xED);
            SetBrush(resources, "SubtleFillSelectedBrush", 0xE4, 0xE4, 0xE9);
            SetBrush(resources, "SubtleFillPressedBrush", 0xDF, 0xDF, 0xE5);

            SetBrush(resources, "AccentBrush", 0x00, 0x67, 0xC0);
            SetBrush(resources, "AccentHoverBrush", 0x16, 0x74, 0xC7);
            SetBrush(resources, "AccentTextOnFillBrush", 0xFF, 0xFF, 0xFF);

            SetBrush(resources, "TextPrimaryBrush", 0x1A, 0x1A, 0x1C);
            SetBrush(resources, "TextSecondaryBrush", 0x5D, 0x5E, 0x66);
            SetBrush(resources, "TextTertiaryBrush", 0x76, 0x77, 0x7F);
            SetBrush(resources, "TextDisabledBrush", 0x9A, 0x9A, 0xA2);

            SetBrush(resources, "CheckRingFillBrush", 0xFF, 0xFF, 0xFF);
            SetBrush(resources, "CheckRingStrokeBrush", 0x73, 0x73, 0x79);
            SetBrush(resources, "CheckRingHoverStrokeBrush", 0x52, 0x52, 0x58);

            SetBrush(resources, "SwitchTrackOffBrush", 0xF9, 0xF9, 0xFA);
            SetBrush(resources, "SwitchBorderOffBrush", 0x86, 0x86, 0x8D);
            SetBrush(resources, "SwitchBorderOffHoverBrush", 0x5E, 0x5E, 0x65);
            SetBrush(resources, "SwitchThumbOffBrush", 0x5F, 0x60, 0x66);
            SetBrush(resources, "SwitchThumbOnBrush", 0xFF, 0xFF, 0xFF);

            SetBrush(resources, "SliderTrackBrush", 0xCE, 0xCE, 0xD4);
            SetBrush(resources, "SliderThumbOuterBrush", 0xFF, 0xFF, 0xFF);
            SetBrush(resources, "SliderThumbBorderBrush", 0xC4, 0xC4, 0xCC);

            SetBrush(resources, "PopupBgBrush", 0xFF, 0xFF, 0xFF);
            SetBrush(resources, "PopupBorderBrush", 0xDC, 0xDC, 0xE2);
            SetBrush(resources, "ComboItemHoverBrush", 0xF2, 0xF2, 0xF6);
            SetBrush(resources, "ComboItemSelectedBrush", 0xE8, 0xE8, 0xEE);

            SetBrush(resources, "ScrollThumbBrush", 0xB8, 0xB8, 0xC0);
            SetBrush(resources, "ScrollThumbHoverBrush", 0x94, 0x94, 0x9D);

            SetBrush(resources, "TooltipBgBrush", 0xFF, 0xFF, 0xFF);
            SetBrush(resources, "TooltipBorderBrush", 0xDC, 0xDC, 0xE2);
            SetBrush(resources, "SwatchBorderBrush", 0x96, 0x96, 0x9E);
            SetBrush(resources, "DependencyAccentLineBrush", 0xD6, 0xD6, 0xDD);
        }
    }

    /// <summary>
    /// 同步原生窗口标题栏的深浅色外观与标题栏背景色（Win11 22H2+ 下与窗口底色无缝融合，Win10 回落为深色/浅色标题栏）。
    /// Syncs the native title-bar dark mode and caption colour on Windows 11 (22H2+), falling back gracefully on older builds.
    /// </summary>
    internal static void ApplyWindowFrameTheme(Window window, bool isDark)
    {
        ArgumentNullException.ThrowIfNull(window);

        var hwnd = new WindowInteropHelper(window).Handle;
        if (hwnd == IntPtr.Zero)
            return;

        var useDark = isDark ? 1 : 0;
        if (NativeMethods.DwmSetWindowAttribute(
                hwnd,
                NativeMethods.DWMWA_USE_IMMERSIVE_DARK_MODE,
                ref useDark,
                sizeof(int)) != 0)
        {
            _ = NativeMethods.DwmSetWindowAttribute(
                hwnd,
                NativeMethods.DWMWA_USE_IMMERSIVE_DARK_MODE_BEFORE_20H1,
                ref useDark,
                sizeof(int));
        }

        // COLORREF 格式为 0x00BBGGRR；#202020 与 #F3F3F3 均为灰度，字节序相同。
        var captionColor = isDark ? 0x00202020 : 0x00F3F3F3;
        _ = NativeMethods.DwmSetWindowAttribute(
            hwnd,
            NativeMethods.DWMWA_CAPTION_COLOR,
            ref captionColor,
            sizeof(int));
    }

    private static void SetBrush(ResourceDictionary resources, string key, byte r, byte g, byte b)
    {
        var brush = new SolidColorBrush(Color.FromRgb(r, g, b));
        brush.Freeze();
        resources[key] = brush;
    }
}
