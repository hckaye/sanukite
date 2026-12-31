package app.sanukite

import android.app.Activity
import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.graphics.Typeface
import android.os.Build
import android.os.Bundle
import android.os.Parcelable
import android.text.*
import android.text.style.*
import android.util.TypedValue
import android.view.DragEvent
import android.view.Gravity
import android.view.GestureDetector
import android.view.KeyEvent
import android.view.MotionEvent
import android.view.ScaleGestureDetector
import android.view.View
import android.view.ViewConfiguration
import android.view.accessibility.AccessibilityNodeInfo
import android.view.inputmethod.BaseInputConnection
import android.view.inputmethod.EditorInfo
import android.view.inputmethod.InputConnection
import android.view.inputmethod.InputConnectionWrapper
import android.view.inputmethod.InputMethodManager
import android.widget.EditText
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.core.view.ViewCompat
import androidx.core.view.inputmethod.EditorInfoCompat
import androidx.core.view.inputmethod.InputConnectionCompat
import androidx.core.widget.doOnTextChanged
import kotlin.math.abs
import kotlin.math.max
import kotlin.math.min
import kotlin.math.roundToInt

/** What the editor asks a keyboard, the clipboard and other apps for. */
private val ATTACHED_TYPES = arrayOf("image/*", "audio/*", "video/*", "application/pdf")

/** Live styling is implemented as spans, so the source text and undo stack stay plain.
 *  With a [writer], this is the reading view beside it: it shows the text of the note and never changes it. */
class NativeEditor(context: Context, private val desk: Desk, private val writer: NativeEditor? = null) : EditText(context) {
    /** The reading view beside this one goes along when this one scrolls. */
    internal var reader: NativeEditor? = null
    /** Beside a reading view stands the source. */
    private val showing get() = if (writer != null) Mode.READ else if (desk.mode == Mode.SPLIT) Mode.RAW else desk.mode
    private var owned = mutableMapOf<Span, List<Any>>()
    private var loading = false
    private var shown = -1
    private var bufferRevision = -1L
    private var structure: Structure? = null
    private var paintMode: Mode? = null
    private var accent = 0
    private var paintedAccent = 0
    /** The colour of links that lead nowhere yet. */
    private var muted = 0
    private var paintedMuted = 0
    private var paintedMissing = emptySet<String>()
    private var codeFace = Typeface.MONOSPACE
    private var paintedCode = codeFace
    private var spelling = true
    private var paintedSize = 0
    private var paintedSpacing = 0
    internal var linkSpot by mutableStateOf<LinkSpot?>(null)
        private set
    private var embedded = emptyList<NoteEmbed>()
    private val cards = mutableListOf<NoteEmbedSpan>()
    private var pictured = emptyList<NotePicture>()
    private val pictures = mutableListOf<PictureSpan>()
    private val rows = mutableListOf<TableRowSpan>()
    /** Tables that were measured already. Text beside them changes more often than they do. */
    private var measured = HashMap<TableLook, TableLayout>()
    private val formulas = mutableMapOf<Formula, List<ReplacementSpan>>()
    private var drawsFormulas = false
    private val room get() = width - totalPaddingLeft - totalPaddingRight
    private fun dp(value: Int) = (value * resources.displayMetrics.density).toInt()
    private val searchHighlight = BackgroundColorSpan(0x70FFB52E)
    private val input by lazy { keyListener }
    private val capture = Runnable { snapshot(immediate = false) }
    private var restyleQueued = false
    private val restyle = Runnable { restyleQueued = false; steadily { decorate() } }
    private fun scheduleRestyle() {
        if (!restyleQueued && length() > LONG_NOTE) {
            restyleQueued = true
            postDelayed(restyle, 40)
        }
    }
    /** Where the text beside this view took it last. Someone who scrolled on by hand is left alone. */
    private var followed = 0
    private var held: Hold? = null
    private val steady = Runnable { step() }
    private val pageHeight get() = height - totalPaddingTop - totalPaddingBottom
    /** A finger is on the text, so the page is its own. */
    private var finger = false
    /** The finger leaves the text just now. The caret goes to where it was. */
    private var lifting = false
    /** Since the last frame a person or a command moved the caret. */
    private var caretMoved = false
    /** What live preview shows of the source: the lines of the selection, and the marker that the caret touches. */
    private data class Revealed(val start: Int, val end: Int, val marker: Int)
    private var revealed: Revealed? = null
    val composing get() = BaseInputConnection.getComposingSpanStart(text) >= 0
    /** Many keyboards compose every word. A button or a shortcut takes the word as it stands and goes on. */
    fun settle() {
        if (!composing) return
        clearComposingText()
        context.getSystemService(InputMethodManager::class.java)?.restartInput(this)
        snapshot()
    }
    private val taps = GestureDetector(context, object : GestureDetector.SimpleOnGestureListener() {
        private var initial = -1L
        private var mode: Mode? = null
        private var y = 0
        override fun onDown(event: MotionEvent): Boolean {
            initial = if (hasSelection()) -1L else desk.revision
            mode = showing
            y = scrollY
            return true
        }
        override fun onSingleTapConfirmed(event: MotionEvent): Boolean {
            val parsed = structure ?: return false
            // The keyboard may have settled its word since the finger came down.
            if (initial != desk.revision || !isAttachedToWindow || desk.busy || desk.panel != Panel.CLOSED || shown != desk.display ||
                !desk.annotationsReady || parsed !== desk.structure || mode != showing ||
                composing || hasSelection() || scrollY != y) return false
            val lines = layout ?: return false
            val vertical = event.y.toInt() - totalPaddingTop + scrollY
            if (vertical !in 0 until lines.height) return false
            val line = lines.getLineForVertical(vertical)
            val x = event.x - totalPaddingLeft + scrollX
            val start = lines.getLineStart(line)
            val end = lines.getLineEnd(line)
            boxUnder(event, parsed)?.let { tick(it); return true }
            if (x !in lines.getLineLeft(line)..lines.getLineRight(line)) return false
            val offset = getOffsetForPosition(event.x, event.y)
            if (mode != Mode.READ)
                return event.metaState and KeyEvent.META_CTRL_ON != 0 && follow(parsed, offset)
            val card = cards.firstOrNull { it.note.link.start in start until end }
            val picture = pictures.firstOrNull { it.picture.link.start in start until end }
            val row = rows.firstOrNull { text.getSpanStart(it) in start until end }
            if (card != null) {
                val heading = card.note.link.target.substringAfter('#', "").ifBlank { null }
                desk.go(card.note.path, heading = heading)
            } else if (picture != null) desk.resolve(picture.picture.link.target)
            else if (row != null) {
                val cell = row.cellAt((x - lines.getLineLeft(line)).toInt()) ?: return false
                if (cell.target != null) desk.resolve(cell.target) else desk.openWeb(cell.web ?: return false)
            } else return follow(parsed, offset)
            return true
        }
    })
    /** The box of a task at the place of a tap. */
    private fun boxUnder(event: MotionEvent, parsed: Structure): Pair<Int, String>? {
        val lines = layout ?: return null
        val vertical = event.y.toInt() - totalPaddingTop + scrollY
        if (vertical !in 0 until lines.height) return null
        val line = lines.getLineForVertical(vertical)
        val task = parsed.taskIn(text, lines.getLineStart(line), lines.getLineEnd(line)) ?: return null
        return task.takeIf { boxAt(lines, it.first, event.x - totalPaddingLeft + scrollX) }
    }
    /** The same where live preview draws the box. A tap on it does not bring the caret there. */
    private fun drawnBoxUnder(event: MotionEvent): Int? {
        val parsed = structure ?: return null
        if (paintMode != Mode.LIVE || !isEnabled || hasSelection() || !desk.annotationsReady || parsed !== desk.structure) return null
        val box = boxUnder(event, parsed)?.first ?: return null
        return box.takeIf { text.getSpans(it, it + 1, GlyphSpan::class.java).isNotEmpty() }
    }
    /** A finger needs more room than the three characters of a box have. */
    private fun boxAt(lines: Layout, mark: Int, x: Float): Boolean {
        val one = lines.getPrimaryHorizontal(mark - 1)
        val other = lines.getPrimaryHorizontal(mark + 2)
        val room = ((dp(48) - abs(other - one)) / 2).coerceAtLeast(0f)
        return x in min(one, other) - room..max(one, other) + room
    }
    private fun tick(task: Pair<Int, String>) {
        if (writer != null) {
            if (writer.length() == length() && !desk.busy) writer.tick(task)
            return
        }
        text.replace(task.first, task.first + 1, task.second)
        snapshot(immediate = false)
    }
    /** Opens what a place of the text leads to: a note, a file or the browser. */
    private fun follow(parsed: Structure, offset: Int): Boolean {
        val link = parsed.destinations.at(offset)
        if (link != null) desk.resolve(link.target)
        else desk.openWeb((parsed.addresses.at(offset) ?: return false).target)
        return true
    }
    /** Follows the link at the caret, or ticks the task in its line. */
    fun activate(): Boolean {
        settle()
        val parsed = structure ?: return false
        val caret = selectionStart
        if (caret < 0 || !isEnabled || !desk.annotationsReady || parsed !== desk.structure) return false
        if (follow(parsed, caret) || caret > 0 && follow(parsed, caret - 1)) return true
        val (start, line) = touchedLines(text, caret, caret)
        tick(parsed.taskIn(text, start, start + line.all.length) ?: return false)
        return true
    }
    private val pinch = ScaleGestureDetector(context, object : ScaleGestureDetector.SimpleOnScaleGestureListener() {
        private var size = 0f
        override fun onScaleBegin(detector: ScaleGestureDetector): Boolean {
            size = desk.preferences.size.toFloat()
            return true
        }
        override fun onScale(detector: ScaleGestureDetector): Boolean {
            size = (size * detector.scaleFactor).coerceIn(12f, 36f)
            if (size.roundToInt() != desk.preferences.size) desk.preferences.textSize(size.roundToInt())
            return true
        }
    }).apply { isQuickScaleEnabled = false }
    private var pinching = false
    /** The drawn box that the finger went down on. */
    private var pressedBox: Int? = null
    override fun onTouchEvent(event: MotionEvent): Boolean {
        val leaves = event.actionMasked == MotionEvent.ACTION_UP || event.actionMasked == MotionEvent.ACTION_CANCEL
        if (event.actionMasked == MotionEvent.ACTION_DOWN) {
            finger = true
            held = null
            pressedBox = drawnBoxUnder(event)
        }
        if (leaves) {
            finger = false
            lifting = true
        }
        try { return touch(event) } finally { lifting = false }
    }
    private fun touch(event: MotionEvent): Boolean {
        pinch.onTouchEvent(event)
        if (event.actionMasked == MotionEvent.ACTION_DOWN) pinching = false
        else if (event.actionMasked == MotionEvent.ACTION_POINTER_DOWN && !pinching) {
            // The text lets go of the first finger. What both do from here on changes its size.
            pinching = true
            val cancel = MotionEvent.obtain(event)
            cancel.action = MotionEvent.ACTION_CANCEL
            taps.onTouchEvent(cancel)
            super.onTouchEvent(cancel)
            cancel.recycle()
        }
        if (pinching) return true
        taps.onTouchEvent(event)
        if (event.actionMasked == MotionEvent.ACTION_UP && pressedBox != null && drawnBoxUnder(event) == pressedBox &&
            event.eventTime - event.downTime < ViewConfiguration.getLongPressTimeout()) {
            // The word that the keyboard still composes would hold the tap back.
            settle()
            val cancel = MotionEvent.obtain(event)
            cancel.action = MotionEvent.ACTION_CANCEL
            super.onTouchEvent(cancel)
            cancel.recycle()
            return true
        }
        return super.onTouchEvent(event)
    }
    /** Android underlines words only while this is true. What the keyboard offers does not depend on it. */
    override fun isSuggestionsEnabled() = spelling && super.isSuggestionsEnabled()
    private fun checkSpelling(on: Boolean) {
        spelling = on
        if (!on) text.getSpans(0, length(), SuggestionSpan::class.java).forEach { text.removeSpan(it) }
    }
    override fun onGenericMotionEvent(event: MotionEvent): Boolean {
        val turn = event.getAxisValue(MotionEvent.AXIS_VSCROLL)
        // The person scrolls, so the page is theirs.
        if (event.actionMasked == MotionEvent.ACTION_SCROLL) held = null
        if (event.actionMasked != MotionEvent.ACTION_SCROLL || event.metaState and KeyEvent.META_CTRL_ON == 0 || turn == 0f)
            return super.onGenericMotionEvent(event)
        desk.resizeText(if (turn > 0) 1 else -1)
        return true
    }
    init {
        // What an earlier view kept leads back to that view.
        if (writer == null) desk.texts.clear()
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
        speakAs(if (writer == null) "Markdown body" else "Reading view", ::activate)
        ViewCompat.setOnReceiveContentListener(this, ATTACHED_TYPES) { _, content ->
            if (receive(content.clip, content)) null else content
        }
        doOnTextChanged { value, start, before, count ->
            if (!loading && writer == null && value != null) {
                clearMatch()
                desk.changed(start, before, count, value.length)
                bufferRevision = desk.revision
                removeCallbacks(capture)
                postDelayed(capture, 90)
            }
        }
        setOnScrollChangeListener { _, _, y, _, _ ->
            if (!loading && writer == null) {
                desk.scroll = y
                rememberPlace()
            }
            reader?.follow()
            scheduleRestyle()
            if (linkSpot != null) locateLink()
        }
        addOnLayoutChangeListener { _, l, t, r, b, oldL, oldT, oldR, oldB ->
            if (writer == null && shown == desk.display && (r - l != oldR - oldL || b - t != oldB - oldT)) {
                // The keyboard, a bar or another window size. What could be seen before still can.
                val before = if (r - l != oldR - oldL) desk.place else spot(pageHeight + (oldB - oldT) - (b - t))
                held?.again() ?: before?.let { hold(Hold(it)) }
            }
            if (r - l != oldR - oldL) {
                if (embedded.isNotEmpty()) applyEmbeds(embedded)
                if (pictured.isNotEmpty()) applyPictures(pictured)
                applyTables()
                applyFormulas()
            }
            if (r - l != oldR - oldL || b - t != oldB - oldT) {
                if (writer != null) post(::follow)
                scheduleRestyle()
                if (linkSpot != null) post(::locateLink)
            }
        }
    }
    override fun onCreateInputConnection(outAttrs: EditorInfo): InputConnection? {
        var connection = super.onCreateInputConnection(outAttrs) ?: return null
        // From Android 12 on, the system offers pictures of the keyboard, the clipboard and a drag by itself.
        if (Build.VERSION.SDK_INT < 31) {
            EditorInfoCompat.setContentMimeTypes(outAttrs, ATTACHED_TYPES)
            connection = InputConnectionCompat.createWrapper(this, connection, outAttrs)
        }
        return object : InputConnectionWrapper(connection, false) {
            override fun commitText(text: CharSequence?, newCursorPosition: Int): Boolean {
                if (newCursorPosition == 1 && text?.toString() == "\n" && continueList()) return true
                return super.commitText(text, newCursorPosition)
            }
            override fun finishComposingText(): Boolean {
                val result = super.finishComposingText()
                // Some IMEs only remove composing spans on confirmation, without a text edit.
                post { if (isAttachedToWindow && !composing) snapshot(immediate = false) }
                return result
            }
        }
    }
    /** Takes pictures and files. Text is left to the system. */
    private fun receive(clip: ClipData?, hold: Any?): Boolean {
        val found = files(clip)
        if (found.isEmpty() || showing == Mode.READ || !isEnabled) return false
        desk.pick(Picked(found, hold = hold))
        return true
    }
    override fun onTextContextMenuItem(id: Int): Boolean {
        if (Build.VERSION.SDK_INT < 31 && (id == android.R.id.paste || id == android.R.id.pasteAsPlainText) &&
            receive(context.getSystemService(ClipboardManager::class.java)?.primaryClip, null)) return true
        return super.onTextContextMenuItem(id)
    }
    override fun onDragEvent(event: DragEvent): Boolean {
        if (Build.VERSION.SDK_INT < 31 && event.action == DragEvent.ACTION_DROP && files(event.clipData).isNotEmpty() &&
            showing != Mode.READ && isEnabled) {
            setSelection(getOffsetForPosition(event.x, event.y))
            return receive(event.clipData, (context as? Activity)?.requestDragAndDropPermissions(event))
        }
        return super.onDragEvent(event)
    }
    fun snapshot(immediate: Boolean = true) {
        removeCallbacks(capture)
        if (writer != null || loading || shown != desk.display || bufferRevision != desk.revision) return
        if (selectionStart >= 0 && selectionEnd >= 0) {
            desk.cursor = selectionStart
            desk.cursorEnd = selectionEnd
        }
        desk.scroll = scrollY
        rememberPlace()
        if (desk.dirty) desk.snapshot(length(), composing, immediate) { start, end ->
            if (start == 0 && end == length()) text.toString() else TextUtils.substring(text, start, end)
        }
    }
    override fun onSelectionChanged(start: Int, end: Int) {
        super.onSelectionChanged(start, end)
        // EditText dispatches from its superclass initializer as well.
        if (shown > 0 && writer == null && !loading && start >= 0 && end >= 0) {
            desk.cursor = start
            desk.cursorEnd = end
            caretMoved = true
            if (paintMode != Mode.READ && !hasSelection()) {
                // After a tap the line stays under the finger. Otherwise the page goes along with the caret.
                if (!finger && !lifting) hold(Hold(end, Aim.Caret), soon = true)
                else spot()?.takeIf { it.line == end }?.let { hold(Hold(it), soon = true) }
            }
            if (paintMode == Mode.LIVE && desk.annotationsReady && bufferRevision == desk.revision && !restyleQueued &&
                lookedAt() != revealed) {
                restyleQueued = true
                post(restyle)
            }
            // A caret that moves without an edit leaves the link that the candidates are for.
            // An edit moves the caret first and reports its change right after.
            if (desk.matching.isNotEmpty()) post {
                if (desk.settledMatching && (hasSelection() || linkQuery(text, selectionStart) != desk.matchingQuery))
                    desk.dismissMatching()
            }
        }
    }
    internal fun update(foreground: Int, primary: Int, face: Typeface, code: Typeface, embeds: Drawn<NoteEmbed>,
                        images: Drawn<NotePicture>, faded: Int = foreground) {
        val preferences = desk.preferences
        val along = scrollY == followed
        // Another view, size or look keeps the place on the page.
        val place = if (writer == null && shown == desk.display && held == null) spot() else null
        val repaint = currentTextColor != foreground || accent != primary || typeface != face ||
            paintedSize != preferences.size || paintedSpacing != preferences.spacing
        if (currentTextColor != foreground) setTextColor(foreground)
        if (accent != primary) {
            accent = primary
            highlightColor = androidx.core.graphics.ColorUtils.setAlphaComponent(primary, 76)
            if (android.os.Build.VERSION.SDK_INT >= 29) {
                textCursorDrawable?.mutate()?.let { it.setTint(primary); textCursorDrawable = it }
                textSelectHandle?.mutate()?.let { it.setTint(primary); setTextSelectHandle(it) }
                textSelectHandleLeft?.mutate()?.let { it.setTint(primary); setTextSelectHandleLeft(it) }
                textSelectHandleRight?.mutate()?.let { it.setTint(primary); setTextSelectHandleRight(it) }
            }
        }
        muted = faded
        if (typeface != face) typeface = face
        codeFace = code
        if (spelling != preferences.spelling) checkSpelling(preferences.spelling)
        if (paintedSize != preferences.size) {
            paintedSize = preferences.size
            setTextSize(TypedValue.COMPLEX_UNIT_SP, paintedSize.toFloat())
        }
        if (paintedSpacing != preferences.spacing) {
            paintedSpacing = preferences.spacing
            setLineSpacing(0f, paintedSpacing / 10f)
        }
        // Below the last line there is room for two more, also with large letters.
        maxOf(4 * paddingTop, 2 * lineHeight).let { if (paddingBottom != it) setPadding(paddingLeft, paddingTop, paddingRight, it) }
        if (repaint) measured.clear()
        if (writer != null) mirror()
        else if (shown != desk.display) {
            val index = desk.cursor
            val end = desk.cursorEnd
            val y = desk.scroll
            val target = desk.place
            loading = true
            removeCallbacks(capture)
            removeCallbacks(restyle)
            restyleQueued = false
            // Moving to a heading changes display, but keeps the same native undo buffer.
            if (bufferRevision != desk.revision) {
                val texts = desk.texts
                // A new name of the note does not touch its text either.
                if (texts.shown != desk.note.path || !text.contentEquals(desk.source)) {
                    if (texts.shown != desk.note.path) keepText()
                    if (!bringBack(desk.note.path)) {
                        setText(desk.source)
                        owned.clear()
                    }
                    embedded = emptyList()
                    cards.clear()
                    pictured = emptyList()
                    pictures.clear()
                    rows.clear()
                    formulas.clear()
                }
                texts.shown = desk.note.path
                bufferRevision = desk.revision
                structure = null
            }
            setSelection(index.coerceIn(0, length()), end.coerceIn(0, length()))
            shown = desk.display
            val generation = shown
            loading = false
            // Where the person was, or a jump: near the top, so that what follows can be read.
            hold(if (target != null) Hold(target) else Hold(index, Aim.At(.12f)))
            post {
                if (shown != generation || desk.display != generation) return@post
                // An earlier version of the app kept only the distance from the start of the note.
                if (target == null && y != 0) {
                    scrollTo(0, y)
                    spot()?.let { hold(Hold(it)) }
                }
                scheduleRestyle()
            }
        }
        val changed = structure !== desk.structure || paintMode != showing || accent != paintedAccent ||
            codeFace !== paintedCode || muted != paintedMuted || desk.missing != paintedMissing
        if (changed) {
            structure = desk.structure
            if (paintMode != showing) {
                val editable = input
                keyListener = if (showing == Mode.READ) null else editable
                paintMode = showing
            }
            isCursorVisible = paintMode != Mode.READ
            decorate()
        }
        if (changed || repaint) {
            applyTables()
            applyFormulas()
        }
        // What belongs to an earlier text stays where it is until the new one is ready.
        val cardsChange = embeds.revision == desk.revision && (embedded != embeds.items || repaint && embedded.isNotEmpty())
        val picturesChange = images.revision == desk.revision && (pictured !== images.items || repaint && pictured.isNotEmpty())
        if (cardsChange) applyEmbeds(embeds.items)
        if (picturesChange) applyPictures(images.items)
        if (changed || repaint || cardsChange || picturesChange) {
            if (writer == null) held?.again() ?: place?.let { hold(Hold(it)) }
            else if (along) post(::follow)
        }
        // A page or a source file over the window takes the keys.
        isEnabled = desk.ready && !desk.busy && desk.panel != Panel.APP
    }
    /** The line to come back to: the one with the caret when it can be seen on a page of this height, or else the top one. */
    private fun spot(page: Int = pageHeight): Spot? {
        val lines = layout ?: return null
        if (page <= 1 || lines.lineCount == 0) return null
        if (paintMode != Mode.READ && selectionEnd >= 0) {
            val line = lines.getLineForOffset(selectionEnd)
            val below = lines.getLineTop(line) - scrollY
            if (below >= 0 && lines.getLineBottom(line) - scrollY <= page) return Spot(selectionEnd, below)
        }
        var top = lines.getLineForVertical(scrollY)
        // A line that is cut at the edge is not the one that is being read.
        if (lines.getLineTop(top) < scrollY && top < lines.lineCount - 1) top++
        return Spot(lines.getLineStart(top), lines.getLineTop(top) - scrollY)
    }
    /** What another view of the same tab, or the next start, goes back to. */
    private fun rememberPlace() {
        val hold = held
        val aim = hold?.aim
        val now = if (hold != null && aim is Aim.Below) Spot(hold.line, aim.distance) else spot()
        if (now != null) desk.place = now
    }
    /** Keeps a line at its place while the heights around it change. With [soon], the first look waits for the next
     *  frame, since the text may be about to change. */
    private fun hold(next: Hold, soon: Boolean = false) {
        held = next
        removeCallbacks(steady)
        if (soon) postOnAnimation(steady) else step()
        // The page belongs to the finger that is on it.
        if (finger) held = null
    }
    private fun step() {
        val hold = held ?: return
        val lines = layout
        val page = pageHeight
        var moved = false
        if (lines != null && page > 1) {
            val follows = hold.aim == Aim.Caret
            val line = lines.getLineForOffset((if (follows) selectionEnd else hold.line).coerceIn(0, length()))
            val top = lines.getLineTop(line)
            val place = hold.aim.place(top - scrollY, lines.getLineBottom(line) - top, page, totalPaddingBottom)
            if (!follows) hold.aim = Aim.Below(place)
            val goal = (top - place).coerceIn(0, (lines.height - page).coerceAtLeast(0))
            moved = goal != scrollY
            if (moved) scrollTo(scrollX, goal)
        }
        if (hold.goesOn(moved)) postOnAnimation(steady)
        else {
            held = null
            rememberPlace()
        }
    }
    /** Changes how the text looks without moving the line that is being read. */
    private fun steadily(change: () -> Unit) {
        val place = if (writer == null && held == null && shown == desk.display) spot() else null
        val along = scrollY == followed
        change()
        if (writer == null) held?.again() ?: place?.let { hold(Hold(it)) }
        else if (along) follow()
    }
    /** Android calls this after every change of the text, also after one of its styles, and before a frame.
     *  Only a caret that moved takes the page along. */
    override fun bringPointIntoView(offset: Int): Boolean {
        val aim = held?.aim
        return caretMoved && (aim == null || aim == Aim.Caret) && super.bringPointIntoView(offset)
    }
    override fun onPreDraw(): Boolean {
        val drawn = super.onPreDraw()
        caretMoved = false
        return drawn
    }
    /** Takes the text of the note once it was read, and only the part of it that differs. */
    private fun mirror() {
        shown = desk.display
        if (bufferRevision == desk.revision || !desk.annotationsReady) return
        loading = true
        val change = propertyEdit(text.toString(), desk.source)
        if (change.start != change.end || change.value.isNotEmpty()) text.replace(change.start, change.end, change.value)
        bufferRevision = desk.revision
        loading = false
        post(::follow)
    }
    /** Shows the place that the text beside this view shows at its top. */
    private fun follow() {
        val lines = writer?.layout ?: return
        val own = layout ?: return
        if (writer.length() != length()) return
        val top = lines.getLineForVertical((writer.scrollY - writer.totalPaddingTop).coerceAtLeast(0))
        val line = own.getLineForOffset(lines.getLineStart(top))
        val last = (own.height + totalPaddingTop + totalPaddingBottom - height).coerceAtLeast(0)
        followed = if (writer.scrollY == 0) 0 else (own.getLineTop(line) + totalPaddingTop).coerceAtMost(last)
        scrollTo(0, followed)
    }
    /** The text of a tab as this view held it. [drawn] are the pictures and tables that the text carries along. */
    private class Kept(val hash: Int, val state: Parcelable, val owned: MutableMap<Span, List<Any>>,
                       val accent: Int, val muted: Int, val code: Typeface, val drawn: List<Any>)
    /** Puts the text of a tab away before another one takes its place. */
    private fun keepText() {
        val path = desk.texts.shown
        if (path !in desk.tabs) return
        clearMatch()
        val state = runCatching { onSaveInstanceState() }.getOrNull() ?: return
        desk.texts.keep(path, length(), Kept(text.toString().hashCode(), state, owned, paintedAccent, paintedMuted, paintedCode,
            cards + pictures + rows + formulas.values.flatten()))
    }
    /** Shows the text of a tab with its undo history. False when the note says something else by now. */
    private fun bringBack(path: String): Boolean {
        val kept = desk.texts.take(path) as? Kept ?: return false
        if (kept.hash != desk.source.hashCode()) return false
        runCatching { onRestoreInstanceState(kept.state) }
        if (!text.contentEquals(desk.source)) return false
        kept.drawn.forEach { text.removeSpan(it) }
        owned = kept.owned
        paintedAccent = kept.accent
        paintedMuted = kept.muted
        paintedCode = kept.code
        return true
    }
    private fun applyEmbeds(notes: List<NoteEmbed>) {
        cards.forEach { text.removeSpan(it) }
        cards.clear()
        embedded = notes
        val available = room
        if (available <= 0 || paintMode != Mode.READ || !desk.annotationsReady || bufferRevision != desk.revision) return
        for (note in notes) {
            val link = note.link
            if (link.start < 0 || link.end > length() || link.start >= link.end) continue
            val card = NoteEmbedSpan(note, available, paint, accent, lineSpacingMultiplier)
            text.setSpan(card, link.start, link.end, Spanned.SPAN_EXCLUSIVE_EXCLUSIVE)
            cards.add(card)
        }
    }
    private fun applyPictures(images: List<NotePicture>) {
        pictures.forEach { text.removeSpan(it) }
        pictures.clear()
        pictured = images
        if (room <= 0 || paintMode != Mode.READ || !desk.annotationsReady || bufferRevision != desk.revision) return
        for (image in images) {
            val link = image.link
            if (link.start < 0 || link.end > length() || link.start >= link.end) continue
            val picture = PictureSpan(image, room, resources.displayMetrics.density, lineSpacingMultiplier)
            text.setSpan(picture, link.start, link.end, Spanned.SPAN_EXCLUSIVE_EXCLUSIVE)
            pictures.add(picture)
        }
    }
    private fun applyTables() {
        rows.forEach { text.removeSpan(it) }
        rows.clear()
        val before = measured
        measured = HashMap()
        val parsed = structure ?: return
        if (room <= 0 || paintMode != Mode.READ || parsed.tables.isEmpty() || !desk.annotationsReady ||
            parsed !== desk.structure || bufferRevision != desk.revision) return
        var cells = 0
        val missing = desk.missing
        val (found, faded) = accent to muted
        val ink: (TableCell) -> Int = { cell -> if (cell.target != null && cell.target in missing) faded else found }
        for (table in parsed.tables) {
            cells += table.rows.size * table.align.size
            // The rest of a very large note keeps its source.
            if (cells > 3000 || table.end > length()) break
            val inset = parsed.read.margin(table.start)
            val look = TableLook(table.align, table.rows, (room - dp(inset)).coerceAtLeast(1))
            val drawn = before[look] ?: TableLayout(table, look.width, paint)
            measured[look] = drawn
            for ((line, range) in tableLines(text, table).withIndex()) {
                val row = when { line == 0 -> 0; line == 1 -> null; line - 1 < table.rows.size -> line - 1; else -> break }
                val span = TableRowSpan(drawn, row, ink, lineSpacingMultiplier)
                text.setSpan(span, range.first, range.last + 1, Spanned.SPAN_EXCLUSIVE_EXCLUSIVE)
                rows.add(span)
            }
        }
    }
    private fun applyFormulas() {
        formulas.values.forEach { spans -> spans.forEach { text.removeSpan(it) } }
        formulas.clear()
        // The source beside a reading view must not stop the pictures of that view.
        if (paintMode != Mode.READ && !drawsFormulas) return
        drawsFormulas = paintMode == Mode.READ
        val waiting = if (drawsFormulas) placeFormulas() else emptyList()
        desk.drawFormulas(waiting) { steadily { placeFormulas() } }
    }
    /** Shows the pictures that are ready and returns the others, each with the width it has. */
    private fun placeFormulas(): List<Pair<FormulaLook, Int>> {
        val parsed = structure ?: return emptyList()
        if (room <= 0 || paintMode != Mode.READ || parsed.math.isEmpty() || !desk.annotationsReady ||
            parsed !== desk.structure || bufferRevision != desk.revision) return emptyList()
        val waiting = mutableListOf<Pair<FormulaLook, Int>>()
        beginBatchEdit()
        for (formula in parsed.math.take(1000)) {
            if (formula in formulas || formula.end > length()) continue
            val size = textSize * 1.12f * if (formula.heading > 0) headingScale(formula.heading) else 1f
            val look = FormulaLook(formula.tex, formula.display, size, currentTextColor)
            val available = (room - dp(parsed.read.margin(formula.start))).coerceAtLeast(1)
            val picture = desk.formulas[look]
            if (picture == null || !picture.fits(available)) {
                if (picture != null || look !in desk.formulas) waiting.add(look to available)
                continue
            }
            formulas[formula] = tableLines(text, formula).mapIndexed { line, range ->
                val span = if (line > 0) SpentLineSpan()
                    else FormulaSpan(picture, formula.tex, available, formula.alone, lineSpacingMultiplier)
                text.setSpan(span, range.first, range.last + 1, Spanned.SPAN_EXCLUSIVE_EXCLUSIVE)
                span
            }
        }
        endBatchEdit()
        return waiting
    }
    private fun headingScale(level: Int) = 1.50f - min(5, level - 1) * 0.09f
    private fun MarkIndex<Span>.margin(at: Int): Int {
        var total = 0
        forEach(at, at + 1) { total += when { it.kind.startsWith("item") -> 20; it.kind == "inset" -> 16; else -> 0 } }
        return total
    }
    /** The lines of the selection, whose marks live preview shows. */
    private fun lookedAt(): Revealed? {
        val from = minOf(selectionStart, selectionEnd)
        if (paintMode != Mode.LIVE || from < 0) return null
        val end = text.indexOf('\n', maxOf(selectionStart, selectionEnd)).let { if (it < 0) length() else it }
        return Revealed(text.lastIndexOf('\n', from - 1) + 1, end, structure?.markerAt(selectionEnd) ?: -1)
    }
    /** The rest of a line keeps its look while the caret is on it. A bullet or a box stays until the caret touches it. */
    private fun Revealed.hides(mark: Span) = when (mark.kind) {
        "hidden", "rule" -> mark.end <= start || mark.start >= end
        "bullet", "checked", "unchecked" -> mark.start != marker
        "lead" -> mark.end != marker
        else -> true
    }
    private fun decorate() {
        // Many keyboards compose a word as soon as the caret is in it. Styles do not disturb that.
        if (composing && !desk.annotationsReady || !desk.ready || bufferRevision != desk.revision) return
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
            val now = lookedAt()
            revealed = now
            val missing = desk.missing
            val links = structure?.destinations
            fun lost(at: Int) = missing.isNotEmpty() && links?.at(at)?.target.let { it != null && it in missing }
            val marks = if (paintMode == Mode.READ) structure?.read else structure?.live
            marks?.forEach(first, last) { mark ->
                val start = maxOf(first, mark.start)
                val end = minOf(last, mark.end)
                if (start < end && (now == null || now.hides(mark)))
                    wanted.add(Span(if (mark.kind == "link" && lost(mark.start)) "missing" else mark.kind, start, end))
            }
        }
        // Android moves spans with the text. Keep every style already in the right place,
        // and only touch spans installed here, never an IME, selection or accessibility span.
        val retained = mutableMapOf<Span, List<Any>>()
        // Light text means a dark page.
        val dark = android.graphics.Color.luminance(currentTextColor) > .5f
        beginBatchEdit()
        for ((old, styles) in owned) {
            val actual = Span(old.kind, buffer.getSpanStart(styles.first()), buffer.getSpanEnd(styles.first()))
            if (paintedAccent == accent && paintedMuted == muted && (old.kind != "code" || paintedCode === codeFace) && wanted.remove(actual)) retained[actual] = styles
            else styles.forEach { buffer.removeSpan(it) }
        }
        for (span in wanted) {
            val kind = span.kind
            val styles = when (kind) {
                "heading1", "heading2", "heading3", "heading4", "heading5", "heading6" -> listOf(
                    StyleSpan(Typeface.BOLD), RelativeSizeSpan(headingScale(kind.last().digitToInt())))
                "strong" -> listOf(StyleSpan(Typeface.BOLD))
                "italic" -> listOf(StyleSpan(Typeface.ITALIC))
                "strike" -> listOf(StrikethroughSpan())
                "code" -> listOf(TypefaceSpan(codeFace), BackgroundColorSpan(0x2283A595))
                "link", "tag", "quote", "task" -> listOf(ForegroundColorSpan(accent))
                "missing" -> listOf(ForegroundColorSpan(muted))
                "underline" -> listOf(UnderlineSpan())
                else -> readingSpans(kind, accent, dark, resources.displayMetrics.density, paintMode == Mode.LIVE) { room } ?: continue
            }
            styles.forEach { buffer.setSpan(it, span.start, span.end, Spanned.SPAN_EXCLUSIVE_EXCLUSIVE) }
            retained[span] = styles
        }
        endBatchEdit()
        owned = retained
        paintedAccent = accent
        paintedMuted = muted
        paintedMissing = desk.missing
        paintedCode = codeFace
    }
    /** Inserts a candidate only while the caret still follows the text it was ranked for. */
    fun complete(candidate: Candidate): Boolean {
        if (showing == Mode.READ || hasSelection() || linkQuery(text, selectionStart) != desk.matchingQuery) return false
        settle()
        replace("[[" + candidate.insert + "]]", completion = true)
        return true
    }
    /** Follows the caret while candidates for a link are open. */
    fun locateLink() {
        linkSpot = if (desk.matching.isEmpty()) null else layout?.let { lines ->
            val caret = selectionStart
            val typed = linkQuery(text, caret) ?: return@let null
            val line = lines.getLineForOffset(caret)
            val start = caret - typed.length
            // A name that wrapped continues at the start of the next line.
            val x = lines.getPrimaryHorizontal(if (lines.getLineForOffset(start) == line) start else caret)
            val top = lines.getLineTop(line) + totalPaddingTop - scrollY
            val bottom = lines.getLineBottom(line) + totalPaddingTop - scrollY
            if (bottom < 0 || top > height) null else LinkSpot(x.toInt() + totalPaddingLeft, top, bottom)
        }
    }
    override fun onKeyDown(keyCode: Int, event: KeyEvent): Boolean {
        if (event.hasNoModifiers() && desk.canComplete && !composing && linkSpot != null) {
            when (keyCode) {
                KeyEvent.KEYCODE_TAB, KeyEvent.KEYCODE_ENTER ->
                    if (complete(desk.matching[desk.matchingIndex])) return true
                KeyEvent.KEYCODE_DPAD_DOWN, KeyEvent.KEYCODE_DPAD_UP -> {
                    desk.stepMatching(if (keyCode == KeyEvent.KEYCODE_DPAD_DOWN) 1 else -1)
                    return true
                }
                KeyEvent.KEYCODE_ESCAPE -> { desk.dismissMatching(); return true }
            }
        }
        if (keyCode == KeyEvent.KEYCODE_TAB && showing != Mode.READ && desk.panel == Panel.CLOSED &&
            (event.hasNoModifiers() || event.hasModifiers(KeyEvent.META_SHIFT_ON))) {
            if (tabLeaves) { tabLeaves = false; return false }
            format(if (event.isShiftPressed) "outdent" else "indent")
            return true
        }
        if (showing == Mode.READ && !KeyEvent.isModifierKey(keyCode)) held = null
        if (!KeyEvent.isModifierKey(keyCode)) tabLeaves = keyCode == KeyEvent.KEYCODE_ESCAPE
        if (keyCode == KeyEvent.KEYCODE_ENTER && event.hasNoModifiers() && continueList()) return true
        // Android would take an Esc that nothing used for Back.
        return super.onKeyDown(keyCode, event) || tabLeaves && showing != Mode.READ
    }
    /** After Esc, Tab moves the focus. A keyboard alone could not reach the bars around the text otherwise. */
    private var tabLeaves = false
    private fun continueList(): Boolean {
        if (!desk.preferences.smartLists || !isEnabled || hasSelection() || selectionStart <= 0 ||
            composing || showing == Mode.READ || desk.panel != Panel.CLOSED) return false
        val start = text.lastIndexOf('\n', selectionStart - 1) + 1
        return selectionStart - start <= 4096 &&
            startsWithMarker(TextUtils.substring(text, start, selectionStart)) && format("enter")
    }
    /** Runs one of the commands of the core on the lines of the selection. False where the key keeps its own meaning. */
    fun format(action: String): Boolean {
        settle()
        if (showing == Mode.READ || !isEnabled || selectionStart < 0) return false
        val from = minOf(selectionStart, selectionEnd)
        val to = maxOf(selectionStart, selectionEnd)
        val (first, lines) = if (action in listOf("enter", "indent", "outdent")) touchedBlock(text, from, to)
            else touchedLines(text, from, to)
        val next = editLines(action, lines, desk.preferences.indent) ?: return false
        requestFocus()
        // One replacement is one step to undo, and only what differs is written.
        val change = propertyEdit(lines.all, next.all)
        if (change.start != change.end || change.value.isNotEmpty())
            text.replace(first + change.start, first + change.end, change.value)
        val start = first + next.before.length
        setSelection(start, start + next.selected.length)
        snapshot(immediate = false)
        return true
    }
    /** Puts the selection between the brackets of a link or takes it out of them. */
    fun wikiLink() {
        settle()
        if (!hasSelection()) { replace("[["); return }
        if (showing == Mode.READ || !isEnabled) return
        val start = minOf(selectionStart, selectionEnd)
        val end = maxOf(selectionStart, selectionEnd)
        val selected = TextUtils.substring(text, start, end)
        val linked = start >= 2 && end + 2 <= length() && TextUtils.substring(text, start - 2, start) == "[[" &&
            TextUtils.substring(text, end, end + 2) == "]]"
        requestFocus()
        if (linked) text.replace(start - 2, end + 2, selected) else text.replace(start, end, "[[$selected]]")
        val at = if (linked) start - 2 else start + 2
        setSelection(at, at + selected.length)
        snapshot(immediate = false)
    }
    fun clearMatch() { text?.removeSpan(searchHighlight) }
    fun showMatch(revision: Long, start: Int, end: Int) {
        if (bufferRevision != revision || composing || !desk.findOpen || start !in 0..end || end > length()) return
        // An expression can match a place without a character.
        if (start < end) text.setSpan(searchHighlight, start, end, Spanned.SPAN_EXCLUSIVE_EXCLUSIVE)
        setSelection(start, end)
        hold(Hold(start, Aim.Show(.25f)))
    }
    internal fun applyProperty(source: PropertySource, change: PropertyEdit): Boolean {
        if (!source.matches(desk) || shown != desk.display || bufferRevision != source.revision ||
            length() != source.text.length || !isEnabled || composing || desk.busy ||
            showing == Mode.READ || desk.panel != Panel.PROPERTIES) return false
        if (change.start == change.end && change.value.isEmpty()) return true
        val start = change.map(selectionStart.coerceAtLeast(0))
        val end = change.map(selectionEnd.coerceAtLeast(0))
        beginBatchEdit()
        try {
            clearMatch()
            text.replace(change.start, change.end, change.value)
            setSelection(start.coerceAtMost(length()), end.coerceAtMost(length()))
        } finally { endBatchEdit() }
        snapshot()
        return true
    }
    fun replaceMatch(revision: Long, start: Int, end: Int, value: String): Boolean {
        if (composing || !isEnabled || showing == Mode.READ || !desk.findOpen ||
            bufferRevision != revision || desk.revision != revision || start !in 0..end || end > length()) return false
        beginBatchEdit()
        try {
            clearMatch()
            text.replace(start, end, value)
            setSelection(start + value.length)
        } finally { endBatchEdit() }
        snapshot()
        return true
    }
    fun replace(value: String, delta: Int = 0, completion: Boolean = false) {
        settle()
        if (showing == Mode.READ) return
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

/** Names a field for a screen reader. A content description can get in the way of the text in it, a hint does not.
 *  With [activate], its menu also does what a tap on a link or on the box of a task does. */
internal fun EditText.speakAs(label: String, activate: (() -> Boolean)? = null) {
    accessibilityDelegate = object : View.AccessibilityDelegate() {
        override fun onInitializeAccessibilityNodeInfo(host: View, info: AccessibilityNodeInfo) {
            super.onInitializeAccessibilityNodeInfo(host, info)
            val name = tr(label)
            info.hintText = name
            if (text.isNullOrEmpty()) {
                info.text = name
                info.isShowingHintText = true
            }
            if (activate != null) info.addAction(AccessibilityNodeInfo.AccessibilityAction(R.id.activate_line,
                tr("Toggle a task or follow a link")))
        }
        override fun performAccessibilityAction(host: View, action: Int, args: Bundle?): Boolean =
            if (action == R.id.activate_line && activate != null) activate()
            else super.performAccessibilityAction(host, action, args)
    }
}
