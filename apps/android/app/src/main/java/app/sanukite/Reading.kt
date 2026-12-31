package app.sanukite

import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Paint
import android.graphics.Rect
import android.graphics.RectF
import android.graphics.Typeface
import android.os.Build
import android.text.Layout
import android.text.StaticLayout
import android.text.TextPaint
import android.text.style.ForegroundColorSpan
import android.text.style.LeadingMarginSpan
import android.text.style.LineBackgroundSpan
import android.text.style.RelativeSizeSpan
import android.text.style.ReplacementSpan
import android.text.style.StyleSpan
import android.text.style.SuperscriptSpan
import androidx.compose.runtime.*
import kotlinx.coroutines.CancellationException
import kotlin.math.ceil

/* The reading view changes only how the source is measured and drawn. Every character stays in the
 * buffer, so links, the outline, the selection and the undo history keep their offsets. */

/** The first link in a cell leads to a note or a file ([target]) or to the web. */
data class TableCell(val text: String, val target: String?, val web: String? = null) {
    val linked get() = target != null || web != null
}
class NoteTable(override val start: Int, override val end: Int, val align: List<String>,
                val rows: List<List<TableCell>>) : MarkRange

private fun String.lineStart(at: Int) = if (at == 0) 0 else lastIndexOf('\n', at - 1) + 1
private fun String.lineEnd(at: Int) = indexOf('\n', at).let { if (it < 0) length else it }

/** Kinds of the parser that say how a line is laid out. Live preview draws some of them in its own way. */
fun inlineStyle(kind: String) = kind != "bullet" && kind != "number" && kind != "rule" && kind != "block" &&
    kind != "footnote" && kind != "continued" && !kind.startsWith("item") && !kind.startsWith("code-") &&
    !kind.startsWith("callout-")

private val CALLOUTS = listOf("blue", "teal", "green", "orange", "red", "purple", "gray").map { "callout-$it" }

/** Everything the reading view paints outside of tables, with layout given for whole lines. */
fun readingMarks(text: String, spans: List<Span>, hidden: List<Span>, links: List<NoteLink>,
                 tables: List<NoteTable>): List<Span> {
    val covered = MarkIndex(tables)
    val result = ArrayList<Span>(spans.size + hidden.size)
    fun add(kind: String, start: Int, end: Int) { if (start < end) result.add(Span(kind, start, end)) }
    fun line(kind: String, at: Int, end: Int = at) = add(kind, text.lineStart(at), text.lineEnd(end))
    val callouts = spans.filter { it.kind.startsWith("callout-") && it.kind != "callout-title" }
    var tone = ""
    for (span in spans) {
        if (covered.at(span.start) != null) continue
        when (span.kind) {
            "callout-title" -> add("title-$tone", span.start, span.end)
            in CALLOUTS -> {
                tone = span.kind.removePrefix("callout-")
                val end = (span.end - 1).coerceAtLeast(span.start)
                val around = callouts.count { it !== span && it.start <= span.start && it.end >= span.end }
                line("callout$around-$tone", span.start, end)
            }
            "bullet", "number" -> {
                line("hang", span.start)
                if (span.kind == "bullet") result.add(span)
            }
            "task" -> {
                line("hang", span.start)
                val done = text.getOrNull(span.end - 2) != ' '
                add(if (done) "checked" else "unchecked", (span.end - 3).coerceAtLeast(span.start), span.end)
            }
            "continued" -> line("continued", span.start)
            "quote" -> {
                line("inset", span.start, (span.end - 1).coerceAtLeast(span.start))
                // The words of a callout are no quotation.
                if (callouts.none { it.start <= span.start && span.start < it.end }) result.add(span)
            }
            else -> result.add(span)
        }
    }
    hidden.filterTo(result) { covered.at(it.start) == null }
    for (link in links) if (covered.at(link.start) == null) add("underline", link.start, link.end)
    return result.sortedBy { it.start }
}

/** Everything live preview paints. Marks are kinds of their own: "hidden", the "lead" before a box, and the drawn
 *  bullets, boxes and lines. The view leaves them out where the caret is. */
fun liveMarks(text: String, spans: List<Span>, hidden: List<Span>, links: List<NoteLink>): List<Span> {
    val result = ArrayList<Span>(spans.size + hidden.size)
    fun add(kind: String, start: Int, end: Int) { if (start < end) result.add(Span(kind, start, end)) }
    val headings = MarkIndex(spans.filter { it.kind.startsWith("heading") })
    val boxes = HashSet<Int>()
    // The kind of a callout and the name of a footnote mean something, so they stay.
    val plain = mutableListOf<Span>()
    for (span in spans) when (span.kind) {
        "bullet", "rule", "block" -> result.add(span)
        "footnote" -> plain.add(span)
        "callout-title" -> {
            val open = text.lastIndexOf("[!", span.start)
            val close = text.indexOf(']', open.coerceAtLeast(0))
            if (open >= text.lineStart(span.start) && close >= 0) plain.add(Span("sign", open, close + 1))
        }
        "task" -> {
            result.add(span)
            val box = (span.end - 3).coerceAtLeast(span.start)
            boxes.add(box)
            add(if (text.getOrNull(span.end - 2) != ' ') "checked" else "unchecked", box, span.end)
        }
        "quote" -> {
            result.add(span)
            add("inset", text.lineStart(span.start), text.lineEnd((span.end - 1).coerceAtLeast(span.start)))
        }
        else -> if (inlineStyle(span.kind)) result.add(span)
    }
    val kept = MarkIndex(plain)
    for (mark in hidden) {
        var start = mark.start
        var end = mark.end
        val line = text.lineStart(start)
        // The indentation of a line stays as it was written.
        if (start == line) while (start < end && (text[start] == ' ' || text[start] == '\t')) start++
        if (end in boxes) {
            val bullet = text.lastIndexOfAny(charArrayOf('-', '*', '+'), end - 1)
            if (bullet >= start) {
                add("lead", bullet, end)
                end = bullet
            }
        }
        // A heading can have its mark on a line of its own. Without it, that line would be empty.
        if (start < end && start == line && (text[start] == '=' || text[start] == '-') && headings.at(start) != null) continue
        kept.forEach(start, end) { end = minOf(end, it.start) }
        add("hidden", start, end)
    }
    for (link in links) add("underline", link.start, link.end)
    return result.sortedBy { it.start }
}

/** The share of the text colour, of 255, that a line of a table or a rule has. It gives a contrast of 3:1 on both pages. */
private const val LINE = 140

/** Leaves out a delimiter without taking it from the text. */
internal class HiddenSpan : ReplacementSpan() {
    override fun getSize(paint: Paint, text: CharSequence, start: Int, end: Int, fm: Paint.FontMetricsInt?) = 0
    override fun draw(canvas: Canvas, text: CharSequence, start: Int, end: Int, x: Float,
                      top: Int, y: Int, bottom: Int, paint: Paint) = Unit
}

/** Draws something else in the place of a marker. With [keeps], it is no narrower than the source, so that the line
 *  does not jump when the marker shows. */
internal class GlyphSpan(private val glyph: String, private val keeps: Boolean = false) : ReplacementSpan() {
    override fun getSize(paint: Paint, text: CharSequence, start: Int, end: Int, fm: Paint.FontMetricsInt?): Int {
        val own = paint.measureText(glyph)
        return ceil(if (keeps) maxOf(own, paint.measureText(text, start, end)) else own).toInt()
    }
    override fun draw(canvas: Canvas, text: CharSequence, start: Int, end: Int, x: Float,
                      top: Int, y: Int, bottom: Int, paint: Paint) =
        canvas.drawText(glyph, x + (getSize(paint, text, start, end, null) - paint.measureText(glyph)) / 2, y.toFloat(), paint)
}

internal class RuleSpan(private val width: () -> Int, private val thickness: Float) : ReplacementSpan() {
    override fun getSize(paint: Paint, text: CharSequence, start: Int, end: Int, fm: Paint.FontMetricsInt?) = 1
    override fun draw(canvas: Canvas, text: CharSequence, start: Int, end: Int, x: Float,
                      top: Int, y: Int, bottom: Int, paint: Paint) {
        val line = Paint(paint).apply { alpha = LINE; strokeWidth = thickness }
        val middle = (top + bottom) / 2f
        canvas.drawLine(x, middle, width().toFloat(), middle, line)
    }
}

/** The colour of a piece of code on a light or a dark page. Every client uses the same ones. */
internal fun codeColor(kind: String, dark: Boolean): Int? = when (kind) {
    "code-keyword" -> if (dark) 0xFFD6A5EF else 0xFF8A2FA8
    "code-string", "code-added" -> if (dark) 0xFFA3D39C else 0xFF2B6A2B
    "code-comment" -> if (dark) 0xFF9AA7A1 else 0xFF5C6763
    "code-number" -> if (dark) 0xFFF0B37E else 0xFF8F4300
    "code-name" -> if (dark) 0xFF92C1F5 else 0xFF1D5A9E
    "code-removed" -> if (dark) 0xFFFF9D94 else 0xFFB3261E
    else -> null
}?.toInt()

/** What draws the kinds that stand for something in the source. In a [live] preview the source can come back. */
internal fun readingSpans(kind: String, accent: Int, dark: Boolean, density: Float, live: Boolean, room: () -> Int): List<Any>? {
    fun dp(value: Int) = (value * density).toInt()
    return when (kind) {
        "hidden", "lead" -> listOf(HiddenSpan())
        "bullet" -> listOf(GlyphSpan("•", live))
        "unchecked" -> listOf(GlyphSpan("☐", live), ForegroundColorSpan(accent))
        "checked" -> listOf(GlyphSpan("☑\uFE0E", live), ForegroundColorSpan(accent))
        "footnote" -> listOf(RelativeSizeSpan(.75f), SuperscriptSpan(), ForegroundColorSpan(accent))
        "rule" -> listOf(RuleSpan(room, density))
        "block" -> listOf(BlockSpan(0x2283A595, dp(10)))
        "hang" -> listOf(LeadingMarginSpan.Standard(0, dp(14)))
        "continued" -> listOf(LeadingMarginSpan.Standard(dp(14)))
        "inset" -> listOf(LeadingMarginSpan.Standard(dp(16)))
        "item1", "item2", "item3", "item4", "item5", "item6" -> listOf(LeadingMarginSpan.Standard(dp(20)))
        else -> if (kind.startsWith("title-")) {
            calloutColor(kind.removePrefix("title-"), dark)?.let { listOf(ForegroundColorSpan(it), StyleSpan(Typeface.BOLD)) }
        } else if (kind.startsWith("callout")) {
            val depth = kind.removePrefix("callout").substringBefore('-').toIntOrNull() ?: 0
            calloutColor(kind.substringAfter('-'), dark)?.let { listOf(CalloutSpan(it, dp(16) * depth, dp(3))) }
        } else codeColor(kind, dark)?.let { listOf(ForegroundColorSpan(it)) }
    }
}

/** One background behind all lines of a code block. */
internal class BlockSpan(private val color: Int, private val margin: Int) : LineBackgroundSpan, LeadingMarginSpan {
    override fun getLeadingMargin(first: Boolean) = margin
    override fun drawLeadingMargin(canvas: Canvas, paint: Paint, x: Int, dir: Int, top: Int, baseline: Int, bottom: Int,
                                   text: CharSequence, start: Int, end: Int, first: Boolean, layout: Layout) = Unit
    override fun drawBackground(canvas: Canvas, paint: Paint, left: Int, right: Int, top: Int, baseline: Int,
                                bottom: Int, text: CharSequence, start: Int, end: Int, line: Int) {
        val before = paint.color
        paint.color = color
        canvas.drawRect(left.toFloat(), top.toFloat(), right.toFloat(), bottom.toFloat(), paint)
        paint.color = before
    }
}

/** The editor multiplies the height of every line. A picture or a row of a table asks for less, to come out whole. */
private fun Paint.FontMetricsInt.hold(height: Int, spacing: Float) {
    ascent = -ceil(height / spacing.coerceAtLeast(1f)).toInt()
    top = ascent
    descent = 0
    bottom = 0
}

/** [width] is the one that the note asks for, in dp. */
internal class NotePicture(val link: NoteLink, val bitmap: Bitmap, val width: Int? = null)

/** The width at the end of `![[picture.png|200]]` or `![name|200x100](picture.png)`. The height follows from the picture. */
internal fun pictureWidth(link: String): Int? =
    Regex("\\|\\s*(\\d{1,4})(?:x\\d{1,4})?\\s*(?:\\]\\]$|\\]\\()").find(link)?.groupValues?.get(1)?.toInt()?.takeIf { it > 0 }

internal class PictureSpan(val picture: NotePicture, available: Int, density: Float, private val spacing: Float) : ReplacementSpan() {
    private val width: Int
    private val height: Int
    init {
        val bitmap = picture.bitmap
        val room = available / bitmap.width.toFloat()
        val scale = if (picture.width != null) minOf(picture.width * density / bitmap.width, room)
            else minOf(density, room, 320 * density / bitmap.height)
        width = (bitmap.width * scale).toInt().coerceAtLeast(1)
        height = (bitmap.height * scale).toInt().coerceAtLeast(1)
        if (Build.VERSION.SDK_INT >= 30) contentDescription = picture.link.target
    }
    override fun getSize(paint: Paint, text: CharSequence, start: Int, end: Int, fm: Paint.FontMetricsInt?): Int {
        fm?.hold(height, spacing)
        return width
    }
    override fun draw(canvas: Canvas, text: CharSequence, start: Int, end: Int, x: Float,
                      top: Int, y: Int, bottom: Int, paint: Paint) {
        val area = RectF(x, top.toFloat(), x + width, (top + height).toFloat())
        canvas.drawBitmap(picture.bitmap, Rect(0, 0, picture.bitmap.width, picture.bitmap.height), area,
            Paint(Paint.FILTER_BITMAP_FLAG))
    }
}

/** Widths of the columns. When they do not fit, the widest ones wrap first. */
fun fitColumns(wanted: List<Int>, available: Int, narrowest: Int): List<Int> {
    if (wanted.sum() <= available) return wanted
    var limit = wanted.maxOrNull() ?: return wanted
    while (limit > narrowest && wanted.sumOf { minOf(it, limit) } > available) limit -= 2
    val fitted = wanted.map { minOf(it, limit) }
    val total = fitted.sum()
    // Too many columns for this screen share it, and their words break.
    return if (total <= available) fitted else fitted.map { (it.toLong() * available / total).toInt().coerceAtLeast(1) }
}

/** What the measures of a table depend on, apart from the font. */
internal data class TableLook(val align: List<String>, val rows: List<List<TableCell>>, val width: Int)

/** The cells of a table, measured once for all of its rows. */
internal class TableLayout(private val table: NoteTable, available: Int, base: TextPaint) {
    private val padding = (8 * base.density).toInt().coerceAtLeast(1)
    private val head = TextPaint(base).apply { typeface = Typeface.create(base.typeface, Typeface.BOLD) }
    private val body = TextPaint(base)
    private val columns: List<Int>
    private val cells: List<List<StaticLayout>>
    val width get() = columns.sum()
    init {
        fun paint(row: Int) = if (row == 0) head else body
        val wanted = table.align.indices.map { column ->
            table.rows.indices.maxOf { row ->
                val text = table.rows[row].getOrNull(column)?.text?.trim().orEmpty()
                ceil(Layout.getDesiredWidth(text, paint(row))).toInt()
            } + padding * 2 + 1
        }
        columns = fitColumns(wanted, available, (72 * base.density).toInt())
        cells = table.rows.mapIndexed { row, line ->
            table.align.mapIndexed { column, align ->
                val text = line.getOrNull(column)?.text?.trim().orEmpty()
                val space = (columns[column] - padding * 2).coerceAtLeast(1)
                StaticLayout.Builder.obtain(text, 0, text.length, paint(row), space).setIncludePad(false)
                    .setAlignment(when (align) {
                        "center" -> Layout.Alignment.ALIGN_CENTER
                        "right" -> Layout.Alignment.ALIGN_OPPOSITE
                        else -> Layout.Alignment.ALIGN_NORMAL
                    }).build()
            }
        }
    }
    fun height(row: Int) = cells[row].maxOf { it.height } + padding * 2
    fun words(row: Int) = table.rows[row].joinToString(", ") { it.text.trim() }
    fun cellAt(row: Int, x: Int): TableCell? {
        var edge = 0
        for ((column, width) in columns.withIndex()) {
            edge += width
            if (x < edge) return table.rows[row].getOrNull(column)
        }
        return null
    }
    /** [ink] is the colour of a cell with a link. */
    fun draw(canvas: Canvas, row: Int, bottom: Int, ink: (TableCell) -> Int) {
        val line = Paint(body).apply { alpha = LINE; strokeWidth = (body.density).coerceAtLeast(1f) }
        val end = bottom.toFloat()
        if (row == 0) {
            canvas.drawRect(0f, 0f, width.toFloat(), end, Paint(body).apply { alpha = 18 })
            canvas.drawLine(0f, 0f, width.toFloat(), 0f, line)
        }
        canvas.drawLine(0f, end, width.toFloat(), end, line)
        canvas.drawLine(0f, 0f, 0f, end, line)
        var x = 0
        for ((column, cell) in cells[row].withIndex()) {
            val checkpoint = canvas.save()
            canvas.translate((x + padding).toFloat(), padding.toFloat())
            val link = table.rows[row].getOrNull(column)?.takeIf { it.linked }
            val color = cell.paint.color
            cell.paint.color = if (link != null) ink(link) else color
            cell.paint.isUnderlineText = link != null
            cell.draw(canvas)
            cell.paint.color = color
            cell.paint.isUnderlineText = false
            canvas.restoreToCount(checkpoint)
            x += columns[column]
            canvas.drawLine(x.toFloat(), 0f, x.toFloat(), end, line)
        }
    }
}

/** A row takes the place of its line of the source. Without a row, it is the line under the heading. */
internal class TableRowSpan(private val layout: TableLayout, private val row: Int?, private val ink: (TableCell) -> Int,
                            private val spacing: Float) : ReplacementSpan() {
    init { if (Build.VERSION.SDK_INT >= 30 && row != null) contentDescription = layout.words(row) }
    fun cellAt(x: Int) = row?.let { layout.cellAt(it, x) }
    override fun getSize(paint: Paint, text: CharSequence, start: Int, end: Int, fm: Paint.FontMetricsInt?): Int {
        fm?.hold(row?.let(layout::height) ?: 1, spacing)
        return if (row == null) 0 else layout.width
    }
    override fun draw(canvas: Canvas, text: CharSequence, start: Int, end: Int, x: Float,
                      top: Int, y: Int, bottom: Int, paint: Paint) {
        if (row == null) return
        val checkpoint = canvas.save()
        canvas.translate(x, top.toFloat())
        layout.draw(canvas, row, bottom - top, ink)
        canvas.restoreToCount(checkpoint)
    }
}

/** The line of the source for every row, the one under the heading included. */
internal fun tableLines(text: CharSequence, table: MarkRange): List<IntRange> {
    val lines = mutableListOf<IntRange>()
    var start = table.start
    while (start < table.end) {
        var end = start
        while (end < table.end && text[end] != '\n') end++
        if (end > start) lines.add(start until end)
        start = end + 1
    }
    return lines
}

/** What a reading view shows in the place of links, and the text that the links stand in. */
internal class Drawn<T>(val revision: Long, val items: List<T>)

/** Loads for every text that was read. Until then the result still belongs to the text before. */
@Composable
internal fun <T> drawnFor(d: Desk, vararg changes: Any?, load: suspend (String, Structure) -> List<T>): Drawn<T> {
    val parsed = d.structure
    if (d.mode != Mode.READ && d.mode != Mode.SPLIT || d.annotationsReady && parsed.targets.isEmpty()) return Drawn(d.revision, emptyList())
    return key(d.vaultName, d.note.path) {
        var drawn by remember { mutableStateOf(Drawn<T>(-1, emptyList())) }
        LaunchedEffect(d.revision, d.annotationsReady, *changes) {
            if (!d.annotationsReady) return@LaunchedEffect
            val revision = d.revision
            val items = try { load(d.source, parsed) }
            catch (cancel: CancellationException) { throw cancel }
            catch (_: Exception) { emptyList() }
            drawn = Drawn(revision, items)
        }
        drawn
    }
}

/** Pictures of the note in the Vault. A remote address is never loaded. */
@Composable
internal fun readingPictures(d: Desk): Drawn<NotePicture> =
    drawnFor(d, d.syncRevision, d.scanningFolder) { text, parsed -> d.pictures(text, parsed) }
