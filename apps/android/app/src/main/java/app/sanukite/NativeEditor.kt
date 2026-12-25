package app.sanukite

import android.content.Context
import android.graphics.Typeface
import android.text.*
import android.text.style.*
import android.view.Gravity
import android.view.GestureDetector
import android.view.KeyEvent
import android.view.MotionEvent
import android.view.View
import android.view.accessibility.AccessibilityNodeInfo
import android.view.inputmethod.BaseInputConnection
import android.view.inputmethod.EditorInfo
import android.view.inputmethod.InputConnection
import android.view.inputmethod.InputConnectionWrapper
import android.widget.EditText
import androidx.core.widget.doOnTextChanged
import kotlin.math.min

/** Live styling is implemented as spans, so the source text and undo stack stay plain. */
class NativeEditor(context: Context, private val desk: Desk) : EditText(context) {
    private var owned = mutableMapOf<Span, List<Any>>()
    private var loading = false
    private var shown = -1
    private var bufferRevision = -1L
    private var structure: Structure? = null
    private var paintMode: Mode? = null
    private var accent = 0
    private var paintedAccent = 0
    private val input by lazy { keyListener }
    private val capture = Runnable { snapshot(immediate = false) }
    private var restyleQueued = false
    private val restyle = Runnable { restyleQueued = false; decorate() }
    private fun scheduleRestyle() {
        if (!restyleQueued && length() > LONG_NOTE) {
            restyleQueued = true
            postDelayed(restyle, 40)
        }
    }
    val composing get() = BaseInputConnection.getComposingSpanStart(text) >= 0
    private val taps = GestureDetector(context, object : GestureDetector.SimpleOnGestureListener() {
        private var initial: Structure? = null
        private var mode: Mode? = null
        private var y = 0
        override fun onDown(event: MotionEvent): Boolean {
            initial = if (!composing && !hasSelection() && desk.annotationsReady) structure else null
            mode = desk.mode
            y = scrollY
            return true
        }
        override fun onSingleTapConfirmed(event: MotionEvent): Boolean {
            val parsed = initial ?: return false
            if (!isAttachedToWindow || desk.busy || desk.panel != Panel.CLOSED || shown != desk.display ||
                !desk.annotationsReady || parsed !== desk.structure || mode != desk.mode ||
                composing || hasSelection() || scrollY != y) return false
            val lines = layout ?: return false
            val vertical = event.y.toInt() - totalPaddingTop + scrollY
            if (vertical !in 0 until lines.height) return false
            val line = lines.getLineForVertical(vertical)
            val x = event.x - totalPaddingLeft + scrollX
            if (x !in lines.getLineLeft(line)..lines.getLineRight(line)) return false
            val offset = getOffsetForPosition(event.x, event.y)
            when (mode) {
                Mode.READ -> {
                    val link = parsed.destinations.at(offset) ?: return false
                    desk.resolve(link.target)
                }
                Mode.LIVE -> {
                    val (at, value) = parsed.taskAt(text, offset) ?: return false
                    text.replace(at, at + 1, value)
                    snapshot(immediate = false)
                }
                else -> return false
            }
            return true
        }
    })
    override fun onTouchEvent(event: MotionEvent): Boolean {
        taps.onTouchEvent(event)
        return super.onTouchEvent(event)
    }
    init {
        background = null
        gravity = Gravity.TOP or Gravity.START
        inputType = InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_FLAG_MULTI_LINE or
            InputType.TYPE_TEXT_FLAG_CAP_SENTENCES
        setHorizontallyScrolling(false)
        isVerticalScrollBarEnabled = true
        setLineSpacing(0f, 1.5f)
        val pad = (20 * resources.displayMetrics.density).toInt()
        setPadding(pad, pad, pad, pad * 4)
        textSize = 17f
        speakAs("Markdown 本文")
        doOnTextChanged { value, start, before, count ->
            if (!loading && value != null) {
                desk.changed(start, before, count, value.length)
                bufferRevision = desk.revision
                removeCallbacks(capture)
                postDelayed(capture, 90)
            }
        }
        setOnScrollChangeListener { _, _, y, _, _ ->
            if (!loading) desk.scroll = y
            scheduleRestyle()
        }
        addOnLayoutChangeListener { _, l, t, r, b, oldL, oldT, oldR, oldB ->
            if (r - l != oldR - oldL || b - t != oldB - oldT) scheduleRestyle()
        }
    }
    override fun onCreateInputConnection(outAttrs: EditorInfo): InputConnection? {
        val connection = super.onCreateInputConnection(outAttrs) ?: return null
        return object : InputConnectionWrapper(connection, false) {
            override fun finishComposingText(): Boolean {
                val result = super.finishComposingText()
                // Some IMEs only remove composing spans on confirmation, without a text edit.
                post { if (isAttachedToWindow && !composing) snapshot(immediate = false) }
                return result
            }
        }
    }
    fun snapshot(immediate: Boolean = true) {
        removeCallbacks(capture)
        if (loading || shown != desk.display || bufferRevision != desk.revision) return
        if (selectionStart >= 0 && selectionEnd >= 0) {
            desk.cursor = selectionStart
            desk.cursorEnd = selectionEnd
        }
        desk.scroll = scrollY
        if (desk.dirty) desk.snapshot(length(), composing, immediate) { start, end ->
            if (start == 0 && end == length()) text.toString() else TextUtils.substring(text, start, end)
        }
    }
    override fun onSelectionChanged(start: Int, end: Int) {
        super.onSelectionChanged(start, end)
        // EditText dispatches from its superclass initializer as well.
        if (shown > 0 && !loading && start >= 0 && end >= 0) {
            desk.cursor = start
            desk.cursorEnd = end
        }
    }
    fun update(foreground: Int, primary: Int) {
        if (currentTextColor != foreground) setTextColor(foreground)
        accent = primary
        if (shown != desk.display) {
            val index = desk.cursor
            val end = desk.cursorEnd
            val y = desk.scroll
            loading = true
            removeCallbacks(capture)
            removeCallbacks(restyle)
            restyleQueued = false
            // Moving to a heading changes display, but keeps the same native undo buffer.
            if (bufferRevision != desk.revision) {
                setText(desk.source)
                bufferRevision = desk.revision
                owned.clear()
                structure = null
            }
            setSelection(index.coerceIn(0, length()), end.coerceIn(0, length()))
            shown = desk.display
            val generation = shown
            loading = false
            post {
                if (shown != generation || desk.display != generation) return@post
                if (y != 0) scrollTo(0, y)
                else bringPointIntoView(selectionStart.coerceAtLeast(0))
                scheduleRestyle()
            }
        }
        if (structure !== desk.structure || paintMode != desk.mode || accent != paintedAccent) {
            structure = desk.structure
            if (paintMode != desk.mode) {
                val editable = input
                keyListener = if (desk.mode == Mode.READ) null else editable
                paintMode = desk.mode
            }
            isCursorVisible = paintMode != Mode.READ
            decorate()
        }
        // A page or a source file over the window takes the keys.
        isEnabled = desk.ready && !desk.busy && desk.panel != Panel.APP
    }
    private fun decorate() {
        if (composing || !desk.ready || bufferRevision != desk.revision) return
        val buffer = text ?: return
        val wanted = linkedSetOf<Span>()
        if (paintMode != Mode.RAW) {
            if (!desk.annotationsReady || structure !== desk.structure) return
            var first = 0
            var last = buffer.length
            if (last > LONG_NOTE) {
                val view = layout ?: return
                if (height <= 0) return
                first = view.getLineStart(view.getLineForVertical((scrollY - height).coerceAtLeast(0)))
                last = min(last, view.getLineEnd(view.getLineForVertical(scrollY + 2 * height)))
            }
            fun want(kind: String, range: MarkRange) {
                val start = maxOf(first, range.start)
                val end = minOf(last, range.end)
                if (start < end) wanted.add(Span(kind, start, end))
            }
            structure?.styles?.forEach(first, last) { want(it.kind, it) }
            if (paintMode == Mode.READ) structure?.destinations?.forEach(first, last) { want("underline", it) }
        }
        // Android moves spans with the text. Keep every style already in the right place,
        // and only touch spans installed here, never an IME, selection or accessibility span.
        val retained = mutableMapOf<Span, List<Any>>()
        for ((old, styles) in owned) {
            val actual = Span(old.kind, buffer.getSpanStart(styles.first()), buffer.getSpanEnd(styles.first()))
            if (paintedAccent == accent && wanted.remove(actual)) retained[actual] = styles
            else styles.forEach { buffer.removeSpan(it) }
        }
        for (span in wanted) {
            val kind = span.kind
            val styles = when (kind) {
                "heading1", "heading2", "heading3", "heading4", "heading5", "heading6" -> listOf(
                    StyleSpan(Typeface.BOLD), RelativeSizeSpan(1.50f - min(5, kind.last().digitToInt() - 1) * 0.09f))
                "strong" -> listOf(StyleSpan(Typeface.BOLD))
                "italic" -> listOf(StyleSpan(Typeface.ITALIC))
                "strike" -> listOf(StrikethroughSpan())
                "code" -> listOf(TypefaceSpan("monospace"), BackgroundColorSpan(0x2283A595))
                "link", "tag", "quote", "task" -> listOf(ForegroundColorSpan(accent))
                "underline" -> listOf(UnderlineSpan())
                else -> continue
            }
            styles.forEach { buffer.setSpan(it, span.start, span.end, Spanned.SPAN_EXCLUSIVE_EXCLUSIVE) }
            retained[span] = styles
        }
        owned = retained
        paintedAccent = accent
    }
    /** Inserts a candidate only while the caret still follows the text it was ranked for. */
    fun complete(candidate: Candidate): Boolean {
        if (composing || desk.mode == Mode.READ || hasSelection() ||
            linkQuery(text, selectionStart) != desk.matchingQuery) return false
        replace("[[" + candidate.insert + "]]", completion = true)
        return true
    }
    override fun onKeyDown(keyCode: Int, event: KeyEvent): Boolean {
        val first = desk.matching.firstOrNull()
        if (keyCode == KeyEvent.KEYCODE_TAB && event.hasNoModifiers() && first != null && complete(first)) return true
        return super.onKeyDown(keyCode, event)
    }
    fun replace(value: String, delta: Int = 0, completion: Boolean = false) {
        if (composing || desk.mode == Mode.READ) return
        requestFocus()
        var start = minOf(selectionStart, selectionEnd).coerceAtLeast(0)
        val end = maxOf(selectionStart, selectionEnd).coerceAtLeast(0)
        if (completion) {
            val from = (start - 96).coerceAtLeast(0)
            val marker = TextUtils.substring(text, from, start).lastIndexOf("[[")
            if (marker == -1) return
            start = from + marker
        }
        text.replace(start, end, value)
        setSelection((start + value.length + delta).coerceIn(0, length()))
        snapshot(immediate = false)
    }
}

/** Names a field for a screen reader. A content description can get in the way of the text in it, a hint does not. */
internal fun EditText.speakAs(name: String) {
    accessibilityDelegate = object : View.AccessibilityDelegate() {
        override fun onInitializeAccessibilityNodeInfo(host: View, info: AccessibilityNodeInfo) {
            super.onInitializeAccessibilityNodeInfo(host, info)
            info.hintText = name
            if (text.isNullOrEmpty()) {
                info.text = name
                info.isShowingHintText = true
            }
        }
    }
}
