global using static Sanukite.Desktop.UiText;
using System.Globalization;

namespace Sanukite.Desktop;

public static class UiText
{
    private static readonly string systemLanguage = CultureInfo.CurrentUICulture.TwoLetterISOLanguageName;
    private static Dictionary<string,string> messages = [];
    internal static string Language { get; private set; } = "en";

    internal static void Configure(string preference)
    {
        var language = (preference is "ja" or "en" ? preference : systemLanguage) == "ja" ? "ja" : "en";
        if (Language == language) return;
        messages = language == "en" ? [] : Vault.Request<Dictionary<string,string>>(new()
        {
            ["op"] = "messages", ["platform"] = "windows", ["language"] = language
        });
        Language = language;
    }

    internal static Dictionary<string,string> Hints { get; set; } = [];
    internal static string Shortcut(string key) => Hints.GetValueOrDefault(key, key);

    public static string Get(string message)
    {
        string translated = messages.GetValueOrDefault(message, message);
        if (Hints.Count == 0) return translated;
        int at = translated.LastIndexOf("  ", StringComparison.Ordinal);
        if (at < 0 || !Hints.TryGetValue(translated[(at+2)..], out var updated)) return translated;
        return updated.Length == 0 ? translated[..at].TrimEnd() : translated[..(at+2)] + updated;
    }
    internal static string Tr(string message, params object?[] args) => args.Length == 0
        ? Get(message) : string.Format(CultureInfo.CurrentCulture, Get(message), args);
}
