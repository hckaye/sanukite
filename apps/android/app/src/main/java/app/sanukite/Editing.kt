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
internal fun touchedBlock(text: CharSequence, from: Int, to: Int): Pair<Int, EditLines> {
    val (start, lines) = touchedLines(text, from, to)
    val limit = 20_000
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

/** What a key or a command makes of them, the same on every client. Null leaves the key its own meaning. */
internal fun editLines(action: String, lines: EditLines, tab: Int = 4): EditLines? {
    val parts = JSONObject().put("before", lines.before).put("selected", lines.selected).put("after", lines.after)
    val answer = JSONObject(call(JSONObject().put("op", "edit").put("action", action)
        .put("lines", parts).put("tab", tab).toString()))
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

/** The texts of open tabs with what the editor knows of them, above all their undo history. It stays in memory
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

/** Interval tree over parser ranges. A long outer quote or code block can start
 * far above the viewport, so a binary search on start offsets alone is insufficient. */
class MarkIndex<T : MarkRange>(ranges: List<T>) {
    private val entries = if ((1 until ranges.size).all { ranges[it - 1].start <= ranges[it].start })
        ranges else ranges.sortedBy { it.start }
    private val maxEnd = IntArray(entries.size)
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
