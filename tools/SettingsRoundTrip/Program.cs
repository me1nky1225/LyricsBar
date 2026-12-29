// Settings-window load/save round-trip harness for the v1.4.1 dropdowns.
// Builds the real LyricsBar.Views.SettingsWindow, drives its combo boxes exactly like a user click,
// and checks both in-memory settings and the JSON written to %LOCALAPPDATA%\LyricsBar\settings.json.
// Restores the user's settings file at the end.
using System.IO;
using System.Text.Json;
using System.Text.Json.Nodes;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Input;
using System.Windows.Media;
using LyricsBar.Classes.Services.Lyrics.Presentation;
using LyricsBar.Classes.Settings;
using LyricsBar.Views;

internal static class Program
{
    private static readonly string SettingsPath =
        Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData), "LyricsBar", "settings.json");

    private static int _fail;

    [STAThread]
    private static int Main()
    {
        var backup = Path.Combine(Path.GetTempPath(), "lyricsbar-settings-backup-" + Guid.NewGuid().ToString("N") + ".json");
        var hadFile = File.Exists(SettingsPath);
        if (hadFile) File.Copy(SettingsPath, backup, true);
        Console.WriteLine($"settings: {SettingsPath} (backup {(hadFile ? backup : "<none>")})");

        var app = new Application { ShutdownMode = ShutdownMode.OnExplicitShutdown };
        try
        {
            var w = new SettingsWindow(() => { });
            var match = (ComboBox)w.FindName("MatchStrictnessCombo");
            var second = (ComboBox)w.FindName("SecondaryLineCombo");

            Check("MatchStrictnessCombo item count", match.Items.Count, 3);
            Check("SecondaryLineCombo item count", second.Items.Count, 3);
            Console.WriteLine($"items: match=[{string.Join(" | ", match.Items.Cast<ComboBoxItem>().Select(i => i.Content))}]");
            Console.WriteLine($"items: second=[{string.Join(" | ", second.Items.Cast<ComboBoxItem>().Select(i => i.Content))}]");

            // ---- match strictness: drive the combo, then read memory + disk ----
            SetAndVerify(match, 0, "LyricsMatchStrictness", "Lenient");
            SetAndVerify(match, 2, "LyricsMatchStrictness", "Strict");
            SetAndVerify(match, 1, "LyricsMatchStrictness", "Balanced");

            // ---- frame rate: the four levels map one-to-one onto LyricsFrameRate ----
            var frameRate = (ComboBox)w.FindName("FrameRateCombo");
            Check("FrameRateCombo item count", frameRate.Items.Count, 5);
            SetAndVerifyFrameRate(frameRate, 3, "HighRefresh");
            SetAndVerifyFrameRate(frameRate, 4, "Max");
            SetAndVerifyFrameRate(frameRate, 0, "Eco");
            SetAndVerifyFrameRate(frameRate, 1, "Standard");

            // 「最高」档的显示文本必须带出这台机器的真实刷新率，而不是写死一个数字。
            // The "max" entry's label has to carry this machine's real refresh rate rather than a hard-coded number.
            var maxLabel = ((ComboBoxItem)frameRate.Items[4]).Content as string ?? string.Empty;
            var expectedHz = LyricsBar.Classes.Utils.DisplayRefreshRate.CurrentHz;
            Console.WriteLine($"max label: {maxLabel} (display {expectedHz} Hz)");
            if (!maxLabel.Contains($"{expectedHz} 帧/秒", StringComparison.Ordinal))
                Fail($"max label lacks the display rate: {maxLabel} (expected {expectedHz})");

            // ---- second-line priority: order arrays land in both memory and JSON ----
            SetAndVerifyOrder(second, 2, "NextLine,Translation,Romanization");
            SetAndVerifyOrder(second, 1, "Romanization,Translation,NextLine");
            SetAndVerifyOrder(second, 0, "Translation,Romanization,NextLine");

            // ---- load path: a freshly built window must show what was just saved ----
            w.Close();
            var w2 = new SettingsWindow(() => { });
            var match2 = (ComboBox)w2.FindName("MatchStrictnessCombo");
            var second2 = (ComboBox)w2.FindName("SecondaryLineCombo");
            Check("reload MatchStrictnessCombo.SelectedIndex", match2.SelectedIndex, 1);
            Check("reload SecondaryLineCombo.SelectedIndex", second2.SelectedIndex, 0);
            Check("reload FrameRateCombo.SelectedIndex", ((ComboBox)w2.FindName("FrameRateCombo")).SelectedIndex, 1);
            w2.Close();

            // ---- a non-preset order must fall back to index 0 instead of throwing ----
            var saved = JsonNode.Parse(File.ReadAllText(SettingsPath))!;
            saved["LyricsSecondaryLine"]!["Order"] = new JsonArray("Translation", "NextLine", "Romanization");
            File.WriteAllText(SettingsPath, saved.ToJsonString(new JsonSerializerOptions { WriteIndented = true }));
            var w3 = new SettingsWindow(() => { });
            Check("seeded non-preset order falls back to 0", ((ComboBox)w3.FindName("SecondaryLineCombo")).SelectedIndex, 0);
            Check("seeded non-preset order keeps strictness", ((ComboBox)w3.FindName("MatchStrictnessCombo")).SelectedIndex, 1);
            w3.Close();

            // ---- v1.5.0: 加粗 / 斜体 / 曲目信息宽度 / 预设字体与颜色 ----
            // 这四件事全部是"设置窗口写、宿主读"，所以只验证窗口这一侧能不能真的落盘。
            var w4 = new SettingsWindow(() => { });
            var fontCombo = (ComboBox)w4.FindName("FontFamilyCombo");
            var bold = (CheckBox)w4.FindName("FontBoldCheck");
            var italic = (CheckBox)w4.FindName("FontItalicCheck");
            var width = (Slider)w4.FindName("TrackInfoWidthSlider");
            var swatches = (WrapPanel)w4.FindName("ColorPresetPanel");

            Check("FontFamilyCombo item count", fontCombo.Items.Count, LyricsFontCatalog.Candidates.Count + 1);
            Check("FontFamilyCombo starts with the system label",
                (fontCombo.Items[0] as string) == LyricsFontCatalog.SystemDefaultLabel ? 1 : 0, 1);
            Console.WriteLine($"items: font=[{string.Join(" | ", fontCombo.Items.Cast<string>().Take(4))} …]");
            Check("ColorPresetPanel child count", swatches.Children.Count, LyricsTextColorPalette.Presets.Count);

            Check("bold off by default", bold.IsChecked == false ? 1 : 0, 1);
            bold.IsChecked = true;
            CheckDiskBool("LyricsFontBold", true);
            italic.IsChecked = true;
            CheckDiskBool("LyricsFontItalic", true);

            width.Value = 220;
            CheckDiskNumber("LyricsTrackInfoWidthDip", 220);
            // 滑块下限是 0，而规则只认 0 或 >= 40：停在 10 时必须被夹到 40，而且滑块自己也要被推回 40，
            // 否则标签显示 10、实际生效 40。
            width.Value = 10;
            CheckDiskNumber("LyricsTrackInfoWidthDip", LyricsTrackInfoWidthPolicy.MinimumDip);
            Check("slider snaps back to the floor", (int)Math.Round(width.Value), (int)LyricsTrackInfoWidthPolicy.MinimumDip);
            width.Value = 400;
            CheckDiskNumber("LyricsTrackInfoWidthDip", 400);
            width.Value = 0;
            CheckDiskNumber("LyricsTrackInfoWidthDip", 0);
            Check("zero label reads 自适应", ((TextBlock)w4.FindName("TrackInfoWidthText")).Text, "自适应");

            // 点一下色块：色块自己只做一件事——把 #RRGGBB 写进颜色框，预览与存盘都交给已有的 TextChanged。
            var swatch = (Border)swatches.Children[3];
            var preset = LyricsTextColorPalette.Presets[3];
            swatch.RaiseEvent(new MouseButtonEventArgs(Mouse.PrimaryDevice, 0, MouseButton.Left)
            {
                RoutedEvent = UIElement.MouseLeftButtonDownEvent,
                Source = swatch
            });
            Check("swatch click fills the colour box", ((TextBox)w4.FindName("ColorBox")).Text, preset.Hex);
            CheckDiskString("LyricsTextColor", preset.Hex);

            // 落盘的东西必须能被新窗口读回来。
            w4.Close();
            var w5 = new SettingsWindow(() => { });
            Check("reload FontBoldCheck", ((CheckBox)w5.FindName("FontBoldCheck")).IsChecked == true ? 1 : 0, 1);
            Check("reload FontItalicCheck", ((CheckBox)w5.FindName("FontItalicCheck")).IsChecked == true ? 1 : 0, 1);
            Check("reload TrackInfoWidthSlider", (int)Math.Round(((Slider)w5.FindName("TrackInfoWidthSlider")).Value), 0);
            w5.Close();

            // ---- v1.6.0: 曲目信息的字体 / 字形 / 字号 / 颜色（与歌词那几项完全分开） ----
            // 这几项和歌词的同名设置走的是两套键，所以既要验证"写进去了"，也要验证"没顺带改到歌词那一套"。
            var w6 = new SettingsWindow(() => { });
            var infoFont = (ComboBox)w6.FindName("TrackInfoFontCombo");
            Check("TrackInfoFontCombo item count", infoFont.Items.Count, LyricsFontCatalog.Candidates.Count + 1);
            Check("TrackInfoFontCombo starts with the follow-lyrics label",
                (infoFont.Items[0] as string) == "跟随歌词字体" ? 1 : 0, 1);

            var lyricColorBefore = ((TextBox)w6.FindName("ColorBox")).Text;
            var lyricScaleBefore = (int)Math.Round(((Slider)w6.FindName("FontSizeSlider")).Value);

            infoFont.SelectedIndex = 3;
            CheckDiskString("LyricsTrackInfoFontFamily", (string)infoFont.Items[3]);

            ((CheckBox)w6.FindName("TrackInfoBoldCheck")).IsChecked = true;
            CheckDiskBool("LyricsTrackInfoFontBold", true);
            ((CheckBox)w6.FindName("TrackInfoItalicCheck")).IsChecked = true;
            CheckDiskBool("LyricsTrackInfoFontItalic", true);

            var infoScale = (Slider)w6.FindName("TrackInfoFontScaleSlider");
            infoScale.Value = 120;
            CheckDiskNumber("LyricsTrackInfoFontScalePercent", 120);
            Check("scale label reads 120%", ((TextBlock)w6.FindName("TrackInfoFontScaleText")).Text, "120%");

            ((TextBox)w6.FindName("TrackInfoColorBox")).Text = "#FFE082";
            CheckDiskString("LyricsTrackInfoTextColor", "#FFE082");

            // 歌词那一侧的两项必须原地不动：曲目信息的颜色/字号写盘时不能顺手把歌词的也写一遍。
            Check("lyric colour untouched", ((TextBox)w6.FindName("ColorBox")).Text, lyricColorBefore);
            Check("lyric size untouched", (int)Math.Round(((Slider)w6.FindName("FontSizeSlider")).Value), lyricScaleBefore);
            CheckDiskString("LyricsTextColor", lyricColorBefore);

            w6.Close();
            var w7 = new SettingsWindow(() => { });
            Check("reload TrackInfoFontCombo", ((ComboBox)w7.FindName("TrackInfoFontCombo")).SelectedIndex, 3);
            Check("reload TrackInfoBoldCheck", ((CheckBox)w7.FindName("TrackInfoBoldCheck")).IsChecked == true ? 1 : 0, 1);
            Check("reload TrackInfoItalicCheck", ((CheckBox)w7.FindName("TrackInfoItalicCheck")).IsChecked == true ? 1 : 0, 1);
            Check("reload TrackInfoFontScaleSlider", (int)Math.Round(((Slider)w7.FindName("TrackInfoFontScaleSlider")).Value), 120);
            Check("reload TrackInfoColorBox", ((TextBox)w7.FindName("TrackInfoColorBox")).Text, "#FFE082");
            w7.Close();

            // ---- v1.6.0: 回到"跟随歌词"必须真的清掉独立字体，而不是留着一个值 ----
            var w8 = new SettingsWindow(() => { });
            ((ComboBox)w8.FindName("TrackInfoFontCombo")).SelectedIndex = 0;
            // null 会被 JSON 序列化整个省掉，所以"清掉了"的判据是"这个键不存在或为 null"，而不是空字符串。
            // A null is dropped from the JSON entirely, so "cleared" means "the key is absent or null", not an empty string.
            var cleared = ReadDiskNode("LyricsTrackInfoFontFamily")?.ToJsonString();
            Check("follow-lyrics clears the family", cleared is null || cleared == "null" ? 1 : 0, 1);
            w8.Close();

            // ---- 设置窗口主题（跟随系统 / 浅色 / 深色）：切换即时刷画刷并落盘回读 ----
            var wTheme = new SettingsWindow(() => { });
            ((RadioButton)wTheme.FindName("ThemeDarkRadio")).IsChecked = true;
            Check("SettingsTheme Dark in memory", SettingsManager.Current.SettingsTheme.ToString(), "Dark");
            CheckDiskString("SettingsTheme", "Dark");
            Check("Dark WindowBgBrush", ((SolidColorBrush)wTheme.Resources["WindowBgBrush"]).Color.ToString(), "#FF202020");

            ((RadioButton)wTheme.FindName("ThemeLightRadio")).IsChecked = true;
            Check("SettingsTheme Light in memory", SettingsManager.Current.SettingsTheme.ToString(), "Light");
            CheckDiskString("SettingsTheme", "Light");
            Check("Light WindowBgBrush", ((SolidColorBrush)wTheme.Resources["WindowBgBrush"]).Color.ToString(), "#FFF3F3F3");
            wTheme.Close();

            var wThemeReload = new SettingsWindow(() => { });
            Check("reload ThemeLightRadio", ((RadioButton)wThemeReload.FindName("ThemeLightRadio")).IsChecked == true ? 1 : 0, 1);
            ((RadioButton)wThemeReload.FindName("ThemeSystemRadio")).IsChecked = true;
            CheckDiskString("SettingsTheme", "System");
            wThemeReload.Close();

            // ---- v1.7.0: 开机自启动勾选框直接驱动 HKCU 的登录启动项，不经过 settings.json ----
            // v1.7.0: the autostart checkbox drives the HKCU logon entry directly; settings.json is not involved.
            const string runKeyPath = @"Software\Microsoft\Windows\CurrentVersion\Run";
            using var runKey = Microsoft.Win32.Registry.CurrentUser.OpenSubKey(runKeyPath, writable: true);
            var originalStartup = runKey?.GetValue("LyricsBar") as string;
            Console.WriteLine($"startup: original={(originalStartup ?? "<absent>")}");
            try
            {
                // 起点：没有任何启动项时，勾选框必须是空的（状态以注册表为准，不看设置文件）。
                runKey?.DeleteValue("LyricsBar", throwOnMissingValue: false);
                var w9 = new SettingsWindow(() => { });
                var startup = (CheckBox)w9.FindName("StartWithWindowsCheck");
                Check("startup unchecked when no entry", startup.IsChecked == true ? 1 : 0, 0);

                // 勾上：应当写入带引号的当前 exe 路径，且不落进设置文件。
                startup.IsChecked = true;
                Console.WriteLine(((TextBlock)w9.FindName("StatusText")).Text);
                using var verifyKey = Microsoft.Win32.Registry.CurrentUser.OpenSubKey(runKeyPath);
                var written = verifyKey?.GetValue("LyricsBar") as string;
                Console.WriteLine($"registry after tick: {written ?? "<absent>"}");
                Check("startup entry written", written ?? "<absent>", $"\"{Environment.ProcessPath}\"");
                Check("startup not persisted to settings.json", ReadDiskNode("StartWithWindows") is null ? 1 : 0, 1);

                // 取消：值要被删掉，而不是留空字符串。
                startup.IsChecked = false;
                Check("startup entry removed", runKey?.GetValue("LyricsBar") as string ?? "<absent>", "<absent>");
                w9.Close();

                // 指向旧路径的残留值：勾选框按"未启用"显示（开机时自愈会把路径改回来，窗口打开时已经改过了）。
                runKey?.SetValue("LyricsBar", "\"C:\\Program Files\\Old\\LyricsBar.exe\"");
                var w10 = new SettingsWindow(() => { });
                Check("stale path shows unchecked", ((CheckBox)w10.FindName("StartWithWindowsCheck")).IsChecked == true ? 1 : 0, 0);
                w10.Close();
            }
            finally
            {
                if (originalStartup is null) runKey?.DeleteValue("LyricsBar", throwOnMissingValue: false);
                else runKey?.SetValue("LyricsBar", originalStartup);
                Console.WriteLine($"restored startup entry: {runKey?.GetValue("LyricsBar") as string ?? "<absent>"}");
            }
        }
        catch (Exception ex)
        {
            Console.WriteLine("EXCEPTION: " + ex);
            _fail++;
        }
        finally
        {
            if (hadFile) File.Copy(backup, SettingsPath, true);
            else File.Delete(SettingsPath);
            Console.WriteLine($"restored settings file (hadFile={hadFile})");
        }

        Console.WriteLine(_fail == 0 ? "RESULT: PASS" : $"RESULT: FAIL ({_fail})");
        return _fail == 0 ? 0 : 1;
    }

    private static void SetAndVerify(ComboBox combo, int index, string jsonName, string expected)    {
        combo.SelectedIndex = index;
        var memory = SettingsManager.Current.LyricsMatchStrictness.ToString();
        var disk = ReadDiskField(jsonName);
        Console.WriteLine($"match={index} -> memory={memory} disk={disk}");
        if (memory != expected) Fail($"memory after match={index}: {memory} != {expected}");
        if (disk != expected) Fail($"disk after match={index}: {disk} != {expected}");
    }

    /// <summary>
    /// 帧率下拉：内存里的枚举名与磁盘上的 JSON 值必须同时跟着变。SetAndVerify 写死了检查 LyricsMatchStrictness，
    /// 复用不了，所以这里单开一个。
    /// The frame-rate drop-down: both the enum in memory and the JSON on disk have to follow. SetAndVerify hard-codes a check
    /// on LyricsMatchStrictness and cannot be reused, hence this one.
    /// </summary>
    private static void SetAndVerifyFrameRate(ComboBox combo, int index, string expected)
    {
        combo.SelectedIndex = index;
        var memory = SettingsManager.Current.LyricsFrameRate.ToString();
        var disk = ReadDiskField("LyricsFrameRate");
        Console.WriteLine($"frame={index} -> memory={memory} disk={disk}");
        if (memory != expected) Fail($"memory after frame={index}: {memory} != {expected}");
        if (disk != expected) Fail($"disk after frame={index}: {disk} != {expected}");
    }

    private static void SetAndVerifyOrder(ComboBox combo, int index, string expected)
    {
        combo.SelectedIndex = index;
        var memory = string.Join(",", (SettingsManager.Current.LyricsSecondaryLine.Order ?? []).Select(m => m.ToString()));
        var disk = ReadDiskOrder();
        Console.WriteLine($"second={index} -> memory=[{memory}] disk=[{disk}]");
        if (memory != expected) Fail($"memory order after second={index}: [{memory}] != [{expected}]");
        if (disk != expected) Fail($"disk order after second={index}: [{disk}] != [{expected}]");
    }

    private static string ReadDiskField(string name)
    {
        var node = JsonNode.Parse(File.ReadAllText(SettingsPath))!;
        return node[name]?.GetValue<string>() ?? "<missing>";
    }

    private static string ReadDiskOrder()
    {
        var node = JsonNode.Parse(File.ReadAllText(SettingsPath))!;
        var order = node["LyricsSecondaryLine"]?["Order"];
        return order is JsonArray arr
            ? string.Join(",", arr.Select(v => v?.GetValue<string>() ?? "<null>"))
            : (order is null ? "<missing>" : "null");
    }

    private static void Check(string what, int actual, int expected)
    {
        Console.WriteLine($"{what}: {actual} (expect {expected})");
        if (actual != expected) Fail($"{what}: {actual} != {expected}");
    }

    private static void Check(string what, string actual, string expected)
    {
        Console.WriteLine($"{what}: {actual} (expect {expected})");
        if (actual != expected) Fail($"{what}: {actual} != {expected}");
    }

    /// <summary>控件改一下之后，磁盘上的布尔字段必须已经跟着变。/ A bool must already be on disk after the control changed.</summary>
    private static void CheckDiskBool(string jsonName, bool expected)
    {
        var actual = ReadDiskNode(jsonName);
        var value = actual is JsonValue v && v.TryGetValue<bool>(out var b) ? b : (bool?)null;
        Console.WriteLine($"{jsonName} -> disk={actual?.ToJsonString() ?? "<missing>"} (expect {expected})");
        if (value != expected) Fail($"{jsonName}: {actual?.ToJsonString() ?? "<missing>"} != {expected}");
    }

    /// <summary>磁盘上的数值字段必须等于期望值（允许 1e-6 误差，JSON 里可能是整数或小数）。/ A numeric setting on disk must match, within 1e-6.</summary>
    private static void CheckDiskNumber(string jsonName, double expected)
    {
        var actual = ReadDiskNode(jsonName);
        var value = actual is JsonValue v && v.TryGetValue<double>(out var d) ? d : (double?)null;
        Console.WriteLine($"{jsonName} -> disk={actual?.ToJsonString() ?? "<missing>"} (expect {expected})");
        if (value is null || Math.Abs(value.Value - expected) > 1e-6)
            Fail($"{jsonName}: {actual?.ToJsonString() ?? "<missing>"} != {expected}");
    }

    /// <summary>磁盘上的字符串字段必须等于期望值。/ A string setting on disk must match exactly.</summary>
    private static void CheckDiskString(string jsonName, string expected)
    {
        var actual = ReadDiskNode(jsonName);
        var value = actual is JsonValue v && v.TryGetValue<string>(out var s) ? s : null;
        Console.WriteLine($"{jsonName} -> disk={actual?.ToJsonString() ?? "<missing>"} (expect {expected})");
        if (!string.Equals(value, expected, StringComparison.Ordinal))
            Fail($"{jsonName}: {actual?.ToJsonString() ?? "<missing>"} != {expected}");
    }

    private static JsonNode? ReadDiskNode(string name) => JsonNode.Parse(File.ReadAllText(SettingsPath))?[name];

    private static void Fail(string message)
    {
        Console.WriteLine("  FAIL: " + message);
        _fail++;
    }
}
