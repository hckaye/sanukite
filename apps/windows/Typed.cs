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

    // What was typed among the notes: the best ones, the other names that some were found by, and
    // whether a note has this very name.
    public sealed record Hits(string[] Paths, Dictionary<string, string> Called, bool Named);

    // Goes through every note, away from the window. Null once nobody waits for the answer.
    public static Hits? Notes(string[] paths, ILookup<string, string> others, string typed, Func<bool> stale)
    {
        var words = Words(typed);
        string name = typed.EndsWith(".md", Ignore) ? typed[..^3] : typed;
        var ranked = new List<(string Path, int Rank)>();
        bool named = false;
        for (int i = 0; i < paths.Length; ++i)
        {
            if (i % 256 == 0 && stale()) return null;
            var path = paths[i];
            int rank = Rank(path, others[path], typed, words);
            if (rank < Unlike) ranked.Add((path, rank));
            named |= rank == 0 || Path.GetFileNameWithoutExtension(path.AsSpan()).Equals(name, Ignore) ||
                path.AsSpan(0, path.Length - 3).Equals(name, Ignore) || others[path].Any(title => title.Equals(name, Ignore));
        }
        var found = ranked.OrderBy(hit => hit.Rank).Take(100).ToArray();
        var called = new Dictionary<string, string>();
        foreach (var (path, rank) in found)
        {
            var other = rank switch
            {
                2 or 4 => others[path].FirstOrDefault(title => title.StartsWith(typed, Ignore)) ??
                    others[path].FirstOrDefault(title => title.Contains(typed, Ignore)),
                6 => others[path].FirstOrDefault(title => words.Any(word => title.Contains(word, Ignore) && !path.Contains(word, Ignore))),
                _ => null
            };
            if (other != null) called[path] = other;
        }
        return new([.. found.Select(hit => hit.Path)], called, named);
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
