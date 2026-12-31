package app.sanukite

import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Paint
import android.graphics.Rect
import android.graphics.RectF
import android.graphics.Typeface
import android.os.Build
import android.text.Layout
import android.text.SpannableStringBuilder
import android.text.Spanned
import android.text.StaticLayout
import android.text.TextPaint
import android.text.style.CharacterStyle
import android.text.style.ForegroundColorSpan
import android.text.style.LeadingMarginSpan
import android.text.style.LineBackgroundSpan
import android.text.style.RelativeSizeSpan
import android.text.style.ReplacementSpan
import android.text.style.StrikethroughSpan
import android.text.style.StyleSpan
import android.text.style.SuperscriptSpan
import android.text.style.TypefaceSpan
import androidx.compose.runtime.*
import kotlinx.coroutines.CancellationException
import kotlin.math.ceil

/* The reading view changes only how the source is measured and drawn. Every character stays in the
 * buffer, so links, the outline, the selection and the undo history keep their offsets. */

/** A part of the text of a cell with a [look] of its own, or one that leads to a note or a file ([target]) or to the web. */
data class CellPiece(val text: String, val look: List<String>, val target: String? = null, val web: String? = null) {
    val leads get() = target != null || web != null
}
/** The [pieces] make up the text. A cell without looks and links has none. */
data class TableCell(val text: String, val pieces: List<CellPiece> = emptyList())
/** [ends] are the places behind the text of every cell in the source. */
class NoteTable(override val start: Int, override val end: Int, val align: List<String>,
                val rows: List<List<TableCell>>, val ends: List<List<Int>> = emptyList()) : MarkRange

internal fun String.lineStart(at: Int) = if (at == 0) 0 else lastIndexOf('\n', at - 1) + 1
internal fun String.lineEnd(at: Int) = indexOf('\n', at).let { if (it < 0) length else it }

/** Kinds of the parser that say how a line is laid out. Live preview draws some of them in its own way. */
fun inlineStyle(kind: String) = kind != "bullet" && kind != "number" && kind != "rule" && kind != "block" &&
    kind != "footnote" && kind != "continued" && !kind.startsWith("item") && !kind.startsWith("code-") &&
    !kind.startsWith("callout-")

private val CALLOUTS = listOf("blue", "teal", "green", "orange", "red", "purple", "gray").map { "callout-$it" }

/** The ground and the title of every callout, each with its colour. One inside another gets a ground further in. */
private fun calloutMarks(text: String, spans: List<Span>): List<Span> {
    val callouts = spans.filter { it.kind in CALLOUTS }
    var tone = ""
    return spans.mapNotNull { span ->
        when (span.kind) {
            "callout-title" -> Span("title-$tone", span.start, span.end)
            in CALLOUTS -> {
                tone = span.kind.removePrefix("callout-")
                val around = callouts.count { it !== span && it.start <= span.start && it.end >= span.end }
                Span("callout$around-$tone", text.lineStart(span.start), text.lineEnd((span.end - 1).coerceAtLeast(span.start)))
            }
            else -> null
        }
    }.filter { it.start < it.end }
}
/** The words of a callout are no quotation. */
private fun quotes(span: Span, callouts: List<Span>) = callouts.none { it.start <= span.start && span.start < it.end }

/** Everything the reading view paints outside of tables, with layout given for whole lines. */
fun readingMarks(text: String, spans: List<Span>, hidden: List<Span>, links: List<NoteLink>,
                 tables: List<NoteTable>): List<Span> {
    val covered = MarkIndex(tables)
    val result = ArrayList<Span>(spans.size + hidden.size)
    fun add(kind: String, start: Int, end: Int) { if (start < end) result.add(Span(kind, start, end)) }
    fun line(kind: String, at: Int, end: Int = at) = add(kind, text.lineStart(at), text.lineEnd(end))
    val callouts = spans.filter { it.kind in CALLOUTS }
    result.addAll(calloutMarks(text, spans))
    for (span in spans) {
        if (covered.at(span.start) != null) continue
        when (span.kind) {
            "callout-title", in CALLOUTS -> Unit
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
                if (quotes(span, callouts)) result.add(span)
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
    val callouts = spans.filter { it.kind in CALLOUTS }
    result.addAll(calloutMarks(text, spans))
    for (span in spans) when (span.kind) {
        "bullet", "rule", "block", "footnote" -> result.add(span)
        "task" -> {
            result.add(span)
            val box = (span.end - 3).coerceAtLeast(span.start)
            boxes.add(box)
            add(if (text.getOrNull(span.end - 2) != ' ') "checked" else "unchecked", box, span.end)
        }
        "quote" -> {
            if (quotes(span, callouts)) result.add(span)
            add("inset", text.lineStart(span.start), text.lineEnd((span.end - 1).coerceAtLeast(span.start)))
        }
        else -> if (inlineStyle(span.kind) || span.kind.startsWith("code-")) result.add(span)
    }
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

/** Widths of the columns. When they do not fit, the widest ones wrap first. Too many columns for the page share it, so
 *  that their words break, or stay as wide as the [narrowest] one when they do not [share]. */
fun fitColumns(wanted: List<Int>, available: Int, narrowest: Int, share: Boolean = true): List<Int> {
    if (wanted.sum() <= available) return wanted
    var limit = wanted.maxOrNull() ?: return wanted
    while (limit > narrowest && wanted.sumOf { minOf(it, limit) } > available) limit -= 2
    val fitted = wanted.map { minOf(it, limit) }
    val total = fitted.sum()
    return if (total <= available || !share) fitted else fitted.map { (it.toLong() * available / total).toInt().coerceAtLeast(1) }
}

/** What the measures of a table depend on, apart from the font. One that [shrinks] becomes smaller as a whole, and is cut
 *  at the edge of the page, where its columns would get too narrow. */
internal data class TableLook(val align: List<String>, val rows: List<List<TableCell>>, val width: Int, val shrinks: Boolean = false)

/** The cells of a table, measured once for all of its rows. */
internal class TableLayout(private val look: TableLook, base: TextPaint, private val code: Typeface) {
    /** A link in a cell. Its colour can change without a new measure. */
    private inner class Link(private val piece: CellPiece) : CharacterStyle() {
        override fun updateDrawState(paint: TextPaint) {
            ink?.let { paint.color = it(piece) }
            paint.isUnderlineText = true
        }
    }
    private var ink: ((CellPiece) -> Int)? = null
    private val padding = (8 * base.density).toInt().coerceAtLeast(1)
    private val head = TextPaint(base).apply { typeface = Typeface.create(base.typeface, Typeface.BOLD) }
    private val body = TextPaint(base)
    private val columns: List<Int>
    private val cells: List<List<StaticLayout>>
    private val zoom: Float
    val width: Int
    init {
        fun paint(row: Int) = if (row == 0) head else body
        val texts = look.rows.map { row -> look.align.indices.map { column -> row.getOrNull(column)?.let { words(it) } ?: "" } }
        val wanted = look.align.indices.map { column ->
            texts.indices.maxOf { row -> ceil(Layout.getDesiredWidth(texts[row][column], paint(row))).toInt() } + padding * 2 + 1
        }
        columns = fitColumns(wanted, look.width, (72 * base.density).toInt(), share = !look.shrinks)
        val total = columns.sum()
        zoom = if (look.shrinks) (look.width / total.toFloat()).coerceIn(.6f, 1f) else 1f
        width = if (look.shrinks) (total * zoom).toInt().coerceAtMost(look.width) else total
        cells = texts.mapIndexed { row, line ->
            look.align.mapIndexed { column, align ->
                val text = line[column]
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
    private fun words(cell: TableCell): CharSequence {
        if (cell.pieces.isEmpty()) return cell.text.trim()
        val words = SpannableStringBuilder()
        for (piece in cell.pieces) {
            if (piece.text.isEmpty()) continue
            val start = words.length
            words.append(piece.text)
            fun mark(span: Any) = words.setSpan(span, start, words.length, Spanned.SPAN_EXCLUSIVE_EXCLUSIVE)
            for (kind in piece.look) when (kind) {
                "strong" -> mark(StyleSpan(Typeface.BOLD))
                "italic" -> mark(StyleSpan(Typeface.ITALIC))
                "strike" -> mark(StrikethroughSpan())
                "code" -> mark(TypefaceSpan(code))
            }
            if (piece.leads) mark(Link(piece))
        }
        return words
    }
    fun height(row: Int) = ceil((cells[row].maxOf { it.height } + padding * 2) * zoom).toInt()
    fun words(row: Int) = look.rows[row].joinToString(", ") { it.text.trim() }
    /** The column at a place, or the nearest one. */
    fun columnAt(x: Int): Int {
        var edge = 0f
        for ((column, width) in columns.withIndex()) {
            edge += width * zoom
            if (x < edge) return column
        }
        return columns.lastIndex
    }
    /** The link at a place of a row, counted from its corner. */
    fun linkAt(row: Int, x: Int, y: Int): CellPiece? {
        if (x !in 0 until width) return null
        val column = columnAt(x)
        val cell = cells[row][column]
        val across = x / zoom - columns.take(column).sum() - padding
        val down = (y / zoom).toInt() - padding
        if (down !in 0 until cell.height) return null
        val line = cell.getLineForVertical(down)
        if (across < cell.getLineLeft(line) || across > cell.getLineRight(line)) return null
        var at = cell.getOffsetForHorizontal(line, across)
        // This is the nearest place between two letters. The letter that was hit can stand before it.
        if (at > cell.getLineStart(line) && cell.getPrimaryHorizontal(at) > across) at--
        return look.rows[row].getOrNull(column)?.pieces?.pieceAt(at)?.takeIf { it.leads }
    }
    /** [ink] is the colour of a link. */
    fun draw(canvas: Canvas, row: Int, bottom: Int, ink: (CellPiece) -> Int) {
        this.ink = ink
        val side = columns.sum().toFloat()
        if (side * zoom > width + 1) canvas.clipRect(0f, 0f, width.toFloat(), bottom.toFloat())
        if (zoom < 1f) canvas.scale(zoom, zoom)
        val line = Paint(body).apply { alpha = LINE; strokeWidth = (body.density).coerceAtLeast(1f) }
        val end = bottom / zoom
        if (row == 0) {
            canvas.drawRect(0f, 0f, side, end, Paint(body).apply { alpha = 18 })
            canvas.drawLine(0f, 0f, side, 0f, line)
        }
        canvas.drawLine(0f, end, side, end, line)
        canvas.drawLine(0f, 0f, 0f, end, line)
        var x = 0
        for ((column, cell) in cells[row].withIndex()) {
            val checkpoint = canvas.save()
            canvas.translate((x + padding).toFloat(), padding.toFloat())
            cell.draw(canvas)
            canvas.restoreToCount(checkpoint)
            x += columns[column]
            canvas.drawLine(x.toFloat(), 0f, x.toFloat(), end, line)
        }
    }
}

/** The piece that the letter at a place of the text belongs to. */
internal fun List<CellPiece>.pieceAt(at: Int): CellPiece? {
    var end = 0
    return if (at < 0) null else firstOrNull { end += it.text.length; at < end }
}

/** A row takes the place of its line of the source. Without a row, it is the line under the heading. */
internal class TableRowSpan(private val layout: TableLayout, val row: Int?, private val ink: (CellPiece) -> Int,
                            private val spacing: Float) : ReplacementSpan() {
    init { if (Build.VERSION.SDK_INT >= 30 && row != null) contentDescription = layout.words(row) }
    fun columnAt(x: Int) = layout.columnAt(x)
    fun linkAt(x: Int, y: Int) = row?.let { layout.linkAt(it, x, y) }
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
