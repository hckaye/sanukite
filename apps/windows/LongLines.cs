using System.Text;

namespace Sanukite.Desktop;

// A picture can be written into a note as "data:" and letters, which makes one line of millions of
// them. Laying out such a line stops the window for seconds, and nobody reads it.
internal static class LongLines
{
    // A longer line is shown as it is written, without looks.
    internal const int Most = 20_000;
    // A shorter address is no burden.
    private const int ShortData = 200;

    // The text with its data cut behind the kind of it, as in "data:image/png…".
    internal static string Brief(string text)
    {
        if (Data(text, 0, text.Length) is null) return text;
        var brief = new StringBuilder();
        foreach (var (start, end, cut) in Parts(text, 0, text.Length))
        {
            brief.Append(text, start, end - start);
            if (cut) brief.Append('…');
        }
        return brief.ToString();
    }

    // The pieces of a text that can be laid out. Behind a cut one stands data that is left out.
    internal static IEnumerable<(int Start, int End, bool Cut)> Parts(string text, int start, int end)
    {
        while (Data(text, start, end) is var (at, kind, next))
        {
            yield return (start, kind, true);
            start = next;
        }
        if (start < end) yield return (start, end, false);
    }

    // The next address with data: where it begins, where its kind ends, and where the address does.
    // Ordinary words can follow "data:" too, and some languages write them without spaces.
    internal static (int At, int Kind, int Next)? Data(string text, int start, int end)
    {
        while (end - start > ShortData)
        {
            int at = text.IndexOf("data:", start, end - start, StringComparison.OrdinalIgnoreCase);
            if (at < 0) return null;
            var rest = text.AsSpan(at, end - at);
            int length = rest.IndexOfAny(" \t\n)>\"'") is >= 0 and var stop ? stop : rest.Length;
            if (length > ShortData && KindLength(rest[5..ShortData]) is > 0 and var kind && InAddress(text, at)) return (at, at + 5 + kind, at + length);
            start = at + 5;
        }
        return null;
    }

    // How long the kind of the data is, as in "image/png", or 0 without one.
    private static int KindLength(ReadOnlySpan<char> text)
    {
        int length = text.IndexOfAny(';', ','), slash = text.IndexOf('/');
        if (slash < 1 || length < slash + 2) return 0;
        for (int i = 0; i < length; ++i)
            if (i != slash && !char.IsAsciiLetterOrDigit(text[i]) && !"!#$&^_.+-".Contains(text[i])) return 0;
        return length;
    }

    // Whether the address of a link or a picture begins here: "](", "[name]: ", "<", or a name of HTML
    // with an equals sign.
    private static bool InAddress(string text, int at)
    {
        int before = at - 1;
        if (before >= 0 && text[before] == '<') return true;
        if (before >= 0 && text[before] is '"' or '\'') --before;
        if (before >= 0 && text[before] == '=') return true;
        while (before >= 0 && text[before] is ' ' or '\t') --before;
        return before >= 1 && text[before] is '(' or ':' && text[before - 1] == ']';
    }
}
