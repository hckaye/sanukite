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
import androidx.compose.runtime.*
import kotlinx.coroutines.CancellationException

@Composable
internal fun readingEmbeds(d: Desk): List<NoteEmbed> {
    if (d.mode != Mode.READ) return emptyList()
    val parsed = d.structure
    if (!d.annotationsReady || parsed.targets.isEmpty()) return emptyList()
    val path = d.note.path
    val text = d.source
    return key(d.vaultName, path, d.revision) {
        var notes by remember { mutableStateOf(emptyList<NoteEmbed>()) }
        LaunchedEffect(d.syncRevision, d.indexing, d.scanningFolder) {
            notes = try { d.noteEmbeds(path, text, parsed) }
            catch (cancel: CancellationException) { throw cancel }
            catch (_: Exception) { emptyList() }
        }
        notes
    }
}

/** Only affects measurement and drawing. The EditText buffer keeps its source and offsets. */
internal class NoteEmbedSpan(val note: NoteEmbed, private val width: Int, base: TextPaint,
                             accent: Int, lineSpacing: Float) : ReplacementSpan() {
    private val inset = (12 * base.density).toInt().coerceAtLeast(1)
    private val stripe = Paint().apply { color = accent }
    private val layout: StaticLayout
    init {
        val body = SpannableStringBuilder(note.link.target)
        body.setSpan(ForegroundColorSpan(accent), 0, body.length, Spanned.SPAN_EXCLUSIVE_EXCLUSIVE)
        body.setSpan(StyleSpan(Typeface.BOLD), 0, body.length, Spanned.SPAN_EXCLUSIVE_EXCLUSIVE)
        if (note.text.isNotBlank()) body.append('\n').append(note.text.trimEnd())
        if (note.truncated) body.append('\n').append('…')
        if (Build.VERSION.SDK_INT >= 30) contentDescription = body.toString()
        layout = StaticLayout.Builder.obtain(body, 0, body.length, TextPaint(base), (width - inset * 2).coerceAtLeast(1))
            .setAlignment(Layout.Alignment.ALIGN_NORMAL).setLineSpacing(0f, lineSpacing)
            .setIncludePad(false).setMaxLines(16).setEllipsize(TextUtils.TruncateAt.END).build()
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
