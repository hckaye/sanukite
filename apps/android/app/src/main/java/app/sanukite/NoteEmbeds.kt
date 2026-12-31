package app.sanukite

import android.graphics.Canvas
import android.graphics.Paint
import android.graphics.Typeface
import android.os.Build
import android.text.Layout
import android.text.SpannableStringBuilder
import android.text.Spanned
import android.text.StaticLayout
import android.text.TextPaint
import android.text.TextUtils
import android.text.style.ForegroundColorSpan
import android.text.style.ReplacementSpan
import android.text.style.StyleSpan
import androidx.compose.runtime.Composable

@Composable
internal fun readingEmbeds(d: Desk): Drawn<NoteEmbed> =
    drawnFor(d, d.syncRevision, d.indexing, d.scanningFolder) { text, parsed -> d.noteEmbeds(d.note.path, text, parsed) }

/** A text as another note shows it: without marks and properties, and with what the reading view paints at the places
 *  that are left. */
internal class Excerpt(val text: String, val marks: List<Span>, val tables: List<NoteTable>)

/** What a person called a picture or a note that is embedded, or its target. */
internal fun embedName(text: String, link: NoteLink): Pair<Int, Int> {
    fun until(start: Int, vararg ends: Char) = start to text.indexOfAny(ends, start).let { if (it < 0 || it > link.end) link.end else it }
    if (text.startsWith("![[", link.start)) return until(link.start + 3, '|', ']')
    val name = until(link.start + 2, ']')
    return if (name.first < name.second || !text.startsWith("(", name.second + 1)) name else until(name.second + 2, ')', ' ')
}

internal fun excerpt(text: String, parsed: Structure): Excerpt {
    val tables = MarkIndex(parsed.tables)
    val cuts = ArrayList<Pair<Int, Int>>()
    // The end of a line whose only words go. Its break goes with it.
    fun after(end: Int) = if (end < text.length) end + 1 else end
    for (mark in parsed.reading) when (mark.kind) {
        "properties" -> cuts.add(mark.start to after(text.lineEnd(mark.end)))
        "hidden" -> cuts.add(mark.start to
            if (mark.start == text.lineStart(mark.start) && mark.end == text.lineEnd(mark.end)) after(mark.end) else mark.end)
    }
    // A picture or a note inside this one stays a link.
    for (link in parsed.targets + parsed.web) if (text.startsWith("!", link.start) && tables.at(link.start) == null) {
        val (start, end) = embedName(text, link)
        cuts.add(link.start to start)
        cuts.add(end to link.end)
    }
    val kept = StringBuilder()
    // Where every kept part began, and how many letters went before it.
    val from = ArrayList<Int>()
    val gone = ArrayList<Int>()
    var at = 0
    for ((start, end) in cuts.sortedBy { it.first }) {
        if (start > at) { from.add(at); gone.add(at - kept.length); kept.append(text, at, start) }
        at = maxOf(at, end)
    }
    from.add(at)
    gone.add(at - kept.length)
    kept.append(text, at, text.length)
    val first = kept.indexOfFirst { it != '\n' }.coerceAtLeast(0)
    val words = kept.substring(first).trimEnd()
    fun place(old: Int): Int {
        val part = from.binarySearch(old).let { if (it >= 0) it else -it - 2 }
        if (part < 0) return 0
        // A place in a part that went is where the next one begins.
        val next = if (part + 1 < from.size) from[part + 1] - gone[part + 1] else kept.length
        return (minOf(old - gone[part], next) - first).coerceIn(0, words.length)
    }
    return Excerpt(words, parsed.reading.mapNotNull { mark ->
        if (mark.kind == "hidden" || mark.kind == "properties") null
        else Span(mark.kind, place(mark.start), place(mark.end)).takeIf { it.start < it.end }
    }, parsed.tables.map { NoteTable(place(it.start), place(it.end), it.align, it.rows) }.filter { it.start < it.end })
}

/** Only affects measurement and drawing. The EditText buffer keeps its source and offsets. */
internal class NoteEmbedSpan(val note: NoteEmbed, private val width: Int, base: TextPaint, accent: Int, muted: Int,
                             code: Typeface, lineSpacing: Float) : ReplacementSpan() {
    private val inset = (12 * base.density).toInt().coerceAtLeast(1)
    private val stripe = Paint().apply { color = accent }
    private val layout: StaticLayout
    init {
        val body = SpannableStringBuilder(note.link.target)
        fun mark(span: Any, start: Int, end: Int) = body.setSpan(span, start, end, Spanned.SPAN_EXCLUSIVE_EXCLUSIVE)
        mark(ForegroundColorSpan(accent), 0, body.length)
        mark(StyleSpan(Typeface.BOLD), 0, body.length)
        val room = (width - inset * 2).coerceAtLeast(1)
        var drawn: Layout? = null
        val shown = note.excerpt
        val words = shown?.text ?: note.text.trimEnd()
        if (words.isNotBlank()) {
            body.append('\n')
            val start = body.length
            body.append(words)
            if (shown != null) {
                val pen = Pen(accent, muted, code, lightInk(base.color), base.density, live = false, { drawn }) { room }
                for (part in shown.marks) pen.spans(part.kind)?.forEach { mark(it, start + part.start, start + part.end) }
                val marks = MarkIndex(shown.marks)
                for (table in shown.tables) {
                    val free = (room - marks.margin(table.start) * base.density).toInt().coerceAtLeast(1)
                    val cells = TableLayout(TableLook(table.align, table.rows, free, shrinks = true), base, code)
                    for ((line, range) in tableLines(words, table).withIndex()) {
                        val row = if (line == 0) 0 else line - 1
                        mark(TableRowSpan(cells, row.takeIf { line != 1 && it < table.rows.size }, { accent }, lineSpacing),
                            start + range.first, start + range.last + 1)
                    }
                }
                // The last line has no room below it, and a row of a table would be cut there.
                if (shown.tables.any { it.end == words.length }) body.append('\n')
            }
        }
        if (note.truncated) body.append('\n').append('…')
        if (Build.VERSION.SDK_INT >= 30) contentDescription = body.toString()
        layout = StaticLayout.Builder.obtain(body, 0, body.length, TextPaint(base), room)
            .setAlignment(Layout.Alignment.ALIGN_NORMAL).setLineSpacing(0f, lineSpacing)
            .setIncludePad(false).setMaxLines(16).setEllipsize(TextUtils.TruncateAt.END).build()
        drawn = layout
    }
    override fun getSize(paint: Paint, text: CharSequence, start: Int, end: Int, fm: Paint.FontMetricsInt?): Int {
        fm?.let {
            it.ascent = -layout.height - inset
            it.top = it.ascent
            it.descent = inset
            it.bottom = it.descent
        }
        return width
    }
    override fun draw(canvas: Canvas, text: CharSequence, start: Int, end: Int, x: Float,
                      top: Int, y: Int, bottom: Int, paint: Paint) {
        val checkpoint = canvas.save()
        try {
            canvas.translate(x, top + inset.toFloat())
            canvas.drawRect(0f, 0f, (inset / 4f).coerceAtLeast(1f), layout.height.toFloat(), stripe)
            canvas.translate(inset.toFloat(), 0f)
            layout.draw(canvas)
        } finally { canvas.restoreToCount(checkpoint) }
    }
}
