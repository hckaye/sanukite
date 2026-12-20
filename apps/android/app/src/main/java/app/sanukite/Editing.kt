package app.sanukite

const val LONG_NOTE = 64_000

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
