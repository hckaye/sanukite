package app.sanukite

const val LONG_NOTE = 64_000

private val listMarker = Regex("""^([ \t]*)(?:([-+*])|(\d{1,9})([.)]))[ \t]+(\[[xX ]\]([ \t]+|$))?""")

/** null lets the IME handle Enter, an empty prefix ends a list. */
internal fun listContinuation(line: String): String? {
    val match = listMarker.find(line) ?: return null
    if (line.substring(match.value.length).isBlank()) return ""
    val (indentation, bullet, number, delimiter, task) = match.destructured
    val marker = if (bullet.isNotEmpty()) bullet else (number.toInt() + 1).toString() + delimiter
    return indentation + marker + if (task.isEmpty()) " " else " [ ] "
}

internal enum class LineStyle(val prefix: String) {
    INDENT("    "), OUTDENT(""), HEADING("# "), QUOTE("> "), TASK("- [ ] "), BULLET("- "), NUMBER("1. ")
}

internal fun formatLines(block: String, style: LineStyle): String {
    val endsOnBreak = block.endsWith('\n')
    val lines = block.removeSuffix("\n").split('\n')
    val list = style == LineStyle.TASK || style == LineStyle.BULLET || style == LineStyle.NUMBER
    val remove = lines.all { line ->
        val content = line.trimStart(' ', '\t')
        when (style) {
            LineStyle.INDENT, LineStyle.OUTDENT -> false
            LineStyle.NUMBER -> listMarker.find(content)?.groups?.get(3) != null
            LineStyle.TASK -> listMarker.find(content)?.groups?.get(5) != null
            LineStyle.BULLET -> listMarker.find(content)?.let { it.groups[2] != null && it.groups[5] == null } == true
            else -> content.startsWith(style.prefix)
        }
    }
    var number = 0
    return lines.joinToString("\n", postfix = if (endsOnBreak) "\n" else "") { line ->
        when (style) {
            LineStyle.INDENT -> style.prefix + line
            LineStyle.OUTDENT -> if (line.startsWith('\t')) line.drop(1)
                else line.drop(line.take(4).takeWhile { it == ' ' }.length)
            else -> {
                val content = line.trimStart(' ', '\t')
                val indent = line.substring(0, line.length - content.length)
                val body = when {
                    list -> content.drop(listMarker.find(content)?.value?.length ?: 0)
                    remove -> content.removePrefix(style.prefix)
                    else -> content
                }
                val prefix = when {
                    remove -> ""
                    style == LineStyle.NUMBER -> (++number).toString() + ". "
                    else -> style.prefix
                }
                indent + prefix + body
            }
        }
    }
}

internal data class TextMatch(val start: Int, val number: Int, val count: Int, val previous: Int, val next: Int)

/** Keep only the two neighbouring offsets even when a large note has millions of matches. */
internal fun findText(text: String, query: String, from: Int, matchCase: Boolean): TextMatch? {
    if (query.isEmpty()) return null
    var first = -1
    var second = -1
    var last = -1
    var start = -1
    var previous = -1
    var next = -1
    var count = 0
    var number = 0
    var offset = 0
    while (offset <= text.length - query.length) {
        val at = text.indexOf(query, startIndex = offset, ignoreCase = !matchCase)
        if (at < 0) break
        count++
        if (count == 1) first = at else if (count == 2) second = at
        if (start < 0 && at >= from) {
            start = at
            number = count
            previous = last
        } else if (start >= 0 && next < 0) next = at
        last = at
        offset = at + query.length
    }
    if (count == 0) return null
    if (start < 0) return TextMatch(first, 1, count, last, if (second < 0) first else second)
    return TextMatch(start, number, count, if (previous < 0) last else previous, if (next < 0) first else next)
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

/** The replaced block of a proposal without its unchanged leading and trailing lines. */
fun replacement(before: String, after: String, limit: Int = 12_000): String {
    val old = before.split('\n')
    val new = after.split('\n')
    var start = 0
    while (start < old.size && start < new.size && old[start] == new[start]) start++
    var tail = 0
    while (tail < old.size - start && tail < new.size - start &&
        old[old.size - 1 - tail] == new[new.size - 1 - tail]) tail++
    val result = StringBuilder(tr("Changes from line {0}", start + 1)).append("\n\n")
    for ((mark, lines) in listOf("− " to old.subList(start, old.size - tail), "+ " to new.subList(start, new.size - tail))) {
        for (line in lines) {
            if (result.length > limit) return result.append(tr("… (truncated)")).toString()
            result.append(mark).append(line).append('\n')
        }
    }
    return result.toString()
}
