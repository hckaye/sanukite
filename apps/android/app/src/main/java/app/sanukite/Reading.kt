package app.sanukite

import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.Paint
import android.graphics.Path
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
import android.text.style.LineHeightSpan
import android.text.style.RelativeSizeSpan
import android.text.style.ReplacementSpan
import android.text.style.StrikethroughSpan
import android.text.style.StyleSpan
import android.text.style.SuperscriptSpan
import android.text.style.TypefaceSpan
import android.text.style.UnderlineSpan
import android.text.style.UpdateLayout
import java.util.Locale
import kotlin.math.ceil

/* The reading view changes only how the source is measured and drawn. Every character stays in the
 * buffer, so links, the outline, the selection and the undo history keep their offsets. */

/** A part of the text of a cell with a [look] of its own, or one that leads to a note or a file ([target]) or to the web. */
data class CellPiece(val text: String, val look: List<String>, val target: String? = null, val web: String? = null) {
    val leads get() = target != null || web != null
    /** The text is the source of a formula, without its signs. */
    val formula get() = "math" in look
}
/** The [pieces] make up the text. A cell without looks and links has none. */
data class TableCell(val text: String, val pieces: List<CellPiece> = emptyList())
/** [ends] are the places behind the text of every cell in the source. */
class NoteTable(override val start: Int, override val end: Int, val align: List<String>,
                val rows: List<List<TableCell>>, val ends: List<List<Int>> = emptyList()) : MarkRange {
    /** The formulas in its cells that are drawn. The others stay code. */
    val formulas by lazy {
        rows.asSequence().flatten().flatMap { it.pieces }.filter { it.formula }.map { it.text }.distinct().take(MOST_CELL_FORMULAS).toList()
    }
}
/** The view keeps up to 500 pictures of formulas, and the tables on one screen need theirs at the same time. */
internal const val MOST_CELL_FORMULAS = 100

internal fun String.lineStart(at: Int) = if (at == 0) 0 else lastIndexOf('\n', at - 1) + 1
internal fun String.lineEnd(at: Int) = indexOf('\n', at).let { if (it < 0) length else it }

/** Kinds of the parser that say how a line is laid out. Live preview draws some of them in its own way. */
fun inlineStyle(kind: String) = kind != "bullet" && kind != "number" && kind != "rule" && kind != "block" &&
    kind != "footnote" && kind != "continued" && kind != "properties" && kind != "property" &&
    kind != "comment" && kind != "titlecase" &&
    !kind.startsWith("item") && !kind.startsWith("code-") && !kind.startsWith("callout-")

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
/** The properties of a note are no code. Their first line of dashes goes, and the last one becomes a line on the page. */
private fun propertyMarks(spans: List<Span>, hidden: List<Span>): Pair<List<Span>, List<Span>> {
    val whole = spans.firstOrNull { it.kind == "properties" } ?: return spans to hidden
    return spans.filter { it.kind != "block" && it.kind != "code" || it.start != whole.start || it.end != whole.end } to hidden.map {
        if (it.start == whole.start) it.copy(kind = "spent") else if (it.end == whole.end) it.copy(kind = "rule") else it
    }
}
/** A block of code has one ground for all of its lines, so its code gets the letters alone. The fences become the edges of
 *  that ground. One behind the bullet of a list shares its line, which stays as high as it is. */
private fun codeMarks(text: String, spans: List<Span>, hidden: List<Span>): Pair<List<Span>, List<Span>> {
    val blocks = MarkIndex(spans.filter { it.kind == "block" })
    if (blocks.empty) return spans to hidden
    fun fence(mark: Span): String? {
        if (mark.kind != "hidden" || mark.start >= mark.end || text[mark.end - 1] == '\n') return null
        val block = blocks.at(mark.end - 1) ?: return null
        val line = text.lineStart(mark.end - 1)
        if (mark.end != text.lineEnd(mark.end - 1) || !(line until mark.start).all { text[it] in " \t>" }) return null
        val first = (maxOf(line, mark.start) until mark.end).firstOrNull { text[it] !in " \t>" } ?: return null
        return if (text[first] != '`' && text[first] != '~') null else if (line <= block.start) "fence" else "fence-end"
    }
    return spans.map { if (it.kind == "code" && blocks.at(it.start) != null) it.copy(kind = "mono") else it } to
        hidden.map { mark -> fence(mark)?.let { mark.copy(kind = it) } ?: mark }
}
/** The words of a callout are no quotation. */
private fun quotes(span: Span, callouts: List<Span>) = callouts.none { it.start <= span.start && span.start < it.end }

/** Around the name of what is embedded there are only signs. The [links] tell a picture, whose last signs are a "tail":
 *  words can stand there when the picture is missing. */
private fun embedMarks(embeds: List<Embed>, links: List<NoteLink>): List<Span> {
    if (embeds.isEmpty()) return emptyList()
    val targets = links.associate { it.start to it.target }
    return embeds.flatMap {
        val picture = linkExtension(targets[it.start].orEmpty()) in PREVIEW_IMAGES
        listOf(Span("hidden", it.start, it.name), Span(if (picture) "tail" else "hidden", it.nameEnd, it.end))
    }.filter { it.start < it.end }
}

/** Before the letters in the kind of a mark for the name of a character, such as `&amp;`. */
private const val LETTERS = "letters "
/** What a page shows in the place of such a name. */
internal fun letterMark(letters: String, start: Int, end: Int) =
    Span(LETTERS + letters.map { if (it.isISOControl()) ' ' else it }.joinToString(""), start, end)
internal fun lettersOf(kind: String) = if (kind.startsWith(LETTERS)) kind.substring(LETTERS.length) else null

/** Everything the reading view paints outside of tables, with layout given for whole lines. It leaves out the
 *  [comments], and shows the name of [embeds] until something else takes their place. */
fun readingMarks(text: String, all: List<Span>, left: List<Span>, links: List<NoteLink>, tables: List<NoteTable>,
                 embeds: List<Embed> = emptyList(), comments: List<Span> = emptyList()): List<Span> {
    val (spans, hidden) = propertyMarks(all, left).let { codeMarks(text, it.first, it.second) }
    val covered = MarkIndex(tables)
    val result = ArrayList<Span>(spans.size + hidden.size)
    fun add(kind: String, start: Int, end: Int) { if (start < end) result.add(Span(kind, start, end)) }
    fun line(kind: String, at: Int, end: Int = at) = add(kind, text.lineStart(at), text.lineEnd(end))
    val callouts = spans.filter { it.kind in CALLOUTS }
    result.addAll(calloutMarks(text, spans))
    for (span in spans) {
        if (covered.at(span.start) != null) continue
        when (span.kind) {
            "callout-title", "comment", in CALLOUTS -> Unit
            "titlecase" -> add("capital", span.start, span.start + 1)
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
                val last = (span.end - 1).coerceAtLeast(span.start)
                line("inset", span.start, last)
                if (quotes(span, callouts)) line("quote", span.start, last)
            }
            else -> result.add(span)
        }
    }
    (hidden + embedMarks(embeds, links)).filterTo(result) { covered.at(it.start) == null }
    for (part in comments) if (covered.at(part.start) == null) {
        val lines = part.start == text.lineStart(part.start) && (part.end == text.length || text[part.end - 1] == '\n')
        if (lines) result.addAll(goneMarks(text, part.start, part.end)) else add("hidden", part.start, part.end)
    }
    for (link in links) if (covered.at(link.start) == null) add("underline", link.start, link.end)
    return result.sortedBy { it.start }
}

/** Everything live preview paints. Marks are kinds of their own: "hidden", the "lead" before a box, and the drawn
 *  bullets, boxes and lines. The view leaves them out where the caret is. */
fun liveMarks(text: String, all: List<Span>, left: List<Span>, links: List<NoteLink>,
              embeds: List<Embed> = emptyList()): List<Span> {
    val (spans, hidden) = propertyMarks(all, left).let { codeMarks(text, it.first, it.second) }
    val result = ArrayList<Span>(spans.size + hidden.size)
    fun add(kind: String, start: Int, end: Int) { if (start < end) result.add(Span(kind, start, end)) }
    val headings = MarkIndex(spans.filter { it.kind.startsWith("heading") })
    val boxes = HashSet<Int>()
    val callouts = spans.filter { it.kind in CALLOUTS }
    result.addAll(calloutMarks(text, spans))
    for (span in spans) when (span.kind) {
        "bullet", "rule", "block", "footnote", "properties", "property", "comment" -> result.add(span)
        "titlecase" -> add("capital", span.start, span.start + 1)
        "task" -> {
            result.add(span)
            val box = (span.end - 3).coerceAtLeast(span.start)
            boxes.add(box)
            add(if (text.getOrNull(span.end - 2) != ' ') "checked" else "unchecked", box, span.end)
        }
        "quote" -> {
            val (first, last) = text.lineStart(span.start) to text.lineEnd((span.end - 1).coerceAtLeast(span.start))
            add("inset", first, last)
            if (quotes(span, callouts)) add("quote", first, last)
        }
        else -> if (inlineStyle(span.kind) || span.kind.startsWith("code-")) result.add(span)
    }
    for (mark in hidden) {
        if (mark.kind != "hidden") { result.add(mark); continue }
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
        if (start < end && start == line && (start until text.lineEnd(start)).all { text[it] in "=- \t" } && headings.at(start) != null) continue
        add("hidden", start, end)
    }
    result.addAll(embedMarks(embeds, links))
    for (link in links) add("underline", link.start, link.end)
    return result.sortedBy { it.start }
}

/** The share of the text colour, of 255, that a line of a table or a rule has. It gives a contrast of 3:1 on both pages. */
private const val LINE = 140

/** Leaves out a delimiter without taking it from the text. What it [says] is for a screen reader. */
internal class HiddenSpan(says: String? = null) : ReplacementSpan() {
    init { if (Build.VERSION.SDK_INT >= 30 && says != null) contentDescription = says }
    override fun getSize(paint: Paint, text: CharSequence, start: Int, end: Int, fm: Paint.FontMetricsInt?) = 0
    override fun draw(canvas: Canvas, text: CharSequence, start: Int, end: Int, x: Float,
                      top: Int, y: Int, bottom: Int, paint: Paint) = Unit
}

/** The colour that the text has at a place. Android gives a drawing the looks of the text, but not its colour. */
private fun Paint.inkAt(text: CharSequence, start: Int, end: Int): Paint {
    val ink = (text as? Spanned)?.getSpans(start, end, ForegroundColorSpan::class.java)?.lastOrNull() ?: return this
    return Paint(this).apply { color = ink.foregroundColor }
}

/** A letter that is written small and shown large. */
internal class CapitalSpan : ReplacementSpan() {
    private fun letter(text: CharSequence, start: Int, end: Int) = text.subSequence(start, end).toString().uppercase(Locale.ROOT)
    override fun getSize(paint: Paint, text: CharSequence, start: Int, end: Int, fm: Paint.FontMetricsInt?) =
        ceil(paint.measureText(letter(text, start, end))).toInt()
    override fun draw(canvas: Canvas, text: CharSequence, start: Int, end: Int, x: Float,
                      top: Int, y: Int, bottom: Int, paint: Paint) =
        canvas.drawText(letter(text, start, end), x, y.toFloat(), paint.inkAt(text, start, end))
}

/** Says something in a [color] of its own in the place of a marker. */
internal class WordsSpan(private val words: String, private val color: Int) : ReplacementSpan() {
    init { if (Build.VERSION.SDK_INT >= 30) contentDescription = words }
    override fun getSize(paint: Paint, text: CharSequence, start: Int, end: Int, fm: Paint.FontMetricsInt?) =
        ceil(paint.measureText(words)).toInt()
    override fun draw(canvas: Canvas, text: CharSequence, start: Int, end: Int, x: Float,
                      top: Int, y: Int, bottom: Int, paint: Paint) =
        canvas.drawText(words, x, y.toFloat(), Paint(paint).also { it.color = color })
}

/** The box of a task. It is drawn, since the signs of the fonts for it differ in width and colour. */
internal class BoxSpan(private val done: Boolean, keeps: Boolean, private val fill: Int, private val edge: Int,
                       private val page: Int) : GlyphSpan("☐", keeps) {
    override fun widthOf(paint: Paint) = paint.textSize * SIDE + paint.textSize / 8
    override fun draw(canvas: Canvas, text: CharSequence, start: Int, end: Int, x: Float,
                      top: Int, y: Int, bottom: Int, paint: Paint) {
        val side = paint.textSize * SIDE
        val left = x + side / 16
        val upper = y + (paint.ascent() + paint.descent() - side) / 2
        val pen = Paint(Paint.ANTI_ALIAS_FLAG)
        val line = side / 11
        if (done) {
            pen.color = fill
            canvas.drawRoundRect(left, upper, left + side, upper + side, side * .24f, side * .24f, pen)
            val tick = Path()
            tick.moveTo(left + side * .25f, upper + side * .53f)
            tick.lineTo(left + side * .43f, upper + side * .71f)
            tick.lineTo(left + side * .76f, upper + side * .32f)
            pen.color = page
            pen.style = Paint.Style.STROKE
            pen.strokeWidth = side * .13f
            pen.strokeCap = Paint.Cap.ROUND
            pen.strokeJoin = Paint.Join.ROUND
            canvas.drawPath(tick, pen)
        } else {
            pen.color = edge
            pen.style = Paint.Style.STROKE
            pen.strokeWidth = line
            val half = line / 2
            canvas.drawRoundRect(left + half, upper + half, left + side - half, upper + side - half, side * .24f, side * .24f, pen)
        }
    }
    private companion object { const val SIDE = .92f }
}

/** Draws something else in the place of a marker. With [keeps], it is no narrower than the source, so that the line
 *  does not jump when the marker shows. */
internal open class GlyphSpan(private val glyph: String, private val keeps: Boolean = false) : ReplacementSpan() {
    protected open fun widthOf(paint: Paint) = paint.measureText(glyph)
    override fun getSize(paint: Paint, text: CharSequence, start: Int, end: Int, fm: Paint.FontMetricsInt?): Int {
        val own = widthOf(paint)
        return ceil(if (keeps) maxOf(own, paint.measureText(text, start, end)) else own).toInt()
    }
    override fun draw(canvas: Canvas, text: CharSequence, start: Int, end: Int, x: Float,
                      top: Int, y: Int, bottom: Int, paint: Paint) =
        canvas.drawText(glyph, x + (getSize(paint, text, start, end, null) - paint.measureText(glyph)) / 2, y.toFloat(),
            paint.inkAt(text, start, end))
}

/** Shows the character whose name stands in the text. */
internal class LetterSpan(val letters: String) : GlyphSpan(letters) {
    init { if (Build.VERSION.SDK_INT >= 30) contentDescription = letters }
}
/** Covers an address that holds a whole file, in every view. Android would measure all of its letters otherwise. */
internal class AddressSpan : GlyphSpan(FILE_ADDRESS)
/** The part of a text that goes into a view, with its addresses covered. Null where there are none. */
internal fun coveredAddresses(text: CharSequence, start: Int, end: Int): CharSequence? {
    val files = fileAddresses(text, start, end)
    if (files.isEmpty()) return null
    val covered = SpannableStringBuilder(text, start, end)
    for ((from, to) in files) if (covered.getSpans(from - start, to - start, AddressSpan::class.java).isEmpty())
        covered.setSpan(AddressSpan(), from - start, to - start, Spanned.SPAN_EXCLUSIVE_EXCLUSIVE)
    return covered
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

/** Whether this is the colour of text on a dark page. */
internal fun lightInk(color: Int) = Color.luminance(color) > .5f
/** The ground of words that are marked as with a pen. Every client uses the same one. */
internal fun markGround(dark: Boolean) = if (dark) 0x4DF5C542 else 0x6BF5C542

/** The ground of code: a part of the colour of the text, as on every client. Words in a line need a little more of it. */
internal fun codeGround(dark: Boolean, block: Boolean) =
    (if (dark) 0xE6EBE9 else 0x1F2322) or (255 * (if (block) 6 else 8) / 100 shl 24)

/** How far the ground of a block of code goes beyond its words, in dp, and the height that its first fence keeps. */
internal const val CODE_ROOM = 10
/** Below the last line of code there is room for the next one already. */
private const val CODE_END = 4

internal fun headingScale(level: Int) = 1.50f - minOf(5, level - 1) * 0.09f

/** How far lists and quotes move a line in, in dp. */
internal fun MarkIndex<Span>.margin(at: Int): Int {
    var total = 0
    forEach(at, at + 1) { total += when { it.kind.startsWith("item") -> 20; it.kind == "inset" -> 16; else -> 0 } }
    return total
}

/** Draws the kinds of marks on a page with these colours. In a [live] preview the source of a mark can come back. [page]
 *  is the layout that shows the text, with lines [spacing] times as high as their letters, and [room] its width. A [card]
 *  draws the ground of its code itself. */
internal class Pen(private val accent: Int, private val muted: Int, private val code: Typeface, private val dark: Boolean,
                   private val density: Float, private val live: Boolean, private val page: () -> Layout?, private val spacing: Float,
                   private val card: Boolean = false, private val room: () -> Int) {
    private fun dp(value: Int) = (value * density).toInt()
    /** Null for a kind that has no look of its own. */
    fun spans(kind: String): List<Any>? = when (kind) {
        "heading1", "heading2", "heading3", "heading4", "heading5", "heading6" -> listOf(
            StyleSpan(Typeface.BOLD), RelativeSizeSpan(headingScale(kind.last().digitToInt())))
        "strong" -> listOf(StyleSpan(Typeface.BOLD))
        "italic" -> listOf(StyleSpan(Typeface.ITALIC))
        "strike" -> listOf(StrikethroughSpan())
        "code" -> listOf(TypefaceSpan(code), codeMark(dark, density, page))
        "mono" -> listOf(TypefaceSpan(code))
        "mark" -> listOf(MarkSpan(markGround(dark), density, page))
        "quote" -> listOf(QuoteSpan(accent and 0xFFFFFF or (0x73 shl 24), density))
        "link", "tag", "task" -> listOf(ForegroundColorSpan(accent))
        "missing", "property", "comment" -> listOf(ForegroundColorSpan(muted))
        "underline" -> listOf(UnderlineSpan())
        "hidden", "lead", "tail" -> listOf(HiddenSpan())
        "absent" -> listOf(WordsSpan("  " + tr("Image not found."), muted))
        "capital" -> listOf(CapitalSpan())
        "gone" -> listOf(GoneSpan())
        "sign-open" -> listOf(HiddenSpan(tr("Expanded") + " "))
        "sign-closed" -> listOf(HiddenSpan(tr("Collapsed") + " "))
        "fold-open", "fold-closed" -> listOf(ArrowSpan(muted, density, kind == "fold-closed"))
        "spent" -> listOf(SpentLineSpan())
        "bullet" -> listOf(GlyphSpan("•", live))
        "unchecked", "checked" -> listOf(BoxSpan(kind == "checked", live, accent, muted, if (dark) 0xFF1A1E21.toInt() else 0xFFFFFEFC.toInt()))
        "footnote" -> listOf(RelativeSizeSpan(.75f), SuperscriptSpan(), ForegroundColorSpan(accent))
        "rule" -> listOf(RuleSpan(room, density))
        "block" -> listOf(BlockSpan(codeGround(dark, block = true), density, if (card) page else null))
        "fence" -> listOf(SlimLineSpan(dp(CODE_ROOM), spacing))
        "fence-end" -> listOf(SlimLineSpan(dp(CODE_END), spacing))
        // The margin of its item comes after it and breaks the line anew.
        "hang" -> listOf(LeadingMarginSpan.Standard(0, dp(14)))
        "continued" -> listOf(MarginSpan(dp(14)))
        "inset" -> listOf(MarginSpan(dp(16)))
        "item1", "item2", "item3", "item4", "item5", "item6" -> listOf(MarginSpan(dp(20)))
        else -> if (kind.startsWith("title-")) {
            calloutColor(kind.removePrefix("title-"), dark)?.let { listOf(ForegroundColorSpan(it), StyleSpan(Typeface.BOLD)) }
        } else if (kind.startsWith("callout")) {
            val depth = kind.removePrefix("callout").substringBefore('-').toIntOrNull() ?: 0
            calloutColor(kind.substringAfter('-'), dark)?.let { listOf(CalloutSpan(it, dp(16) * depth, dp(3))) }
        } else lettersOf(kind)?.let { listOf(LetterSpan(it)) } ?: codeColor(kind, dark)?.let { listOf(ForegroundColorSpan(it)) }
    }
}

/** The ground of code in a line. */
internal fun codeMark(dark: Boolean, density: Float, page: () -> Layout?) =
    MarkSpan(codeGround(dark, block = false), density, page, 2 * density, 1 * density, 4 * density)

/** The ground of marked words. It has round corners, and only the height of the letters, with some room [beside] and [around]
 *  them. [page] is the layout around it. */
internal class MarkSpan(private val color: Int, density: Float, var page: () -> Layout?, private val beside: Float = density,
                        private val around: Float = 0f, private val corner: Float = 3 * density) : LineBackgroundSpan {
    override fun drawBackground(canvas: Canvas, paint: Paint, left: Int, right: Int, top: Int, baseline: Int,
                                bottom: Int, text: CharSequence, start: Int, end: Int, line: Int) {
        val lines = page() ?: return
        if (text !is Spanned || line >= lines.lineCount) return
        val from = maxOf(start, text.getSpanStart(this))
        var to = minOf(end, text.getSpanEnd(this))
        if (to > from && text[to - 1] == '\n') to--
        if (from >= to) return
        val one = lines.getPrimaryHorizontal(from)
        // The place behind the last letter of a line belongs to the next one.
        val other = if (to >= lines.getLineEnd(line)) lines.getLineRight(line) else lines.getPrimaryHorizontal(to)
        // A drawing stands in the place of these words.
        if (one == other) return
        val size = text.getSpans(from, from + 1, RelativeSizeSpan::class.java).fold(1f) { all, it -> all * it.sizeChange }
        val foot = lines.getLineBaseline(line)
        val before = paint.color
        paint.color = color
        // What goes beyond the lines would be cut there.
        canvas.drawRoundRect((minOf(one, other) - beside).coerceAtLeast(0f), foot + paint.ascent() * size - around,
            (maxOf(one, other) + beside).coerceAtMost(lines.width.toFloat()),
            foot + paint.descent() * size + around, corner, corner, paint)
        paint.color = before
    }
}

/** Moves the lines of a list or a quote in. Android breaks a text anew only for spans that say so.
 *  Without that, the words would go on beyond the edge of the page by as much. */
internal class MarginSpan(private val margin: Int) : LeadingMarginSpan, UpdateLayout {
    override fun getLeadingMargin(first: Boolean) = margin
    override fun drawLeadingMargin(canvas: Canvas, paint: Paint, x: Int, dir: Int, top: Int, baseline: Int, bottom: Int,
                                   text: CharSequence, start: Int, end: Int, first: Boolean, layout: Layout) = Unit
}

/** How far the lists and quotes around a span move it in. Those that cover no more than the span itself are its own. */
private fun Spanned.marginAround(span: Any): Int {
    val from = getSpanStart(span)
    val to = getSpanEnd(span)
    return getSpans(from, to, LeadingMarginSpan::class.java).sumOf {
        val (start, end) = getSpanStart(it) to getSpanEnd(it)
        if (start <= from && end >= to && end - start > to - from) it.getLeadingMargin(false) else 0
    }
}

/** The bar beside all lines of a quotation, from the first letters to the last ones. */
internal class QuoteSpan(private val color: Int, private val density: Float) : LineBackgroundSpan {
    override fun drawBackground(canvas: Canvas, paint: Paint, left: Int, right: Int, top: Int, baseline: Int,
                                bottom: Int, text: CharSequence, start: Int, end: Int, line: Int) {
        if (text !is Spanned) return
        // Below the letters of a line there is the room to the next one.
        val upper = if (start <= text.getSpanStart(this)) maxOf(top.toFloat(), baseline + paint.ascent()) else top.toFloat()
        val lower = if (end >= text.getSpanEnd(this)) minOf(bottom.toFloat(), baseline + paint.descent() + 2 * density)
            else bottom.toFloat()
        val x = left + text.marginAround(this)
        val before = paint.color
        paint.color = color
        canvas.drawRect(x.toFloat(), upper, x + 3 * density, lower, paint)
        paint.color = before
    }
}

/** One ground behind all lines of a code block. Its words stand where those of the page do, and the ground goes beyond them
 *  on every side, so that a long line breaks inside of it. Android cuts what a text draws at the edge of its lines. The view
 *  draws the ground itself therefore, and only a [card] leaves it to the span. */
internal class BlockSpan(private val color: Int, private val density: Float, private val card: (() -> Layout?)?) : LineBackgroundSpan {
    fun draw(canvas: Canvas, lines: Layout, text: Spanned) {
        val from = text.getSpanStart(this)
        val to = text.getSpanEnd(this)
        if (from < 0 || to > lines.text.length) return
        val room = (if (card == null) CODE_ROOM else CODE_ROOM - 2) * density
        val last = lines.getLineForOffset(to)
        val paint = Paint(Paint.ANTI_ALIAS_FLAG)
        paint.color = color
        canvas.drawRoundRect(text.marginAround(this) - room, lines.getLineTop(lines.getLineForOffset(from)).toFloat(),
            lines.width + room, lines.getLineTop(last + 1).toFloat(), 8 * density, 8 * density, paint)
    }
    override fun drawBackground(canvas: Canvas, paint: Paint, left: Int, right: Int, top: Int, baseline: Int,
                                bottom: Int, text: CharSequence, start: Int, end: Int, line: Int) {
        // All of it is drawn with its first line, before any of its words.
        val lines = card?.invoke() ?: return
        if (text is Spanned && start <= text.getSpanStart(this)) draw(canvas, lines, text)
    }
}

/** Gives a line of the source the height of what stands in its place, whatever letters are on it. Even its break would ask for
 *  more otherwise. */
internal interface WholeLine : LineHeightSpan {
    val height: Int
    val spacing: Float
    override fun chooseHeight(text: CharSequence, start: Int, end: Int, spanstartv: Int, lineHeight: Int, fm: Paint.FontMetricsInt) {
        // The last line of a text keeps the height that it asks for.
        val last = end >= text.length && (end == 0 || text[end - 1] != '\n')
        fm.hold(height, if (last) 1f else spacing)
    }
}

/** A line of the source that only leaves some room. */
internal class SlimLineSpan(override val height: Int, override val spacing: Float) : ReplacementSpan(), WholeLine {
    override fun getSize(paint: Paint, text: CharSequence, start: Int, end: Int, fm: Paint.FontMetricsInt?): Int {
        fm?.hold(height, spacing)
        return 0
    }
    override fun draw(canvas: Canvas, text: CharSequence, start: Int, end: Int, x: Float,
                      top: Int, y: Int, bottom: Int, paint: Paint) = Unit
}

/** What a line asks for to become as high as [height], since the editor makes every line [spacing] times as high. */
internal fun askedFor(height: Int, spacing: Float) = ceil(height / spacing.coerceAtLeast(1f)).toInt()
/** A picture or a row of a table asks for less than it has, to come out whole. */
internal fun Paint.FontMetricsInt.hold(height: Int, spacing: Float) {
    ascent = -askedFor(height, spacing)
    top = ascent
    descent = 0
    bottom = 0
}

/** The width at the end of `![[picture.png|200]]` or `![name|200x100](picture.png)`. The height follows from the picture. */
internal fun pictureWidth(link: String): Int? =
    Regex("\\|\\s*(\\d{1,4})(?:x\\d{1,4})?\\s*(?:\\]\\]$|\\]\\()").find(link)?.groupValues?.get(1)?.toInt()?.takeIf { it > 0 }

/** A picture of [across] × [down] pixels in the place of its [link], with the width in dp that the note [asked] for. One that
 *  is far from the part that can be seen has no [bitmap]: it only keeps its place. */
internal class PictureSpan(val link: NoteLink, across: Int, down: Int, asked: Int?, available: Int, density: Float,
                           private val spacing: Float, var bitmap: Bitmap? = null) : ReplacementSpan() {
    private val width: Int
    private val height: Int
    init {
        val room = available / across.toFloat()
        val scale = if (asked != null) minOf(asked * density / across, room)
            else minOf(density, room, 320 * density / down)
        width = (across * scale).toInt().coerceAtLeast(1)
        height = (down * scale).toInt().coerceAtLeast(1)
        if (Build.VERSION.SDK_INT >= 30) contentDescription = link.target
    }
    override fun getSize(paint: Paint, text: CharSequence, start: Int, end: Int, fm: Paint.FontMetricsInt?): Int {
        fm?.hold(height, spacing)
        return width
    }
    override fun draw(canvas: Canvas, text: CharSequence, start: Int, end: Int, x: Float,
                      top: Int, y: Int, bottom: Int, paint: Paint) {
        val area = RectF(x, top.toFloat(), x + width, (top + height).toFloat())
        val picture = bitmap
        if (picture == null) canvas.drawRect(area.left, area.top, area.right, area.bottom, Paint(paint).apply { alpha = 18 })
        else canvas.drawBitmap(picture, Rect(0, 0, picture.width, picture.height), area, Paint(Paint.FILTER_BITMAP_FLAG))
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
 *  at the edge of the page, where its columns would get too narrow. [formulas] are the pictures that are there. */
internal data class TableLook(val align: List<String>, val rows: List<List<TableCell>>, val width: Int, val shrinks: Boolean = false,
                              val formulas: Map<String, FormulaPicture> = emptyMap())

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
                if (text is Spanned) for (formula in text.getSpans(0, text.length, FormulaSpan::class.java)) formula.room = space
                StaticLayout.Builder.obtain(text, 0, text.length, paint(row), space).setIncludePad(false)
                    .setAlignment(when (align) {
                        "center" -> Layout.Alignment.ALIGN_CENTER
                        "right" -> Layout.Alignment.ALIGN_OPPOSITE
                        else -> Layout.Alignment.ALIGN_NORMAL
                    }).build().also { lines ->
                        if (text is Spanned) for (mark in text.getSpans(0, text.length, MarkSpan::class.java)) mark.page = { lines }
                    }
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
            val picture = if (piece.formula) look.formulas[piece.text] else null
            if (picture != null) mark(FormulaSpan(picture, piece.text, look.width, alone = false, spacing = 1f))
            for (kind in piece.look) when (kind) {
                "strong" -> mark(StyleSpan(Typeface.BOLD))
                "italic" -> mark(StyleSpan(Typeface.ITALIC))
                "strike" -> mark(StrikethroughSpan())
                "code" -> if (picture == null) {
                    mark(TypefaceSpan(code))
                    mark(codeMark(lightInk(body.color), body.density) { null })
                }
                "underline" -> mark(UnderlineSpan())
                "mark" -> mark(MarkSpan(markGround(lightInk(body.color)), body.density, { null }))
            }
            if (piece.leads) mark(Link(piece))
        }
        return words
    }
    fun height(row: Int) = ceil((cells[row].maxOf { it.height } + padding * 2) * zoom).toInt()
    fun words(row: Int) = look.rows[row].joinToString(", ") { it.text.trim().replace('\n', ' ') }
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
                            override val spacing: Float) : ReplacementSpan(), WholeLine {
    override val height = row?.let(layout::height) ?: 0
    init { if (Build.VERSION.SDK_INT >= 30 && row != null) contentDescription = layout.words(row) }
    fun columnAt(x: Int) = layout.columnAt(x)
    fun linkAt(x: Int, y: Int) = row?.let { layout.linkAt(it, x, y) }
    override fun getSize(paint: Paint, text: CharSequence, start: Int, end: Int, fm: Paint.FontMetricsInt?): Int {
        fm?.hold(height, spacing)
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
