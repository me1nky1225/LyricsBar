using LyricsBar.Classes.Services;
using LyricsBar.Classes.Settings;

// Never load the user's settings or modify the Windows Run key.
var folder = Directory.CreateTempSubdirectory("LyricsBar safety ");
var path = Path.Combine(folder.FullName, "settings.json");
var backup = path + ".bak";
int checks = 0;
void Check(bool condition, string label)
{
    if (!condition) throw new InvalidOperationException(label);
    Console.WriteLine($"[ok] {label}");
    checks++;
}

AppSettings Load() => SettingsFile.Load(path, Console.WriteLine);
void Save(double size) => SettingsFile.Save(path, new AppSettings
{
    LyricsFontSize = size,
    SettingsTheme = SettingsThemeMode.Dark,
    LyricsSource = new LyricsSourceSettings([])
});

try
{
    var defaults = new AppSettings().Normalize();
    Check(Load().LyricsFontSize == defaults.LyricsFontSize && !File.Exists(path), "首次读取不写文件");
    File.WriteAllText(path, """{"LyricsFontSize":17}""");
    Check(Load().LyricsFontSize == 17 && Load().SettingsTheme == SettingsThemeMode.System, "旧配置补默认值");
    Save(21);
    Check(Load().LyricsFontSize == 21 && SettingsFile.Load(backup, Console.WriteLine).LyricsFontSize == 17,
        "替换时备份旧配置");
    Save(25);
    Check(Load().LyricsFontSize == 25, "连续保存");
    File.WriteAllText(path, "{");
    var recovered = Load();
    Check(recovered.LyricsFontSize == 21 && recovered.SettingsTheme == SettingsThemeMode.Dark &&
        recovered.LyricsSource.EnabledSourceIds is { Count: 0 }, "截断后恢复主题、字号及禁用全部歌词源");
    Save(27);
    Check(Load().LyricsFontSize == 27 && SettingsFile.Load(backup, Console.WriteLine).LyricsFontSize == 21,
        "恢复后首次保存不污染备份");
    bool blocked = false;
    using (File.Open(path, FileMode.Open, FileAccess.Read, FileShare.None))
    {
        try { Save(28); }
        catch (IOException) { blocked = true; }
    }
    Check(blocked && Load().LyricsFontSize == 27 && !folder.EnumerateFiles("*.tmp").Any(),
        "占用时原文件不变，清理临时文件");
    File.WriteAllText(path, "null");
    Check(Load().LyricsFontSize == 21, "空对象回退备份");
    File.WriteAllText(backup, "bad");
    Check(Load().LyricsFontSize == defaults.LyricsFontSize, "两份都损坏则使用默认设置");
    File.Delete(path);
    Save(20);
    Check(Load().LyricsFontSize == 20, "新建配置");

    string exe = Path.Combine(folder.FullName, "旧版本.exe");
    string old = $"\"{exe}\"";
    string current = $"\"{Path.Combine(folder.FullName, "LyricsBar.exe")}\"";
    bool Repair(string value) => StartupRegistrationService.NeedsRepair(value, current);
    Check(!Repair("") && !Repair(" " + current.ToUpperInvariant() + " "), "不创建未启用的启动项，不改当前路径");
    Check(!Repair(old + " --no-dock") && !Repair("\"other.exe\"") && !Repair(exe), "保留自定义和相对路径命令");
    Check(!StartupRegistrationService.NeedsRepair(old, current + " \"app.dll\""), "调试宿主不接管启动项");
    Check(Repair(old), "可修复已移动的带空格、中文路径");
    File.WriteAllBytes(exe, []);
    Check(!Repair(old), "保留另一份存在的 exe");
    Console.WriteLine($"RESULT: PASS（{checks} 项断言）");
}
finally
{
    folder.Delete(recursive: true);
}
