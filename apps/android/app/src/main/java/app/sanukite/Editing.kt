package app.sanukite

import java.text.BreakIterator
import org.json.JSONObject
import uniffi.sanukite.call

const val LONG_NOTE = 64_000
/** Up to this length the live preview reads a note again after every key. */
const val QUICK_NOTE = 100_000

/** How long to wait after a key before the text is read again. A [quick] look lets only the key itself be drawn first.
 *  Any other one waits longer where reading the text [took] longer. All in milliseconds. */
internal fun readingPause(quick: Boolean, took: Long): Long = if (quick) 8 else (2 * took).coerceIn(90, 1000)

/** The lines that the selection touches, in the three parts that the core edits. The middle one is the selection. */
internal data class EditLines(val before: String, val selected: String, val after: String) {
    val all get() = before + selected + after
}

/** Where those lines begin, and the lines. Whole lines that are selected end before the line below them. */
internal fun touchedLines(text: CharSequence, from: Int, to: Int): Pair<Int, EditLines> {
    val end = if (to > from && text[to - 1] == '\n') to - 1 else to
    val first = text.lastIndexOf('\n', from - 1) + 1
    val last = text.indexOf('\n', end).let { if (it < 0) text.length else it }
    return first to EditLines(text.substring(first, from), text.substring(from, end), text.substring(end, last))
}

/** The same with the lines around them up to an empty one: Enter and Tab depend on the list or the table that a
 *  line belongs to. */
internal fun touchedBlock(text: CharSequence, from: Int, to: Int, limit: Int = 20_000): Pair<Int, EditLines> {
    val (start, lines) = touchedLines(text, from, to)
    fun filled(first: Int, last: Int) = last - first < limit && (first until last).any { !text[it].isWhitespace() }
    var first = start
    while (first > 0 && from - first < limit) {
        val above = text.lastIndexOf('\n', first - 2) + 1
        if (first < 2 || !filled(above, first - 1)) break
        first = above
    }
    val end = start + lines.all.length
    var last = end
    while (last < text.length && last - end < limit) {
        val below = text.indexOf('\n', last + 1).let { if (it < 0) text.length else it }
        if (!filled(last + 1, below)) break
        last = below
    }
    return first to lines.copy(before = text.substring(first, start) + lines.before,
        after = lines.after + text.substring(end, last))
}

/** The same with the line above and the one below, one of which changes places with them. */
internal fun touchedBeside(text: CharSequence, from: Int, to: Int): Pair<Int, EditLines> {
    val (start, lines) = touchedLines(text, from, to)
    val first = if (start == 0) 0 else text.lastIndexOf('\n', start - 2) + 1
    val end = start + lines.all.length
    val last = if (end == text.length) end else text.indexOf('\n', end + 1).let { if (it < 0) text.length else it }
    return first to lines.copy(before = text.substring(first, start) + lines.before, after = lines.after + text.substring(end, last))
}

/** The commands for the rows and the columns of a table. [action] is their name in the core. */
internal enum class TableEdit(val label: String, val action: String, val refusal: String? = null) {
    ROW_ABOVE("Insert row above", "rowAbove"),
    ROW_BELOW("Insert row below", "rowBelow"),
    ROW_DELETE("Delete row", "rowDelete", "The heading row cannot be deleted."),
    COLUMN_BEFORE("Insert column before", "columnBefore"),
    COLUMN_AFTER("Insert column after", "columnAfter"),
    COLUMN_DELETE("Delete column", "columnDelete", "The last column cannot be deleted."),
    LEFT("Align left", "alignLeft"),
    CENTER("Align center", "alignCenter"),
    RIGHT("Align right", "alignRight")
}

/** Whether a place is in a row of a table that begins with a bar, also in a quote. */
internal fun inRow(text: CharSequence, at: Int): Boolean {
    var start = text.lastIndexOf('\n', at - 1) + 1
    while (start < text.length && text[start] in " \t>") start++
    return start < text.length && text[start] == '|'
}

/** The lines that the core needs for a command. */
internal fun linesFor(action: String, text: CharSequence, from: Int, to: Int): Pair<Int, EditLines> = when {
    action == "enter" || action == "indent" || action == "outdent" -> touchedBlock(text, from, to)
    action == "lineUp" || action == "lineDown" -> touchedBeside(text, from, to)
    // A part of a table would leave the rest with other columns.
    TableEdit.entries.any { it.action == action } -> touchedBlock(text, from, to, Int.MAX_VALUE)
    else -> touchedLines(text, from, to)
}

/** Where [places] of a text are after another program or device changed it. A place stays in its line, also when lines
 *  were put in or taken out before it, and at its words where only other words of the line changed. */
internal fun carried(before: String, after: String, places: List<Int>): List<Int> {
    val edit = propertyEdit(before, after)
    if (edit.start == edit.end && edit.value.isEmpty()) return places
    val first = before.lineStart(edit.start)
    val last = before.lineEnd(edit.end)
    val more = after.length - before.length
    val old = before.substring(first, last).split('\n')
    val new = after.substring(first, last + more).split('\n')
    fun starts(lines: List<String>): IntArray {
        var at = first
        return IntArray(lines.size) { line -> at.also { at += lines[line].length + 1 } }
    }
    val (from, to) = starts(old) to starts(new)
    val same = commonLines(old, new)
    /** The same place in other words: behind what changed, or as far from the end as before. */
    fun within(was: String, now: String, at: Int) = propertyEdit(was, now).map(at).coerceIn(0, now.length)
    return places.map { place ->
        if (place < first) return@map place
        if (place > last) return@map place + more
        val line = from.binarySearch(place).let { if (it >= 0) it else -it - 2 }
        if (same[line] >= 0) return@map to[same[line]] + place - from[line]
        // The lines between two that stayed are other ones now.
        val above = (line downTo 0).firstOrNull { same[it] >= 0 } ?: -1
        val below = (line until old.size).firstOrNull { same[it] >= 0 } ?: old.size
        val top = if (above < 0) 0 else same[above] + 1
        val bottom = if (below == old.size) new.size else same[below]
        when {
            // They are gone, and the line after them is the next best place.
            top == bottom -> if (top < new.size) to[top] else (last + more + 1).coerceAtMost(after.length)
            bottom - top == below - above - 1 -> (top + line - above - 1).let { to[it] + within(old[line], new[it], place - from[line]) }
            else -> to[top] + within(old.subList(above + 1, below).joinToString("\n"), new.subList(top, bottom).joinToString("\n"),
                place - from[above + 1])
        }
    }
}

/** For each line the one that it is in the other text, or -1. The most lines that both have in the same order count. */
private fun commonLines(old: List<String>, new: List<String>): IntArray {
    val pairs = IntArray(old.size) { -1 }
    // So many changed lines are another text.
    if (old.size.toLong() * new.size > 1_000_000) return pairs
    val wide = new.size + 1
    val most = IntArray((old.size + 1) * wide)
    for (a in old.indices.reversed()) for (b in new.indices.reversed())
        most[a * wide + b] = if (old[a] == new[b]) most[(a + 1) * wide + b + 1] + 1
            else maxOf(most[(a + 1) * wide + b], most[a * wide + b + 1])
    var a = 0
    var b = 0
    while (a < old.size && b < new.size) when {
        old[a] == new[b] -> pairs[a++] = b++
        most[(a + 1) * wide + b] >= most[a * wide + b + 1] -> a++
        else -> b++
    }
    return pairs
}

/** Where a note begins below its properties, so that they are drawn and not shown as source. */
internal fun afterProperties(text: String): Int {
    if (text.substring(0, text.lineEnd(0)).trimEnd() != "---") return 0
    var at = text.lineEnd(0) + 1
    while (at < text.length) {
        val end = text.lineEnd(at)
        if (text.substring(at, end).trimEnd().let { it == "---" || it == "..." }) return minOf(end + 1, text.length)
        at = end + 1
    }
    return 0
}

/** What a key or a command makes of them, the same on every client. Null leaves the key its own meaning. [links] are what
 *  "insert" puts there, one to a line, and need the whole note. */
internal fun editLines(action: String, lines: EditLines, tab: Int = 4, links: String? = null): EditLines? {
    val parts = JSONObject().put("before", lines.before).put("selected", lines.selected).put("after", lines.after)
    val request = JSONObject().put("op", "edit").put("action", action).put("lines", parts).put("tab", tab)
    if (links != null) request.put("text", links)
    val answer = JSONObject(call(request.toString()))
    val next = answer.optJSONObject("data") ?: return null
    return EditLines(next.getString("before"), next.getString("selected"), next.getString("after"))
}

/** Tells most lines from a list item, a quote or a row of a table, so that Enter does not wait for the core in them. */
internal fun startsWithMarker(line: CharSequence): Boolean {
    val start = line.indexOfFirst { it != ' ' && it != '\t' }
    if (start < 0) return false
    if (line[start] in "-+*>|") return true
    val end = (start until line.length).firstOrNull { line[it] !in '0'..'9' } ?: return false
    return end > start && line[end] in ".)"
}

/** Whether a place is in a table, for a text that was not read yet: the core finds a row to put another one below. */
internal fun inTable(text: CharSequence, at: Int): Boolean =
    '|' in touchedLines(text, at, at).second.all && editLines("rowBelow", linesFor("rowBelow", text, at, at).second) != null

/** Whether the core has to say what Enter does: with the caret in a list, a quote or a table, unless nobody wants [lists] to
 *  go on, and with a part of one row selected, which a line break would take out of its cell. [row] tells the rows without a
 *  bar at their start. */
internal fun enterAsks(text: CharSequence, from: Int, to: Int, lists: Boolean = true, row: (Int) -> Boolean = { inRow(text, it) }): Boolean {
    if (from < to) return text.indexOf('\n', from).let { it < 0 || it >= to } && row(from)
    val start = text.lastIndexOf('\n', from - 1) + 1
    return lists && from > start && from - start <= 4096 && (startsWithMarker(text.subSequence(start, from)) || row(from))
}

/** Words as the system divides them, also in Japanese, and characters without line breaks. */
internal fun countText(text: String): Pair<Int, Int> {
    val breaks = BreakIterator.getWordInstance()
    breaks.setText(text)
    var words = 0
    var start = breaks.first()
    var end = breaks.next()
    while (end != BreakIterator.DONE) {
        if ((start until end).any { text[it].isLetterOrDigit() }) words++
        start = end
        end = breaks.next()
    }
    return words to text.count { it != '\n' && !it.isLowSurrogate() }
}

/** The word around a place, as the system divides the words of its line. Null where there is none. */
internal fun wordAt(text: CharSequence, at: Int): IntRange? {
    if (at !in 0..text.length) return null
    val first = text.lastIndexOf('\n', at - 1) + 1
    val last = text.indexOf('\n', at).let { if (it < 0) text.length else it }
    val line = text.substring(maxOf(first, at - 1000), minOf(last, at + 1000))
    val from = at - maxOf(first, at - 1000)
    val breaks = BreakIterator.getWordInstance()
    breaks.setText(line)
    fun word(start: Int, end: Int) = (start until end).takeIf { start >= 0 && it.any { place -> line[place].isLetterOrDigit() } }
    val behind = if (from < line.length) breaks.following(from).let { word(breaks.previous(), it) } else null
    val before = if (from > 0) breaks.preceding(from).let { word(it, breaks.next()) } else null
    return (behind ?: before)?.let { it.first + at - from..it.last + at - from }
}

/** Whether words that a keyboard still composes wait for a choice between other letters, as in Japanese. Most keyboards compose
 *  the words of other languages as well, which are right as they stand. */
internal fun converts(words: CharSequence) = words.any { it.isLetter() && it >= '\u1100' }

/** Whether a copied text is one address of a page and nothing else. */
internal fun addressAlone(words: String) = words.trim().let { text -> text.none { it.isWhitespace() } && webAddress(text) }

/** Whether a place is in a block of code between fences, for a text that was not read yet. The fences belong to it. */
internal fun inFence(text: CharSequence, at: Int): Boolean {
    var fence = ""
    var start = 0
    while (start <= text.length) {
        val end = text.indexOf('\n', start).let { if (it < 0) text.length else it }
        val line = text.subSequence(start, minOf(end, start + 200)).toString().trim()
        val sign = line.takeWhile { it == line[0] && it in "`~" }
        val open = fence.isNotEmpty()
        if (open) { if (sign.length >= fence.length && sign[0] == fence[0] && sign.length == line.length) fence = "" }
        else if (sign.length >= 3 && (sign[0] == '~' || '`' !in line.drop(sign.length))) fence = sign
        if (at <= end) return open || fence.isNotEmpty()
        start = end + 1
    }
    return false
}

/** The prefix and suffix untouched by every EditText change since the last capture.
 * Only the middle needs copying from the live Editable, even after IME rewrites.
 * The immutable pieces can be joined off the UI thread without sharing an Editable. */
class EditBuffer {
    var text = ""
        private set
    var revision = 0L
        private set
    var pending = false
        private set
    var composing = false
        private set
    private var length = 0
    private var prefix = 0
    private var suffix = 0

    class Capture(val revision: Long, private val previous: String, private val prefix: Int,
                  private val suffix: Int, private val replacement: String) {
        fun join(): String {
            if (prefix == 0 && suffix == 0) return replacement
            return buildString(prefix + replacement.length + suffix) {
                append(previous, 0, prefix)
                append(replacement)
                append(previous, previous.length - suffix, previous.length)
            }
        }
    }

    fun load(value: String) {
        revision++
        accept(revision, value, false)
    }
    /** The same for a view that holds the text of revision [held]. False when another text was loaded since: the key went
     *  into the text before it and says nothing about this one. */
    fun changed(held: Long, start: Int, removed: Int, inserted: Int, size: Int): Boolean {
        if (held != revision) return false
        changed(start, removed, inserted, size)
        return true
    }
    fun changed(start: Int, removed: Int, inserted: Int, size: Int) {
        revision++
        pending = true
        if (size != length - removed + inserted || start < 0 || start + inserted > size) {
            prefix = 0
            suffix = 0
        } else {
            prefix = minOf(prefix, start)
            suffix = minOf(suffix, size - start - inserted)
        }
        length = size
    }
    fun capture(size: Int, read: (Int, Int) -> String): Capture {
        if (!pending || size != length) return Capture(revision, "", 0, 0, read(0, size))
        return Capture(revision, text, prefix, suffix, read(prefix, size - suffix))
    }
    fun accept(version: Long, value: String, marked: Boolean): Boolean {
        if (version != revision) return false
        text = value
        length = value.length
        prefix = length
        suffix = length
        pending = false
        composing = marked
        return true
    }
    fun captured(version: Long) = revision == version && !pending
}

/** The texts of open tabs with what the editor or the core knows of them, above all their undo history. It stays in memory
 *  and forgets the tab that was shown longest ago when the texts have more than [limit] characters. */
internal class TabTexts(private val limit: Int = 4_000_000) {
    private class Kept(val size: Int, val state: Any)
    private val kept = LinkedHashMap<String, Kept>()
    /** The note whose text the editor holds. */
    var shown = ""

    fun keep(path: String, size: Int, state: Any) {
        kept.remove(path)
        kept[path] = Kept(size, state)
        var total = kept.values.sumOf { it.size.toLong() }
        val oldest = kept.entries.iterator()
        while (total > limit) {
            total -= oldest.next().value.size
            oldest.remove()
        }
    }
    fun take(path: String) = kept.remove(path)?.state
    fun look(path: String) = kept[path]?.state
    fun move(from: String, to: String) {
        if (shown == from) shown = to
        kept.remove(from)?.let { kept[to] = it }
    }
    fun forget(path: String) { kept.remove(path) }
    fun clear() {
        kept.clear()
        shown = ""
    }
}

interface MarkRange { val start: Int; val end: Int }

/** A line with more letters than this has no looks. Android measures it as a whole after every key, and once more for each
 *  look in it. */
internal const val LONG_LINE = 20_000
/** The lines that are too long for looks. */
internal fun longLines(text: String): MarkIndex<Span> = MarkIndex(buildList {
    var at = 0
    while (at < text.length) {
        val end = text.lineEnd(at)
        if (end - at > LONG_LINE) add(Span("long", at, end))
        at = end + 1
    }
})
/** Leaves out what begins or ends in one of the [lines]. With [whole], also what has one of them inside. */
internal fun <T : MarkRange> List<T>.outside(lines: MarkIndex<Span>, whole: Boolean = false): List<T> = if (lines.empty) this else filter {
    var free = true
    if (whole) lines.forEach(it.start, it.end) { free = false }
    else free = lines.at(it.start) == null && lines.at(it.end - 1) == null
    free
}

/** Stands for an address that holds a whole file. */
internal const val FILE_ADDRESS = "data:…"
/** The addresses in a part of a text that hold a picture or another file themselves. They can have millions of letters
 *  without a break, and no letter says anything to a person. The ends do not belong to the addresses. */
internal fun fileAddresses(text: CharSequence, from: Int = 0, to: Int = text.length): List<Pair<Int, Int>> {
    if (to - from < 200) return emptyList()
    val found = ArrayList<Pair<Int, Int>>()
    var at = text.indexOf("data:", from)
    while (at in 0 until to) {
        var end = at
        while (end < to && text[end] > ' ' && text[end] !in "()<>[]\"'`") end++
        if (end - at >= 200) found += at to end
        at = text.indexOf("data:", maxOf(end, at + 1))
    }
    return found
}
/** A text to read, without those addresses. */
internal fun withoutFiles(text: String): String {
    val files = fileAddresses(text)
    if (files.isEmpty()) return text
    return buildString {
        var at = 0
        for ((start, end) in files) {
            append(text, at, start).append(FILE_ADDRESS)
            at = end
        }
        append(text, at, text.length)
    }
}
/** A line of a comparison, cut where no screen shows the rest. */
internal fun shownLine(line: String) = withoutFiles(line).let { if (it.length > LONG_LINE) it.take(LONG_LINE) + "…" else it }

/** The nearest one that begins after a place, or before it on the way [back]. */
internal fun <T : MarkRange> List<T>.beside(place: Int, back: Boolean): T? =
    if (back) filter { it.start < place }.maxByOrNull { it.start } else filter { it.start > place }.minByOrNull { it.start }

/** A place in the text for something new: beside the link or the picture that it is in, at the nearer end. */
internal fun besideLinks(at: Int, links: List<MarkRange>): Int {
    // A picture can be the name of a link.
    val link = links.filter { it.start < at && at < it.end }.maxByOrNull { it.end - it.start } ?: return at
    return if (at - link.start < link.end - at) link.start else link.end
}

/** Only spaces stand between [at] and the end of its line. */
internal fun endsLine(text: CharSequence, at: Int): Boolean {
    var next = at
    while (next < text.length && (text[next] == ' ' || text[next] == '\t')) next++
    return next >= text.length || text[next] == '\n'
}

/** The lines from [first] to [last], widened to the blocks of code that they touch. The fences of a block show together.
 *  A block that nobody closed yet goes on over the empty lines of the [text] behind it. */
internal fun MarkIndex<Span>.codeAround(text: CharSequence, first: Int, last: Int): IntRange {
    var (from, to) = first to last
    forEach(first, last + 1) { if (it.kind == "block") { from = minOf(from, it.start); to = maxOf(to, it.end) } }
    if (from == first && (first until minOf(last, text.length)).all { text[it].isWhitespace() }) {
        var words = minOf(first, text.length)
        while (words > 0 && text[words - 1].isWhitespace()) words--
        val open = if (words in 1 until first) at(words - 1) { it.kind == "block" } else null
        if (open != null) {
            var closed = false
            forEach(open.start, open.end) { if (it.kind == "fence-end") closed = true }
            if (!closed) from = open.start
        }
    }
    return from..to
}

/** Interval tree over parser ranges. A long outer quote or code block can start
 * far above the viewport, so a binary search on start offsets alone is insufficient. */
class MarkIndex<T : MarkRange>(ranges: List<T>) {
    private val entries = if ((1 until ranges.size).all { ranges[it - 1].start <= ranges[it].start })
        ranges else ranges.sortedBy { it.start }
    private val maxEnd = IntArray(entries.size)
    val empty get() = entries.isEmpty()
    init { build(0, entries.size) }
    private fun build(from: Int, to: Int): Int {
        if (from >= to) return 0
        val mid = (from + to) ushr 1
        maxEnd[mid] = maxOf(entries[mid].end, build(from, mid), build(mid + 1, to))
        return maxEnd[mid]
    }
    fun forEach(start: Int, end: Int, visit: (T) -> Unit) {
        fun walk(from: Int, to: Int) {
            if (from >= to) return
            val mid = (from + to) ushr 1
            if (maxEnd[mid] <= start) return
            walk(from, mid)
            val item = entries[mid]
            if (item.start >= end) return
            if (item.end > start) visit(item)
            walk(mid + 1, to)
        }
        if (start < end) walk(0, entries.size)
    }
    fun at(offset: Int, matches: (T) -> Boolean = { true }): T? {
        var result: T? = null
        forEach(offset, offset + 1) { if (result == null && matches(it)) result = it }
        return result
    }
}

/** The text typed after the nearest "[[" before the caret, or null when no link is being typed.
 * Characters that end or restart a link are excluded here because the core refuses them. */
fun linkQuery(text: CharSequence, caret: Int): String? {
    if (caret < 0 || caret > text.length) return null
    val recent = text.subSequence((caret - 96).coerceAtLeast(0), caret).toString()
    val marker = recent.lastIndexOf("[[")
    if (marker < 0) return null
    val typed = recent.substring(marker + 2)
    return typed.takeIf { query -> query.none { it == ']' || it == '[' || it == '|' || it == '\n' || it == '\r' } }
}

/** The tag that is typed before the caret, without its sign, or null. Whether it is one, the core decides. */
private fun tagQuery(text: CharSequence, caret: Int): String? {
    if (caret < 0 || caret > text.length) return null
    val recent = text.subSequence((caret - 96).coerceAtLeast(0), caret).toString()
    val sign = recent.lastIndexOf('#')
    if (sign < 0) return null
    return recent.substring(sign + 1).takeIf { tag -> tag.isNotEmpty() && tag.none { it.isWhitespace() } }
}

/** What is typed before the caret and can be completed: the name in a link, or else a [tag]. */
internal data class Typed(val text: String, val tag: Boolean)
internal fun typedName(text: CharSequence, caret: Int): Typed? = linkQuery(text, caret)?.let { Typed(it, tag = false) }
    ?: tagQuery(text, caret)?.let { Typed(it, tag = true) }

/** Where Esc closed the list of candidates, or where one was taken. For the same link or tag it stays closed. After a
 *  candidate that holds only while the name is what was taken, so that a longer one can follow. */
internal class Refusal {
    private var start = -1
    private var taken: String? = null
    fun close(at: Int, name: String? = null) { start = at; taken = name }
    fun clear() { start = -1 }
    /** Whether the list stays closed for what begins [at] a place. Another place opens it again. */
    fun holds(at: Int, name: String): Boolean {
        if (at == start && (taken == null || taken == name)) return true
        clear()
        return false
    }
}

/** What a chosen candidate makes of what is typed: a tag takes the place of the letters behind the sign. */
internal fun completed(text: CharSequence, caret: Int, insert: String, row: Boolean = inRow(text, caret)): PropertyEdit? {
    val typed = typedName(text, caret) ?: return null
    return if (typed.tag) PropertyEdit(caret - typed.text.length, caret, insert) else completedLink(text, caret, insert, row)
}

/** What a chosen candidate makes of the link that is typed before the caret: the part of the text and what takes its place.
 *  Inside a link that is there already, that is the whole link, and the words it shows stay. In a table, the bar before them
 *  has a backslash, or it would end the cell. [row] is whether the caret is in one. */
internal fun completedLink(text: CharSequence, caret: Int, insert: String, row: Boolean = inRow(text, caret)): PropertyEdit? {
    val start = caret - 2 - (linkQuery(text, caret) ?: return null).length
    val rest = text.subSequence(caret, minOf(text.length, caret + 1000)).toString().substringBefore('\n')
    val close = rest.indexOf("]]")
    if (close < 0 || rest.indexOf("[[").let { it in 0 until close }) return PropertyEdit(start, caret, "[[$insert]]")
    val words = rest.substring(0, close).substringAfter('|', "")
    val target = insert.substringBefore('|').removeSuffix("\\")
    return PropertyEdit(start, caret + close + 2,
        if (words.isEmpty()) "[[$insert]]" else "[[$target${if (row) "\\|" else "|"}$words]]")
}
/** What is selected, as the inside of a link at this place. */
internal fun linkWords(text: CharSequence, from: Int, to: Int, row: Boolean = inRow(text, from)): String = text.substring(from, to).let {
    if (row) it.replace(Regex("(?<!\\\\)\\|"), "\\\\|") else it
}

/** Lowercase extension of a link target without its "#fragment" or "|size" suffix. */
fun linkExtension(target: String): String {
    val name = target.substringBefore('#').substringBefore('|').substringAfterLast('/')
    return name.substringAfterLast('.', "").trim().lowercase()
}

val PREVIEW_IMAGES = setOf("png", "jpg", "jpeg", "gif", "webp", "bmp", "heic", "avif")
private val MEDIA_TYPES = mapOf(
    "png" to "image/png", "jpg" to "image/jpeg", "jpeg" to "image/jpeg", "gif" to "image/gif",
    "webp" to "image/webp", "bmp" to "image/bmp", "heic" to "image/heic", "avif" to "image/avif",
    "svg" to "image/svg+xml", "pdf" to "application/pdf", "mp3" to "audio/mpeg", "wav" to "audio/wav",
    "ogg" to "audio/ogg", "m4a" to "audio/mp4", "flac" to "audio/flac", "webm" to "video/webm",
    "mp4" to "video/mp4", "mov" to "video/quicktime", "mkv" to "video/x-matroska"
)
/** Media type handed to another app. Unknown types are never opened. */
fun mediaType(type: String) = MEDIA_TYPES[type]
internal fun extensionOf(mediaType: String) = MEDIA_TYPES.entries.firstOrNull { it.value == mediaType }?.key
/** True when a link target names a supported attachment instead of a note. */
fun attachmentLink(target: String) = mediaType(linkExtension(target)) != null

/** HTML, CSS, JavaScript and JSON files. They are displayed or edited as source, never parsed as notes. */
val SOURCE_TYPES = setOf("html", "htm", "css", "js", "mjs", "json")
fun pageFile(path: String) = linkExtension(path).let { it == "html" || it == "htm" }
/** Source files a link may mean: a path from the Vault root, from the folder of the note, or a file name. */
fun sourceTargets(target: String, note: String, all: List<String>): List<String> {
    val name = target.substringBefore('|').substringBefore('#').trim().trimStart('/')
    if (linkExtension(name) !in SOURCE_TYPES) return emptyList()
    // The core reports a Markdown link as "./" and the exact path from the Vault root.
    if (name.startsWith("./")) return listOf(name.substring(2)).filter { it in all }
    val beside = note.substringBeforeLast('/', "").let { if (it.isEmpty()) name else "$it/$name" }
    return when {
        name in all -> listOf(name)
        beside in all -> listOf(beside)
        else -> all.filter { it.endsWith("/$name") }
    }
}
/** The address of a file of a page inside one display. Every segment of the path is escaped. */
fun pageAddress(host: String, path: String) = "https://$host/" + path.split('/').joinToString("/") {
    java.net.URLEncoder.encode(it, "UTF-8").replace("+", "%20")
}
/** Media type and charset of a core reply, as the two fields a WebView response takes. */
fun contentType(type: String): Pair<String, String?> =
    type.substringBefore(';').trim() to type.substringAfter("charset=", "").trim().ifEmpty { null }
