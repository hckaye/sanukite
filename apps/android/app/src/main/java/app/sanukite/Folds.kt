package app.sanukite

import android.graphics.Canvas
import android.graphics.Paint
import android.graphics.Path
import android.text.Spanned
import android.text.style.LineBackgroundSpan
import android.text.style.LineHeightSpan
import android.text.style.UpdateLayout

/* Callouts that fold. The arrow at the end of a title shows and hides the lines below it. That is kept while the note is
 * open and never written. */

/** A callout that folds: the lines from [start] to [end] below its title, which begins at [title] and has its sign at
 *  [sign]. [last] is the last place of a caret that is still inside. [closed] ones are folded until someone opens them.
 *  [key] finds the callout again after a change of the text: its title, and how many before it have the same one. */
data class Fold(val title: Int, val sign: Int, val start: Int, val end: Int, val last: Int, val closed: Boolean, val key: String)

/** Puts the title to each of the bodies, which are whole lines. */
internal fun foldsOf(text: String, bodies: List<Triple<Int, Int, Boolean>>): List<Fold> {
    val seen = HashMap<String, Int>()
    return bodies.mapNotNull { (start, end, closed) ->
        if (start < 1 || end <= start || end > text.length) return@mapNotNull null
        val title = text.lineStart(start - 1)
        val sign = text.indexOf("[!", title).let { if (it in title until start) it else title }
        val words = text.substring(title, start - 1).trim()
        val number = seen.getOrDefault(words, 0)
        seen[words] = number + 1
        Fold(title, sign, start, end, if (text[end - 1] == '\n') end - 1 else end, closed, "$number $words")
    }
}

/** The ones that are folded now. [turned] is what the person chose, by their keys. One that the selection touches is open.
 *  Without places, the selection does not count. */
internal fun List<Fold>.shut(turned: Map<String, Boolean>, from: Int = -1, to: Int = -1): Set<Fold> =
    filterTo(LinkedHashSet()) { (turned[it.key] ?: it.closed) && !(it.title <= to && it.last >= from) }

/** Leaves out whole lines, also the empty ones among them. */
internal fun goneMarks(text: CharSequence, start: Int, end: Int): List<Span> = buildList {
    add(Span("gone", start, end))
    var at = start
    while (at < end) {
        val line = text.indexOf('\n', at).let { if (it < 0 || it > end) end else it }
        if (line > at) add(Span("hidden", at, line))
        at = line + 1
    }
}

/** Takes the height from lines. What stands on them has a [HiddenSpan]. Android measures a text again only for spans that
 *  say so. */
internal class GoneSpan : LineHeightSpan, UpdateLayout {
    override fun chooseHeight(text: CharSequence, start: Int, end: Int, spanstartv: Int, lineHeight: Int, fm: Paint.FontMetricsInt) {
        fm.top = 0
        fm.ascent = 0
        fm.descent = 0
        fm.bottom = 0
    }
}

/** The width at the end of a title that belongs to its arrow for a finger, in dp. */
internal const val ARROW_ROOM = 44

/** The arrow at the end of a title. It points down over an open body and to the side of a [closed] one. */
internal class ArrowSpan(private val color: Int, private val density: Float, private val closed: Boolean) : LineBackgroundSpan {
    override fun drawBackground(canvas: Canvas, paint: Paint, left: Int, right: Int, top: Int, baseline: Int,
                                bottom: Int, text: CharSequence, start: Int, end: Int, line: Int) {
        // A long title has one arrow, on its first line.
        if (text !is Spanned || start > text.getSpanStart(this)) return
        val x = right - 14 * density
        val y = baseline + (paint.ascent() + paint.descent()) / 2
        val (long, short) = 5 * density to 2.5f * density
        val arrow = Path()
        if (closed) {
            arrow.moveTo(x - short, y - long)
            arrow.lineTo(x + short, y)
            arrow.lineTo(x - short, y + long)
        } else {
            arrow.moveTo(x - long, y - short)
            arrow.lineTo(x, y + short)
            arrow.lineTo(x + long, y - short)
        }
        val ink = Paint(Paint.ANTI_ALIAS_FLAG)
        ink.color = color
        ink.style = Paint.Style.STROKE
        ink.strokeWidth = 1.8f * density
        ink.strokeCap = Paint.Cap.ROUND
        ink.strokeJoin = Paint.Join.ROUND
        canvas.drawPath(arrow, ink)
    }
}
