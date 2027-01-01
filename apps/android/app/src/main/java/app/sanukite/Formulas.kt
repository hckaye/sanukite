package app.sanukite

import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.graphics.Canvas
import android.graphics.Paint
import android.graphics.RectF
import android.os.Build
import android.text.Layout
import android.text.Spanned
import android.text.style.LineBackgroundSpan
import android.text.style.ReplacementSpan
import android.util.Base64
import org.json.JSONArray
import org.json.JSONObject
import kotlin.math.ceil

/** A formula of the note. [alone]: nothing else stands on its lines. [heading]: the level around it, or 0. */
class Formula(override val start: Int, override val end: Int, val display: Boolean, val alone: Boolean,
              val heading: Int, val tex: String) : MarkRange

/** How a formula is drawn. The same values give the same picture. [room] is the widest line in pixels. */
internal data class FormulaLook(val tex: String, val display: Boolean, val size: Float, val color: Int)
internal class FormulaPicture(val bitmap: Bitmap, val depth: Int, private val whole: Int, private val room: Int) {
    /** Where a formula breaks depends on the room, unless it needs only one line. */
    fun fits(room: Int) = this.room == room || whole <= minOf(room, this.room)
}

/** Null for a formula that the core cannot read. The note then shows its source. */
internal fun Bridge.formulas(looks: List<FormulaLook>, room: Int): List<FormulaPicture?> =
    looks.withIndex().groupBy { it.value.size to it.value.color }.flatMap { (style, group) ->
        val items = JSONArray(group.map { JSONObject().put("tex", it.value.tex).put("display", it.value.display) })
        val drawn = list("math", "items" to items, "size" to style.first.toDouble(),
            "color" to "#%06x".format(style.second and 0xFFFFFF), "width" to room)
        group.mapIndexed { at, item ->
            item.index to drawn.optJSONObject(at)?.let { picture ->
                val png = Base64.decode(picture.getString("png"), Base64.DEFAULT)
                BitmapFactory.decodeByteArray(png, 0, png.size, BitmapFactory.Options().apply { inScaled = false })
                    ?.let { FormulaPicture(it, picture.getInt("depth"), picture.getInt("whole"), room) }
            }
        }
    }.sortedBy { it.first }.map { it.second }

/** How far a line reaches above and below its baseline to hold a picture. The view multiplies the
 *  height of every line by [spacing] and gives what that adds to the space below. */
internal fun lineAround(above: Int, below: Int, textAbove: Int, textBelow: Int, spacing: Float): Pair<Int, Int> {
    val top = maxOf(above, textAbove)
    val bottom = ceil((top + below) / spacing.coerceAtLeast(1f)).toInt() - top
    return top to maxOf(bottom, textBelow)
}

/** A picture stands on the baseline of its line. One that stands alone is centred on the page. */
internal class FormulaSpan(private val picture: FormulaPicture, tex: String, room: Int,
                           private val alone: Boolean, private val spacing: Float) : ReplacementSpan() {
    /** The width of the page, or of the cell. A formula that is still wider becomes smaller as a whole. */
    var room = room
    private val scale get() = minOf(1f, room / picture.bitmap.width.toFloat())
    private val width get() = (picture.bitmap.width * scale).toInt().coerceAtLeast(1)
    private val above get() = ceil((picture.bitmap.height - picture.depth) * scale).toInt()
    private val below get() = ceil(picture.depth * scale).toInt()
    init { if (Build.VERSION.SDK_INT >= 30) contentDescription = tex }
    override fun getSize(paint: Paint, text: CharSequence, start: Int, end: Int, fm: Paint.FontMetricsInt?): Int {
        if (fm != null) {
            val usual = paint.fontMetricsInt
            val gap = if (alone) (usual.descent - usual.ascent) / 4 else 0
            val (top, bottom) = lineAround(above + gap, below + gap, -usual.ascent, usual.descent, spacing)
            fm.ascent = -top
            fm.top = -top
            fm.descent = bottom
            fm.bottom = bottom
        }
        return if (alone) room else width
    }
    override fun draw(canvas: Canvas, text: CharSequence, start: Int, end: Int, x: Float,
                      top: Int, y: Int, bottom: Int, paint: Paint) {
        val left = if (alone) x + (room - width) / 2 else x
        canvas.drawBitmap(picture.bitmap, null, RectF(left, (y - above).toFloat(), left + width, (y + below).toFloat()),
            Paint(Paint.FILTER_BITMAP_FLAG))
    }
}

/** A line of the source that another line already shows. Words behind it, as after a formula of several lines, keep
 *  the height of their line. */
internal class SpentLineSpan : ReplacementSpan(), WholeLine {
    override val height get() = 0
    override val spacing get() = 1f
    override fun chooseHeight(text: CharSequence, start: Int, end: Int, spanstartv: Int, lineHeight: Int, fm: Paint.FontMetricsInt) {
        if (endsLine(text, (text as Spanned).getSpanEnd(this))) super<WholeLine>.chooseHeight(text, start, end, spanstartv, lineHeight, fm)
    }
    override fun getSize(paint: Paint, text: CharSequence, start: Int, end: Int, fm: Paint.FontMetricsInt?): Int {
        fm?.hold(0, 1f)
        return 0
    }
    override fun draw(canvas: Canvas, text: CharSequence, start: Int, end: Int, x: Float,
                      top: Int, y: Int, bottom: Int, paint: Paint) = Unit
}

/** The colour of a callout on a light or a dark page. Every client uses the same ones. */
internal fun calloutColor(tone: String, dark: Boolean): Int? = when (tone) {
    "blue" -> codeColor("code-name", dark)
    "green" -> codeColor("code-string", dark)
    "orange" -> codeColor("code-number", dark)
    "red" -> codeColor("code-removed", dark)
    "purple" -> codeColor("code-keyword", dark)
    "gray" -> codeColor("code-comment", dark)
    "teal" -> (if (dark) 0xFF7ED9C8 else 0xFF0B6B5E).toInt()
    else -> null
}

/** One area with a bar at its side behind all lines of a callout. */
internal class CalloutSpan(private val color: Int, private val inset: Int, private val bar: Int) : LineBackgroundSpan {
    override fun drawBackground(canvas: Canvas, paint: Paint, left: Int, right: Int, top: Int, baseline: Int,
                                bottom: Int, text: CharSequence, start: Int, end: Int, line: Int) {
        val before = paint.color
        val edge = (left + inset).toFloat()
        paint.color = color and 0xFFFFFF or (0x1A shl 24)
        canvas.drawRect(edge, top.toFloat(), right.toFloat(), bottom.toFloat(), paint)
        paint.color = color
        canvas.drawRect(edge, top.toFloat(), edge + bar, bottom.toFloat(), paint)
        paint.color = before
    }
}
