using System.Runtime.InteropServices;

namespace Sanukite.Desktop;

// What another program, the sync or an approved suggestion changed in a text, part by part, so that
// the caret stays at its words and everything else stays as it is.
internal static class TextChange
{
    // The text before between Start and End became the text after between From and To.
    internal readonly record struct Part(int Start, int End, int From, int To);

    // Lines are compared with each other up to this many pairs. A text that differs in more is one part.
    private const long MostPairs = 4_000_000;

    internal static List<Part> Parts(string before, string after)
    {
        var parts = new List<Part>();
        if (before == after) return parts;
        var all = Trim(before, after, new(0, before.Length, 0, after.Length));
        // Whole lines are compared. What is trimmed is the same on both sides, and so is the rest of its line.
        int lead = all.Start == 0 ? 0 : all.Start - 1 - before.LastIndexOf('\n', all.Start - 1);
        int rest = before.IndexOf('\n', all.End) is >= 0 and var stop ? stop + 1 - all.End : before.Length - all.End;
        if (all.End > 0 && all.To > 0 && before[all.End - 1] == '\n' && after[all.To - 1] == '\n') rest = 0;
        var whole = new Part(all.Start - lead, all.End + rest, all.From - lead, all.To + rest);
        var old = Lines(before, whole.Start, whole.End);
        var now = Lines(after, whole.From, whole.To);
        if (old.Count < 2 || now.Count < 2 || (long)old.Count * now.Count > MostPairs) return [all];
        // One number for each different line.
        var numbers = new Dictionary<string, int>();
        int[] Numbers(string text, List<(int Start, int End)> lines) => [.. lines.Select(line =>
        {
            ref int number = ref CollectionsMarshal.GetValueRefOrAddDefault(numbers, text[line.Start..line.End], out bool known);
            return known ? number : number = numbers.Count;
        })];
        int[] left = Numbers(before, old), right = Numbers(after, now);
        // The longest rows of lines that both have, counted from the end.
        int wide = right.Length + 1;
        var same = new int[(left.Length + 1) * wide];
        for (int i = left.Length - 1; i >= 0; --i)
            for (int j = right.Length - 1; j >= 0; --j)
                same[i * wide + j] = left[i] == right[j] ? same[(i + 1) * wide + j + 1] + 1
                    : Math.Max(same[(i + 1) * wide + j], same[i * wide + j + 1]);
        var (start, from) = (whole.Start, whole.From);
        void Add(int end, int to)
        {
            if (end > start || to > from) parts.Add(Trim(before, after, new(start, end, from, to)));
        }
        for (int i = 0, j = 0; i < left.Length && j < right.Length;)
        {
            if (left[i] == right[j])
            {
                Add(old[i].Start, now[j].Start);
                (start, from) = (old[i++].End, now[j++].End);
            }
            else if (same[(i + 1) * wide + j] >= same[i * wide + j + 1]) ++i;
            else ++j;
        }
        Add(whole.End, whole.To);
        return parts;
    }

    // Without what both begin and end with. RichEdit counts UTF-16 units, so both halves of an emoji
    // stay together.
    private static Part Trim(string before, string after, Part part)
    {
        var (start, end, from, to) = part;
        int same = before.AsSpan(start, end - start).CommonPrefixLength(after.AsSpan(from, to - from));
        if (same > 0 && start + same < before.Length && char.IsLowSurrogate(before[start + same])) --same;
        start += same;
        from += same;
        while (end > start && to > from && before[end - 1] == after[to - 1]) { --end; --to; }
        if (end < part.End && to < part.To && char.IsLowSurrogate(before[end])) { ++end; ++to; }
        return new(start, end, from, to);
    }

    private static List<(int Start, int End)> Lines(string text, int start, int end)
    {
        var lines = new List<(int, int)>();
        while (start < end)
        {
            int stop = text.IndexOf('\n', start, end - start) is >= 0 and var at ? at + 1 : end;
            lines.Add((start, stop));
            start = stop;
        }
        return lines;
    }

    // Where a character went that stood here. What is written in front of it moves it on, or with
    // `first` it stays in front of what is written right there.
    internal static int Moved(List<Part> parts, int at, bool first = false)
    {
        int shift = 0;
        foreach (var part in parts)
        {
            if (first ? at <= part.Start : at < part.Start) break;
            if (at < part.End) return Math.Min(part.From + at - part.Start, part.To);
            shift = part.To - part.End;
        }
        return at + shift;
    }

    // Behind the properties at the top of a note, where its own text begins.
    internal static int BodyStart(string text)
    {
        int at = Line(0, out var first);
        if (at < 0 || first != "---") return 0;
        while (at < text.Length)
        {
            int next = Line(at, out var line);
            if (line is "---" or "...") return next < 0 ? text.Length : next;
            if (next < 0) return 0;
            at = next;
        }
        return 0;

        // The line that begins here, and where the next one does, or -1.
        int Line(int start, out string words)
        {
            int stop = text.IndexOf('\n', start);
            words = text.AsSpan(start, Math.Min((stop < 0 ? text.Length : stop) - start, 1000)).TrimEnd().ToString();
            return stop < 0 ? -1 : stop + 1;
        }
    }
}
