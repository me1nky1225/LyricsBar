using System.IO;
using System.Text.Json;
using System.Text.Json.Serialization;

namespace LyricsBar.Classes.Settings;

internal static class SettingsFile
{
    private static readonly JsonSerializerOptions Json = new()
    {
        WriteIndented = true,
        Converters = { new JsonStringEnumConverter() }
    };

    private static AppSettings Read(string path) =>
        JsonSerializer.Deserialize<AppSettings>(File.ReadAllText(path), Json)?.Normalize()
        ?? throw new JsonException("设置内容为空。");

    public static AppSettings Load(string path, Action<string> warn)
    {
        if (!File.Exists(path))
            return new AppSettings().Normalize();

        try
        {
            return Read(path);
        }
        catch (Exception ex) when (ex is JsonException or IOException or UnauthorizedAccessException)
        {
            warn($"读取设置失败，尝试使用备份。{ex.Message}");
        }

        try
        {
            var backup = Read(path + ".bak");
            warn("已从 settings.json.bak 恢复设置。");
            return backup;
        }
        catch (Exception ex) when (ex is JsonException or IOException or UnauthorizedAccessException)
        {
            warn($"备份不可用，已使用默认设置。{ex.Message}");
            return new AppSettings().Normalize();
        }
    }

    public static void Save(string path, AppSettings settings)
    {
        Directory.CreateDirectory(Path.GetDirectoryName(path)!);
        var temporary = path + "." + Guid.NewGuid().ToString("N") + ".tmp";
        try
        {
            File.WriteAllBytes(temporary, JsonSerializer.SerializeToUtf8Bytes(settings, Json));
            if (!File.Exists(path))
            {
                File.Move(temporary, path);
                return;
            }

            // A broken primary must never rotate over the good backup after recovery.
            // Propagate I/O errors instead of replacing a temporarily unreadable file.
            string? backup = path + ".bak";
            try { Read(path); }
            catch (JsonException) { backup = null; }
            File.Replace(temporary, path, backup);
        }
        finally
        {
            File.Delete(temporary);
        }
    }
}
