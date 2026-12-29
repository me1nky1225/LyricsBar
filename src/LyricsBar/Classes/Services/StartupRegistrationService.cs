using System;
using System.IO;
using Microsoft.Win32;
using LyricsBar.Classes.Utils;

namespace LyricsBar.Classes.Services;

/// <summary>
/// 当前用户的登录启动项（HKCU\Software\Microsoft\Windows\CurrentVersion\Run）。只写一个值，不需要管理员权限。
/// </summary>
/// <remarks>
/// The current user's logon startup entry (HKCU\…\Run); one value, no administrator rights required.
/// 启动项里存的是绝对路径，而歌词栏是绿色单文件，用户随时可能把它挪到别处。所以除了"写/删"，
/// 还有一个"自愈"入口：启动时发现值还在、但指向的路径不是当前 exe，就顺手改成当前路径。
/// The entry stores an absolute path and the bar is a portable single file that users move around, so besides
/// write/delete there is a self-heal entry point: on startup, if the value exists but points somewhere else, rewrite it.
/// </remarks>
internal static class StartupRegistrationService
{
    private const string RunKeyPath = @"Software\Microsoft\Windows\CurrentVersion\Run";
    private const string ValueName = "LyricsBar";

    /// <summary>
    /// 启动项应当写入的命令行；取不到当前程序路径时返回 null。
    /// The command line to register; null when the current program path cannot be determined.
    /// </summary>
    public static string? ResolveLaunchCommand()
    {
        var processPath = Environment.ProcessPath;
        if (string.IsNullOrEmpty(processPath))
            return null;

        // 单文件发布会把依赖塞进同一个 exe，此时进程路径就是该 exe，直接带引号引过去即可（路径里可能有空格）。
        // A single-file publish puts everything in one exe, so the process path is that exe; quote it because the path may
        // contain spaces.
        if (!string.Equals(Path.GetFileName(processPath), "dotnet.exe", StringComparison.OrdinalIgnoreCase))
            return $"\"{processPath}\"";

        // `dotnet run` / 调试时进程是 dotnet.exe：启动项要带上 dll，否则开机只会起一个空 host。
        // dll 路径用基目录拼，而不是 Assembly.Location——单文件发布下后者恒为空，会触发 IL3000 分析器警告。
        // Under `dotnet run` / debugging the process is dotnet.exe, so the entry needs the dll or logon would start an empty
        // host. The dll path comes from the base directory rather than Assembly.Location, which is always empty for a
        // single-file build and trips the IL3000 analyzer.
        var assemblyName = typeof(StartupRegistrationService).Assembly.GetName().Name;
        var assemblyPath = Path.Combine(AppContext.BaseDirectory, assemblyName + ".dll");
        return File.Exists(assemblyPath) ? $"\"{processPath}\" \"{assemblyPath}\"" : null;
    }

    /// <summary>
    /// 启动项当前是否指向本程序。
    /// Whether the startup entry currently points at this program.
    /// </summary>
    public static bool IsEnabled()
    {
        var command = ResolveLaunchCommand();
        if (command is null)
            return false;

        try
        {
            using var key = Registry.CurrentUser.OpenSubKey(RunKeyPath, writable: false);
            return key?.GetValue(ValueName) is string existing
                   && string.Equals(existing.Trim(), command, StringComparison.OrdinalIgnoreCase);
        }
        catch (Exception ex)
        {
            // 读注册表不该让设置窗口打不开：按"未启用"显示，用户勾一下会重新走写入路径并看到真实错误。
            // A registry read must not break the settings window: show "disabled", and a click retries the write path where
            // the real error surfaces.
            Log.Error("Startup", "读取登录启动项失败。", ex);
            return false;
        }
    }

    /// <summary>
    /// 写入或删除登录启动项；失败时通过 <paramref name="error"/> 带回原因。
    /// Create or delete the logon startup entry; on failure <paramref name="error"/> carries the reason.
    /// </summary>
    public static bool TrySetEnabled(bool enabled, out string? error)
    {
        error = null;
        try
        {
            using var key = Registry.CurrentUser.CreateSubKey(RunKeyPath, writable: true);
            if (key is null)
            {
                error = "打不开当前用户的启动项注册表键。";
                return false;
            }

            if (!enabled)
            {
                key.DeleteValue(ValueName, throwOnMissingValue: false);
                Log.Info("Startup", "已移除登录启动项。");
                return true;
            }

            var command = ResolveLaunchCommand();
            if (command is null)
            {
                error = "取不到本程序的路径，无法写入启动项。";
                return false;
            }

            key.SetValue(ValueName, command, RegistryValueKind.String);
            key.Close();
            if (!IsEnabled())
            {
                error = "未能确认登录启动项已保存，请检查系统启动项管理设置。";
                return false;
            }
            Log.Info("Startup", $"已写入登录启动项：{command}");
            return true;
        }
        catch (Exception ex)
        {
            error = ex.Message;
            Log.Error("Startup", "写入登录启动项失败。", ex);
            return false;
        }
    }

    /// <summary>
    /// 启动时调用：启动项存在但指向的路径与当前 exe 不符（用户挪过文件 / 改过名）时，改写成当前路径。
    /// Called at startup: when the entry exists but does not point at the current exe (the file was moved or renamed),
    /// rewrite it to the current path.
    /// </summary>
    public static void SyncIfStale()
    {
        try
        {
            using var read = Registry.CurrentUser.OpenSubKey(RunKeyPath, writable: false);
            if (read?.GetValue(ValueName) is not string existing || existing.Length == 0)
                return; // 没启用过，什么都不做。 / Never enabled: nothing to do.

            var command = ResolveLaunchCommand();
            if (command is null)
                return;
            if (string.Equals(existing.Trim(), command, StringComparison.OrdinalIgnoreCase))
                return; // 已经指向本程序。 / Already points here.

            using var write = Registry.CurrentUser.OpenSubKey(RunKeyPath, writable: true);
            write?.SetValue(ValueName, command, RegistryValueKind.String);
            Log.Info("Startup", $"登录启动项指向旧路径，已更新：{existing} → {command}");
        }
        catch (Exception ex)
        {
            // 自愈失败不影响使用，只记日志：用户下次打开设置重新勾一次即可。
            // A failed self-heal is harmless; log it. Re-ticking the checkbox in settings fixes it.
            Log.Error("Startup", "更新登录启动项失败。", ex);
        }
    }
}
