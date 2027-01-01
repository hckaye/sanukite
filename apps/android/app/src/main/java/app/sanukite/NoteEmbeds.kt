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
internal class Excerpt(val text: String, val marks: List<Span>, val tables: List<NoteTable>) {
    /** The formulas in the cells of its tables. */
    val formulas by lazy { tables.flatMap { it.formulas }.distinct().take(MOST_CELL_FORMULAS) }
}

internal fun excerpt(text: String, parsed: Structure): Excerpt {
    // Each part that goes, and the letters that stand there instead.
    val cuts = ArrayList<Pair<Int, Int>>()
    val letters = HashMap<Int, String>()
    // The end of a line whose only words go. Its break goes with it.
    fun after(end: Int) = if (end < text.length) end + 1 else end
    // A formula looks like code here, without its signs.
    val formulas = parsed.math.mapNotNull { formula ->
        insideFormula(text, formula)?.also {
            cuts.add(formula.start to it.first)
            cuts.add(it.second to formula.end)
        }
    }
    for (mark in parsed.reading) when (mark.kind) {
        "properties" -> cuts.add(mark.start to after(text.lineEnd(mark.end)))
        "gone" -> cuts.add(mark.start to mark.end)
        // A picture or a note inside this one stays a link with its name.
        "tail" -> cuts.add(mark.start to mark.end)
        "hidden" -> cuts.add(mark.start to
            if (mark.start == text.lineStart(mark.start) && mark.end == text.lineEnd(mark.end)) after(mark.end) else mark.end)
        else -> lettersOf(mark.kind)?.let {
            cuts.add(mark.start to mark.end)
            letters[mark.start] = it
        }
    }
    val kept = StringBuilder()
    // Where every kept part began, and how many letters went before it.
    val from = ArrayList<Int>()
    val gone = ArrayList<Int>()
    var at = 0
    for ((start, end) in cuts.sortedBy { it.first }) {
        if (start > at) { from.add(at); gone.add(at - kept.length); kept.append(text, at, start) }
        if (end > at) letters[start]?.let { kept.append(it) }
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
    val looks = parsed.reading.filter { it.kind !in setOf("hidden", "tail", "gone", "properties") && lettersOf(it.kind) == null } +
        formulas.map { Span("code", it.first, it.second) }
    return Excerpt(words, looks.map { Span(it.kind, place(it.start), place(it.end)) }.filter { it.start < it.end }, parsed.tables.map { NoteTable(place(it.start), place(it.end), it.align, it.rows) }.filter { it.start < it.end })
}

/** What stands between the dollar signs of a formula, without the lines that have nothing else. Null where there are none. */
private fun insideFormula(text: String, formula: Formula): Pair<Int, Int>? {
    var (start, end) = formula.start to formula.end
    while (start < end && text[start] == '$') start++
    while (end > start && text[end - 1] == '$') end--
    if (start == formula.start || end == formula.end || text.substring(start, end).isBlank()) return null
    val first = text.lineEnd(start)
    if (first < end && text.substring(start, first).isBlank()) start = first + 1
    val last = text.lineStart(end)
    // The marks of a quote before the last signs go with them.
    if (last > start && text.substring(last, end).all { it == '>' || it.isWhitespace() }) end = last - 1
    return if (start < end) start to end else null
}

/** Only affects measurement and drawing. The EditText buffer keeps its source and offsets. [formulas] are the pictures for
 *  the cells of its tables. */
internal class NoteEmbedSpan(val note: NoteEmbed, private val width: Int, base: TextPaint, accent: Int, muted: Int,
                             code: Typeface, lineSpacing: Float, formulas: Map<String, FormulaPicture>) : ReplacementSpan() {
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
                    val cells = TableLayout(TableLook(table.align, table.rows, free, shrinks = true, formulas), base, code)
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
