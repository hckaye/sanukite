namespace Sanukite.Desktop;

// What a person types finds names by its words, in any order. Nothing is guessed letter by letter:
// Enter opens the first row, which has to be one that was meant.
internal static class Typed
{
    private const StringComparison Ignore = StringComparison.CurrentCultureIgnoreCase;
    public const int Unlike = 7;

    // Divided at every space, also the wide one of Japanese.
    public static string[] Words(string typed) => typed.Split((char[]?)null, StringSplitOptions.RemoveEmptyEntries);
    private static bool HasAll(string text, string[] words) => words.All(word => text.Contains(word, Ignore));

    // How well a note fits, the best first: 0 to 4 for the whole text, 5 where the name has every
    // word, and 6 where the name, the other names and the folder have them together.
    public static int Rank(string path, IEnumerable<string> others, string typed, string[] words)
    {
        string title = Path.GetFileNameWithoutExtension(path);
        if (title.Equals(typed, Ignore)) return 0;
        if (title.StartsWith(typed, Ignore)) return 1;
        if (others.Any(other => other.StartsWith(typed, Ignore))) return 2;
        if (title.Contains(typed, Ignore)) return 3;
        if (path.Contains(typed, Ignore) || others.Any(other => other.Contains(typed, Ignore))) return 4;
        if (words.Length < 2) return Unlike;
        if (HasAll(title, words)) return 5;
        return HasAll(string.Join('\n', others.Prepend(path[..^3])), words) ? 6 : Unlike;
    }

    // The options with the whole text first, then those whose name has every word, then those that
    // have them together with what stands behind the name. Each kind keeps its order.
    public static string[] Find(string[] options, Func<string, (string Name, string Place)>? describe, string typed)
    {
        if (typed.Length == 0) return options;
        var words = Words(typed);
        int Rank(string option)
        {
            var (name, place) = describe?.Invoke(option) ?? (option, "");
            string all = place == "" ? name : place + "/" + name;
            if (all.Contains(typed, Ignore)) return 0;
            return HasAll(name, words) ? 1 : HasAll(all, words) ? 2 : Unlike;
        }
        return [.. options.Select(option => (option, rank: Rank(option))).Where(found => found.rank < Unlike)
            .OrderBy(found => found.rank).Select(found => found.option)];
    }
}
