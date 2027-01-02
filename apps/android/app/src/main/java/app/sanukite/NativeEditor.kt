package app.sanukite

import android.app.Activity
import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.content.res.Configuration
import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Paint
import android.graphics.Path
import android.graphics.Rect
import android.graphics.Typeface
import android.os.Build
import android.os.Bundle
import android.os.Parcelable
import android.os.SystemClock
import android.text.*
import android.text.style.*
import android.util.TypedValue
import android.view.ActionMode
import android.view.ContextMenu
import android.view.DragEvent
import android.view.Gravity
import android.view.GestureDetector
import android.view.InputDevice
import android.view.KeyEvent
import android.view.Menu
import android.view.MenuItem
import android.view.MotionEvent
import android.view.PointerIcon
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
import android.widget.OverScroller
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.core.graphics.withTranslation
import androidx.core.view.ViewCompat
import androidx.core.view.inputmethod.EditorInfoCompat
import androidx.core.view.inputmethod.InputConnectionCompat
import androidx.core.widget.doAfterTextChanged
import androidx.core.widget.doOnTextChanged
import kotlin.math.abs
import kotlin.math.max
import kotlin.math.min
import kotlin.math.roundToInt

/** What the editor asks a keyboard, the clipboard and other apps for. */
private val ATTACHED_TYPES = arrayOf("image/*", "audio/*", "video/*", "application/pdf")

/** Stands for the look of a block that is still being loaded. */
private val WAITING = Any()
/** Live preview keeps drawings out of sight only as long as it has no more than this [Placed.weight]. */
private const val MOST_PLACED = 300
/** What was copied from a page and has more letters than this is pasted as plain text. */
private const val MOST_HTML = 8 * 1024 * 1024
/** The part of the page above a place that someone jumps to. */
private const val JUMP = .12f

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
    /** The height of the lines that the fences of code were made for. */
    private var paintedLines = 0f
    internal var linkSpot by mutableStateOf<LinkSpot?>(null)
        private set
    /** What the reading view shows in the place of a link. [look] is what the drawing depends on. */
    private class Shown(val look: Any, val span: ReplacementSpan)
    private var embedded = emptyList<Shown>()
    private val rows = mutableListOf<TableRowSpan>()
    /** Tables that were measured already. Text beside them changes more often than they do. */
    private var measured = HashMap<TableLook, TableLayout>()
    private val formulas = mutableMapOf<Formula, List<ReplacementSpan>>()
    /** The pictures of formulas that the tables and the cards of the reading view still wait for, each with its room. */
    private var tablesWait = emptySet<Pair<FormulaLook, Int>>()
    private var cardsWait = emptySet<Pair<FormulaLook, Int>>()
    /** A block that live preview drew. [look] is what the drawing depends on, and [places] are those of its spans. */
    private class Placed(var block: LiveBlock, val look: Any, val spans: List<ReplacementSpan>, val places: List<IntRange>) {
        /** A row of a table counts once. A picture needs the memory of many. */
        val weight get() = if (block.item is NoteLink && !block.note) 12 else spans.size
    }
    private var placed = emptyList<Placed>()
    /** The part of the text that live preview last looked at for blocks. */
    private var searched = 0..0
    /** There was no layout to tell which part can be seen. */
    private var unplaced = false
    private var paintedAge = -1
    /** Formulas that were asked for again because their picture was made for another width. */
    private val widths = HashSet<Pair<FormulaLook, Int>>()
    /** Someone writes here: the keyboard is open, or the caret moved since it was closed. Otherwise the caret opens
     *  no block, so that a phone shows the finished page. */
    internal var writing = false
        set(value) {
            field = value
            lookAgain()
        }
    private var drawsFormulas = false
    private val room get() = width - totalPaddingLeft - totalPaddingRight
    private fun dp(value: Int) = (value * resources.displayMetrics.density).toInt()
    private val searchHighlight = MarkSpan(0x70FFB52E, resources.displayMetrics.density, { layout })
    /** Where the Tab key is in the reading view. */
    private var stop: Span? = null
    private val stopMark = BackgroundColorSpan(0x7083A595)
    /** The app changes the text itself. Nothing else can while it is only read. */
    private var ownChange = false
    private inline fun <T> byApp(change: () -> T): T {
        val before = ownChange
        ownChange = true
        try { return change() } finally { ownChange = before }
    }
    private var density = resources.displayMetrics.density
    private val input by lazy { keyListener }
    private val capture = Runnable { snapshot(immediate = false) }
    /** The next look at the text is on its way. */
    private var capturing = false
    /** In the live preview the looks keep up with steady typing. The source has none, and a reading view beside it
     *  follows after a pause, as the looks of a very large note do. */
    private fun captureSoon(size: Int) {
        val quick = paintMode == Mode.LIVE && size <= QUICK_NOTE
        if (!quick) forgetCapture()
        if (capturing) return
        capturing = true
        postDelayed(capture, readingPause(quick, desk.parseTook))
    }
    private fun forgetCapture() {
        capturing = false
        removeCallbacks(capture)
    }
    /** When the text was changed last. */
    private var typed = 0L
    private val restyleAll = Runnable { steadily { decorate() } }
    private var restyleQueued = false
    private val restyle = Runnable {
        restyleQueued = false
        steadily {
            if (paintMode != Mode.READ || length() > LONG_NOTE) decorate()
            if (paintMode == Mode.READ && misses()) lookForLinks()
        }
    }
    private fun scheduleRestyle() {
        if (!restyleQueued && (length() > LONG_NOTE || misses())) {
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
    /** The text control of Android only follows a finger. This carries the page on after a flick. It counts the way from
     *  where the finger left, since the heights above the page can change meanwhile. */
    private val flight = OverScroller(context)
    private var flies = false
    private var flown = 0
    private val glide = Runnable { fly() }
    /** The speed that the finger gives the page as it leaves. */
    private var flung = 0
    /** The finger came down on a page that was still on its way. */
    private var caught = false
    /** Since the last frame a person or a command moved the caret. */
    private var caretMoved = false
    /** What live preview shows of the source: the lines of the selection, the marker that the caret touches, the blocks that
     *  begin at [open], and the fences of the blocks of [code]. The callouts in [shut] are folded. */
    private data class Revealed(val start: Int, val end: Int, val marker: Int, val open: Set<Int>, val shut: Set<Fold>,
                                val code: IntRange = IntRange.EMPTY)
    /** The callouts that are drawn folded, and what the person had chosen by then. */
    private var paintedShut = emptySet<Fold>()
    private var paintedTurned: Pair<Map<String, Boolean>, Boolean> = emptyMap<String, Boolean>() to false
    private var revealed: Revealed? = null
    val composing get() = BaseInputConnection.getComposingSpanStart(text) >= 0
    /** Many keyboards compose every word. A button or a shortcut takes the word as it stands and goes on. */
    fun settle() {
        if (!composing) return
        clearComposingText()
        context.getSystemService(InputMethodManager::class.java)?.restartInput(this)
        snapshot()
    }
    /** Nobody is writing any more. */
    fun rest() {
        if (!isFocused) return
        context.getSystemService(InputMethodManager::class.java)?.hideSoftInputFromWindow(windowToken, 0)
        clearFocus()
    }
    /** The menus that Android shows at the caret and at a selection offer to open a link, and the commands for tables inside of
     *  one. */
    private val moreCommands = object : ActionMode.Callback {
        override fun onCreateActionMode(mode: ActionMode, menu: Menu) = true
        override fun onPrepareActionMode(mode: ActionMode, menu: Menu): Boolean {
            menu.removeGroup(R.id.link_commands)
            addLinkCommands(menu)
            menu.removeGroup(R.id.table_commands)
            if (inTable) addTableCommands(menu)
            return true
        }
        override fun onActionItemClicked(mode: ActionMode, item: MenuItem): Boolean {
            if (!runLink(item) && !runTable(item)) return false
            mode.finish()
            return true
        }
        override fun onDestroyActionMode(mode: ActionMode) = Unit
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
        override fun onFling(first: MotionEvent?, last: MotionEvent, across: Float, down: Float): Boolean {
            // A mouse marks words, and so does a finger that waited, which never gets here.
            if (!last.isFromSource(InputDevice.SOURCE_MOUSE)) flung = flick(down, ViewConfiguration.get(context).scaledMinimumFlingVelocity,
                scrollY - pressedScroll, selectionStart to selectionEnd != pressedCaret)
            return false
        }
        /** The second press of two marks a word or places the caret, and opens nothing. */
        override fun onDoubleTap(event: MotionEvent): Boolean {
            doubled = (pressedWay?.start ?: -1) >= 0
            pressedWay = null
            return false
        }
        override fun onSingleTapConfirmed(event: MotionEvent): Boolean {
            val parsed = structure ?: return false
            val way = pressedWay
            pressedWay = null
            // The keyboard may have settled its word since the finger came down.
            if (blockTaken || initial != desk.revision || !isAttachedToWindow || desk.busy ||
                desk.panel != Panel.CLOSED || shown != desk.display ||
                !desk.annotationsReady || parsed !== desk.structure || mode != showing || scrollY != y) return false
            if (way != null) { open(way); return true }
            if (composing || hasSelection()) return false
            val newTab = event.metaState and KeyEvent.META_CTRL_ON != 0
            val lines = layout ?: return false
            val vertical = event.y.toInt() - totalPaddingTop + scrollY
            if (vertical !in 0 until lines.height) return false
            val line = lines.getLineForVertical(vertical)
            val x = event.x - totalPaddingLeft + scrollX
            val start = lines.getLineStart(line)
            val end = lines.getLineEnd(line)
            if (mode == Mode.READ) foldUnder(event)?.let { turn(it); return true }
            boxUnder(event, parsed)?.let { tick(it); return true }
            if (x !in lines.getLineLeft(line)..lines.getLineRight(line)) return false
            val offset = getOffsetForPosition(event.x, event.y)
            if (mode != Mode.READ) return newTab && follow(parsed, offset, newTab = true)
            val drawn = embedded.firstOrNull { text.getSpanStart(it.span) in start until end && it.span.isAt(x, lines) }?.span
            val row = rows.firstOrNull { text.getSpanStart(it) in start until end }
            if (drawn is NoteEmbedSpan) {
                val heading = drawn.note.link.target.substringAfter('#', "").ifBlank { null }
                desk.visit(drawn.note.path, heading = heading, newTab = newTab)
            } else if (drawn is PictureSpan) desk.resolve(drawn.link.target)
            else if (row != null) {
                open(row.linkAt((x - lines.getLineLeft(line)).toInt(), vertical - lines.getLineTop(line))?.way() ?: return false, newTab)
            } else return follow(parsed, offset, newTab)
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
    /** The callout that a tap folds or opens: on its title in the reading view, and on the arrow in live preview. */
    private fun foldUnder(event: MotionEvent): Fold? {
        val parsed = structure ?: return null
        if (parsed.folds.isEmpty() || paintMode == Mode.RAW || !isEnabled || !desk.annotationsReady || parsed !== desk.structure)
            return null
        val lines = layout ?: return null
        val vertical = event.y.toInt() - totalPaddingTop + scrollY
        if (vertical !in 0 until lines.height) return null
        val at = lines.getLineStart(lines.getLineForVertical(vertical))
        val fold = parsed.folds.firstOrNull { at in it.title until it.start } ?: return null
        return fold.takeIf { paintMode == Mode.READ || event.x - totalPaddingLeft + scrollX >= lines.width - dp(ARROW_ROOM) }
    }
    /** Folds a callout or opens it. Its title stays where it is on the page. */
    private fun turn(fold: Fold) {
        val closes = paintedShut.none { it.key == fold.key }
        val (from, to) = minOf(selectionStart, selectionEnd) to maxOf(selectionStart, selectionEnd)
        // Whoever folds what the caret is in goes on below it.
        if (closes && paintMode == Mode.LIVE && fold.title <= to && fold.last >= from)
            setSelection(if (fold.last < fold.end) fold.end.coerceAtMost(length()) else (fold.title - 1).coerceAtLeast(0))
        layout?.let {
            val top = it.getLineTop(it.getLineForOffset(fold.title)) - scrollY
            hold(Hold(fold.title, Aim.Below(top.coerceAtLeast(0))))
        }
        desk.turn(fold.key, closes)
        announceForAccessibility(tr(if (closes) "Collapsed" else "Expanded"))
    }
    private fun tick(task: Pair<Int, String>) {
        if (writer != null) {
            if (writer.length() == length() && !desk.busy) writer.tick(task)
            return
        }
        byApp { text.replace(task.first, task.first + 1, task.second) }
        snapshot(immediate = false)
    }
    /** Whether the caret is on a link, which [activate] opens. */
    val onLink: Boolean get() {
        val parsed = structure ?: return false
        return selectionStart.let { at -> listOf(at, at - 1).any { parsed.destinations.at(it) != null || parsed.addresses.at(it) != null } }
    }
    /** What a link leads to, and where it stands in the text. One in a drawn cell has no place of its own. */
    private class Way(val target: String, val web: Boolean, val start: Int = -1, val end: Int = -1)
    private fun wayAt(parsed: Structure, offset: Int): Way? =
        parsed.destinations.at(offset)?.let { Way(it.target, web = false, it.start, it.end) }
            ?: parsed.addresses.at(offset)?.let { Way(it.target, web = true, it.start, it.end) }
    private fun CellPiece.way(): Way? = target?.let { Way(it, web = false) } ?: web?.let { Way(it, web = true) }
    /** Opens a note, a file or the browser. */
    private fun open(way: Way, newTab: Boolean = false) {
        if (way.web) desk.openWeb(way.target) else desk.resolve(way.target, newTab)
    }
    /** The same with what a place of the text leads to. */
    private fun follow(parsed: Structure, offset: Int, newTab: Boolean = false): Boolean {
        open(wayAt(parsed, offset) ?: return false, newTab)
        return true
    }
    /** The link whose words are under the pointer. Beside them there is none, so that the caret can go there. */
    private fun wayUnder(event: MotionEvent): Way? {
        val parsed = structure ?: return null
        val lines = layout ?: return null
        if (!isEnabled || !desk.annotationsReady || parsed !== desk.structure || bufferRevision != desk.revision) return null
        val vertical = event.y.toInt() - totalPaddingTop + scrollY
        if (vertical !in 0 until lines.height) return null
        val line = lines.getLineForVertical(vertical)
        val (first, last) = lines.getLineStart(line) to lines.getLineEnd(line)
        val x = event.x - totalPaddingLeft + scrollX
        // A drawing has its own words in the place of these.
        if (paintMode == Mode.LIVE) blockUnder(event.x, event.y)?.let { return it.link?.way() }
        rows.firstOrNull { text.getSpanStart(it) in first until last }?.let {
            return it.linkAt((x - lines.getLineLeft(line)).toInt(), vertical - lines.getLineTop(line))?.way()
        }
        fun holds(way: Way): Boolean {
            val from = if (way.start <= first) lines.getLineLeft(line) else lines.getPrimaryHorizontal(way.start)
            val to = if (way.end >= last) lines.getLineRight(line) else lines.getPrimaryHorizontal(way.end)
            return x >= min(from, to) && x < max(from, to)
        }
        val near = lines.getOffsetForHorizontal(line, x)
        return listOf(near, near - 1).firstNotNullOfOrNull { at -> wayAt(parsed, at)?.takeIf(::holds) }
    }
    /** The link that a plain tap in live preview opens: one whose signs are hidden, and any while nobody writes. An address
     *  without signs opens until the caret is in it. Pictures and notes that stand in the text keep their own taps. */
    private fun wayToTap(event: MotionEvent): Way? {
        if (paintMode != Mode.LIVE || hasSelection() || event.metaState and (KeyEvent.META_CTRL_ON or KeyEvent.META_SHIFT_ON) != 0 ||
            composing && converts(text.subSequence(BaseInputConnection.getComposingSpanStart(text), BaseInputConnection.getComposingSpanEnd(text))))
            return null
        val way = wayUnder(event) ?: return null
        if (way.start < 0) return way
        return way.takeIf {
            when {
                text[way.start] == '!' -> false
                !isFocused || !writing -> true
                text[way.start] in "[<" -> text.getSpans(way.start, way.start + 1, HiddenSpan::class.java).isNotEmpty()
                else -> selectionEnd !in way.start..way.end
            }
        }
    }
    /** The link that the finger went down on, which a tap opens. */
    private var pressedWay: Way? = null
    /** The finger is on a link for the second time. */
    private var doubled = false
    private fun markWord() {
        val word = (if (hasSelection()) null else wordAt(text, selectionStart)) ?: return
        setSelection(word.first, word.last + 1)
    }
    /** The link that the middle button of a mouse went down on, which opens in a new tab. */
    private var middleWay: Way? = null
    private fun middleClick(event: MotionEvent): Boolean {
        if (event.actionMasked == MotionEvent.ACTION_DOWN) {
            middleWay = if (event.isButtonPressed(MotionEvent.BUTTON_TERTIARY)) wayUnder(event) else null
            pressedX = event.x
            pressedY = event.y
            return middleWay != null
        }
        val way = middleWay ?: return false
        val ends = event.actionMasked == MotionEvent.ACTION_UP
        if (ends || event.actionMasked == MotionEvent.ACTION_CANCEL) middleWay = null
        val slop = ViewConfiguration.get(context).scaledTouchSlop
        if (ends && abs(event.x - pressedX) <= slop && abs(event.y - pressedY) <= slop && desk.panel == Panel.CLOSED) open(way, newTab = true)
        return true
    }
    /** A mouse shows a hand over what a click opens. */
    override fun onResolvePointerIcon(event: MotionEvent, pointerIndex: Int): PointerIcon? {
        val opens = paintMode == Mode.READ || event.metaState and KeyEvent.META_CTRL_ON != 0
        val way = if (opens) wayUnder(event) else wayToTap(event)
        return if (way != null) PointerIcon.getSystemIcon(context, PointerIcon.TYPE_HAND) else super.onResolvePointerIcon(event, pointerIndex)
    }
    /** The link that the caret or the selection is in. */
    private fun wayHere(): Way? {
        val parsed = structure?.takeIf { desk.annotationsReady && it === desk.structure } ?: return null
        val (from, to) = minOf(selectionStart, selectionEnd) to maxOf(selectionStart, selectionEnd)
        return listOf(from, to - 1, from - 1).firstNotNullOfOrNull { wayAt(parsed, it) }
    }
    private fun addLinkCommands(menu: Menu) {
        val way = wayHere() ?: return
        menu.add(R.id.link_commands, 1, 30, tr("Open link"))
        if (!way.web && opensNote(way.target)) menu.add(R.id.link_commands, 2, 31, tr("Open in new tab"))
    }
    private fun runLink(item: MenuItem): Boolean {
        if (item.groupId != R.id.link_commands) return false
        wayHere()?.let { open(it, newTab = item.itemId == 2) }
        return true
    }
    /** What [activate] was asked for before the text was read, and for which text and caret. */
    private class Wish(val revision: Long, val caret: Int, val links: Boolean)
    private var wish: Wish? = null
    private fun grantWish() {
        val asked = wish ?: return
        if (desk.annotationsReady && structure !== desk.structure) return
        if (!desk.annotationsReady && asked.revision == desk.revision) return
        wish = null
        if (asked.revision == desk.revision && asked.caret == selectionStart && shown == desk.display) activate(asked.links)
    }
    /** Follows the link at the caret, folds the callout whose title it is in, or ticks the task in its line. Without [links],
     *  the task comes first. */
    fun activate(links: Boolean = true): Boolean {
        settle()
        val caret = selectionStart
        if (caret < 0 || !isEnabled) return false
        val parsed = structure
        if (parsed == null || !desk.annotationsReady || parsed !== desk.structure) {
            // The last keys were not read yet. What they made of the line is known in a moment.
            snapshot()
            wish = Wish(desk.revision, caret, links)
            return true
        }
        val (start, line) = touchedLines(text, caret, caret)
        val task = parsed.taskIn(text, start, start + line.all.length)
        if (links || task == null) {
            if (follow(parsed, caret) || caret > 0 && follow(parsed, caret - 1)) return true
            parsed.folds.firstOrNull { caret in it.title until it.start }?.let { turn(it); return true }
        }
        tick(task ?: return false)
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
    /** The drawn box or the arrow of a callout that the finger went down on. */
    private var pressedBox: Int? = null
    private var pressedFold: Fold? = null
    /** A drawn block under the finger: the line that was hit and its place on the page, the offset that a tap brings the
     *  caret to, and the link in a table. */
    private class Hit(val placed: Placed, val line: Int, val below: Int, val caret: Int, val link: CellPiece?)
    private var pressedBlock: Placed? = null
    private var pressedX = 0f
    private var pressedY = 0f
    private var pressedScroll = 0
    private var pressedCaret = 0 to 0
    /** This tap was for a block. What is at its place by now has nothing to do with it. */
    private var blockTaken = false
    /** Whether the place [x] of its line belongs to this drawing. */
    private fun ReplacementSpan.isAt(x: Float, lines: Layout): Boolean {
        val start = text.getSpanStart(this)
        val left = lines.getPrimaryHorizontal(start)
        return x >= left && x < left + getSize(paint, text, start, text.getSpanEnd(this), null)
    }
    private fun blockUnder(across: Float, down: Float): Hit? {
        if (paintMode != Mode.LIVE || !isEnabled || placed.isEmpty()) return null
        val lines = layout ?: return null
        val vertical = down.toInt() - totalPaddingTop + scrollY
        if (vertical !in 0 until lines.height) return null
        val line = lines.getLineForVertical(vertical)
        val top = lines.getLineTop(line)
        val x = across - totalPaddingLeft + scrollX
        val span = text.getSpans(lines.getLineStart(line), lines.getLineEnd(line), ReplacementSpan::class.java).firstOrNull { span ->
            placed.any { span in it.spans } && span.isAt(x, lines)
        } ?: return null
        val hit = placed.first { span in it.spans }
        val start = text.getSpanStart(hit.spans.first())
        val inside = (x - lines.getPrimaryHorizontal(text.getSpanStart(span))).toInt()
        val row = span as? TableRowSpan
        val caret = start + hit.block.caretFor(row?.row, row?.columnAt(inside) ?: 0)
        return Hit(hit, text.getSpanStart(span), top - scrollY, caret.coerceIn(0, length()), row?.linkAt(inside, vertical - top))
    }
    /** The finger leaves again without having moved the page or waited. */
    private fun tapped(event: MotionEvent): Boolean {
        val slop = ViewConfiguration.get(context).scaledTouchSlop
        return event.actionMasked == MotionEvent.ACTION_UP && scrollY == pressedScroll &&
            abs(event.x - pressedX) <= slop && abs(event.y - pressedY) <= slop &&
            event.eventTime - event.downTime < ViewConfiguration.getLongPressTimeout()
    }
    /** The block that the finger went down on and taps. */
    private fun tappedBlock(event: MotionEvent): Hit? {
        val pressed = pressedBlock ?: return null
        if (!tapped(event) || hasSelection()) return null
        return blockUnder(event.x, event.y)?.takeIf { it.placed === pressed }
    }
    /** Opens what the drawing stands for in a new tab, as Ctrl asks for. */
    private fun openBlock(hit: Hit) {
        val link = hit.placed.block.item as? NoteLink
        val note = (hit.placed.look as? Pair<*, *>)?.first as? NoteText
        val way = hit.link?.way()
        if (way != null) open(way, newTab = true)
        else if (link != null && note != null)
            desk.visit(note.path, heading = link.target.substringAfter('#', "").ifBlank { null }, newTab = true)
        else if (link != null) desk.resolve(link.target, newTab = true)
    }
    /** Brings the caret into the source of a block. The line that was hit stays where it is on the page. */
    private fun enter(hit: Hit) {
        blockTaken = true
        writing = true
        setSelection(hit.caret)
        removeCallbacks(restyle)
        restyleQueued = false
        decorate()
        val lines = layout
        val further = if (lines == null) 0 else
            lines.getLineTop(lines.getLineForOffset(hit.caret)) - lines.getLineTop(lines.getLineForOffset(hit.line))
        hold(Hold(hit.caret, Aim.Below((hit.below + further).coerceAtLeast(0))))
    }
    override fun onTouchEvent(event: MotionEvent): Boolean {
        if (middleClick(event)) return true
        val leaves = event.actionMasked == MotionEvent.ACTION_UP || event.actionMasked == MotionEvent.ACTION_CANCEL
        if (event.actionMasked == MotionEvent.ACTION_DOWN) {
            finger = true
            caught = flies
            land()
            takePage()
            leaveStop()
            pressedBox = drawnBoxUnder(event)
            pressedFold = if (paintMode == Mode.LIVE) foldUnder(event) else null
            val menu = event.isButtonPressed(MotionEvent.BUTTON_SECONDARY)
            pressedBlock = if (menu) null else blockUnder(event.x, event.y)?.placed
            pressedWay = if (menu || pressedBox != null || pressedFold != null) null else wayToTap(event)
            doubled = false
            pressedX = event.x
            pressedY = event.y
            pressedScroll = scrollY
            pressedCaret = selectionStart to selectionEnd
            blockTaken = false
        }
        if (leaves) {
            finger = false
            lifting = true
        }
        flung = 0
        try { return touch(event) } finally {
            lifting = false
            if (flung != 0) takeOff(flung)
        }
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
        if (caught && tapped(event)) {
            // This tap stopped the page and does nothing else.
            val cancel = MotionEvent.obtain(event)
            cancel.action = MotionEvent.ACTION_CANCEL
            taps.onTouchEvent(cancel)
            super.onTouchEvent(cancel)
            cancel.recycle()
            return true
        }
        val leads = pressedWay != null && tapped(event)
        taps.onTouchEvent(event)
        if (leads) {
            // The caret does not go there and no keyboard opens. What [taps] hears opens the link once no second tap can follow.
            settle()
            val cancel = MotionEvent.obtain(event)
            cancel.action = MotionEvent.ACTION_CANCEL
            super.onTouchEvent(cancel)
            cancel.recycle()
            return true
        }
        val fold = pressedFold?.takeIf { foldUnder(event) == it && scrollY == pressedScroll }
        if (event.actionMasked == MotionEvent.ACTION_UP && (fold != null || pressedBox != null && drawnBoxUnder(event) == pressedBox) &&
            event.eventTime - event.downTime < ViewConfiguration.getLongPressTimeout()) {
            // The word that the keyboard still composes would hold the tap back.
            settle()
            val cancel = MotionEvent.obtain(event)
            cancel.action = MotionEvent.ACTION_CANCEL
            super.onTouchEvent(cancel)
            cancel.recycle()
            if (fold != null) turn(fold)
            return true
        }
        val hit = tappedBlock(event)
        if (hit == null) {
            val handled = super.onTouchEvent(event)
            if (doubled && tapped(event)) markWord()
            return handled
        }
        if (event.metaState and KeyEvent.META_CTRL_ON != 0 && (hit.link != null || hit.placed.block.item is NoteLink)) {
            blockTaken = true
            val cancel = MotionEvent.obtain(event)
            cancel.action = MotionEvent.ACTION_CANCEL
            super.onTouchEvent(cancel)
            cancel.recycle()
            openBlock(hit)
            return true
        }
        // The system takes the focus, opens the keyboard and shows the handle. Only the place is another one.
        val handled = super.onTouchEvent(event)
        if (isFocused && !hasSelection()) enter(hit)
        return handled
    }
    /** Android underlines words only while this is true. What the keyboard offers does not depend on it. */
    override fun isSuggestionsEnabled() = spelling && super.isSuggestionsEnabled()
    private fun checkSpelling(on: Boolean) {
        spelling = on
        if (!on) text.getSpans(0, length(), SuggestionSpan::class.java).forEach { text.removeSpan(it) }
    }
    override fun dispatchTouchEvent(event: MotionEvent) = handled { super.dispatchTouchEvent(event) }
    override fun onGenericMotionEvent(event: MotionEvent) = handled { wheel(event) }
    private fun wheel(event: MotionEvent): Boolean {
        val turn = event.getAxisValue(MotionEvent.AXIS_VSCROLL)
        // The person scrolls, so the page is theirs.
        if (event.actionMasked == MotionEvent.ACTION_SCROLL) takePage()
        if (event.actionMasked != MotionEvent.ACTION_SCROLL || event.metaState and KeyEvent.META_CTRL_ON == 0 || turn == 0f)
            return super.onGenericMotionEvent(event)
        desk.resizeText(if (turn > 0) 1 else -1)
        return true
    }
    init {
        // What an earlier view kept leads back to that view.
        if (writer == null) {
            desk.texts.clear()
            desk.section = -1
        }
        background = null
        gravity = Gravity.TOP or Gravity.START
        inputType = InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_FLAG_MULTI_LINE or
            InputType.TYPE_TEXT_FLAG_CAP_SENTENCES
        setHorizontallyScrolling(false)
        // On its side, a phone would show a keyboard with a field of its own in the place of the page.
        imeOptions = imeOptions or EditorInfo.IME_FLAG_NO_FULLSCREEN or EditorInfo.IME_FLAG_NO_EXTRACT_UI
        isVerticalScrollBarEnabled = true
        setLineSpacing(0f, 1.5f)
        pad()
        textSize = 17f
        speakAs(if (writer == null) "Markdown body" else "Reading view", { activate() }) { showing == Mode.READ }
        if (writer == null) {
            customSelectionActionModeCallback = moreCommands
            customInsertionActionModeCallback = moreCommands
        }
        filters = arrayOf(InputFilter { text, start, end, before, from, to ->
            if (showing == Mode.READ && !loading && !ownChange) before.subSequence(from, to) else coveredAddresses(text, start, end)
        })
        ViewCompat.setOnReceiveContentListener(this, ATTACHED_TYPES) { _, content ->
            if (receive(content.clip, content)) null else content
        }
        doOnTextChanged { value, start, before, count ->
            if (!loading && writer == null && value != null) {
                clearMatch()
                if (desk.changed(bufferRevision, start, before, count, value.length)) {
                    bufferRevision = desk.revision
                    typed = SystemClock.uptimeMillis()
                    captureSoon(value.length)
                    inserted = start until start + count
                }
            }
        }
        doAfterTextChanged { value ->
            val now = inserted
            inserted = IntRange.EMPTY
            if (value != null && !now.isEmpty()) endHeadings(value, now)
        }
        setOnScrollChangeListener { _, _, y, _, _ ->
            if (!loading && writer == null) {
                desk.scroll = y
                rememberPlace()
                locateSection()
            }
            if (writer == null) { if (!led) reader?.follow() }
            else if (byHand && !led) writer.goAlong(this)
            scheduleRestyle()
            if (linkSpot != null) locateLink()
            if (watched) locateCaret()
        }
        addOnLayoutChangeListener { _, l, t, r, b, oldL, oldT, oldR, oldB ->
            if (writer == null && shown == desk.display && (r - l != oldR - oldL || b - t != oldB - oldT)) {
                // The keyboard, a bar or another window size. What could be seen before still can.
                val before = if (r - l != oldR - oldL) desk.place else spot(pageHeight + (oldB - oldT) - (b - t))
                held?.again() ?: before?.let { hold(Hold(it)) }
            }
            if (r - l != oldR - oldL) {
                widths.clear()
                applyTables()
                placeLinks()
                applyFormulas()
            }
            if (paintMode == Mode.LIVE && (r - l != oldR - oldL || unplaced)) steadily { decorate() }
            else if (paintMode == Mode.READ && unplaced) steadily { lookForLinks() }
            if (r - l != oldR - oldL || b - t != oldB - oldT) {
                if (writer != null) post(::follow)
                scheduleRestyle()
                if (linkSpot != null) post(::locateLink)
                if (watched) post(::locateCaret)
            }
        }
    }
    private fun pad() {
        val pad = dp(20)
        setPadding(pad, pad, pad, pad * 4)
    }
    /** A device that folds can go on with letters and lines of another size. The text and its history stay. */
    override fun onConfigurationChanged(next: Configuration) {
        super.onConfigurationChanged(next)
        val now = resources.displayMetrics.density
        if (now == density) return
        density = now
        pad()
        setTextSize(TypedValue.COMPLEX_UNIT_SP, desk.preferences.size.toFloat())
        steadily {
            measured.clear()
            leaveSource()
            owned.values.flatten().forEach { text.removeSpan(it) }
            owned.clear()
            decorate()
            applyTables()
            placeLinks()
            applyFormulas()
        }
    }
    override fun onCreateInputConnection(outAttrs: EditorInfo): InputConnection? {
        // No keyboard writes into what is only read.
        if (showing == Mode.READ) return null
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
        val pastes = id == android.R.id.paste || id == android.R.id.pasteAsPlainText
        // Android offers neither here, but does both when it is asked.
        if (showing == Mode.READ && (pastes || id == android.R.id.cut)) return false
        val clip = if (pastes) context.getSystemService(ClipboardManager::class.java)?.primaryClip else null
        val page = if (id == android.R.id.paste && isEnabled) pageOf(clip) else null
        if (page != null) return pastePage(page, clip)
        if (Build.VERSION.SDK_INT < 31 && pastes && receive(clip, null)) return true
        if (id == android.R.id.copy && showing == Mode.READ && hasSelection()) {
            val (from, to) = minOf(selectionStart, selectionEnd) to maxOf(selectionStart, selectionEnd)
            context.copyText(tr("Reading view"), shownText(from, to))
            // The handles and the menu leave, as after every other copy.
            setSelection(to)
            return true
        }
        return byApp { super.onTextContextMenuItem(id) }
    }
    /** The command, which also works while the text has no focus. */
    fun pasteAsPlainText() {
        settle()
        requestFocus()
        onTextContextMenuItem(android.R.id.pasteAsPlainText)
    }
    private fun pasteWords(): Boolean = byApp { super.onTextContextMenuItem(android.R.id.pasteAsPlainText) }
    /** Pastes what was copied from a page or a document as Markdown. The core reads it beside the main thread, and the place is
     *  looked at again by then. */
    private fun pastePage(html: String, clip: ClipData?): Boolean {
        val (from, to) = minOf(selectionStart, selectionEnd) to maxOf(selectionStart, selectionEnd)
        // An address takes the place of a word as it always did.
        val address = from in 0 until to && text.indexOf('\n', from).let { it < 0 || it >= to } && addressAlone(wordsOf(clip))
        if (!desk.preferences.pastePages || html.length > MOST_HTML || address || onlyWords()) return pasteWords()
        settle()
        val path = desk.texts.shown
        desk.readPage(html) { markdown ->
            if (!isAttachedToWindow || path != desk.texts.shown || showing == Mode.READ) return@readPage
            if (markdown == null || onlyWords()) pasteWords() else insert(markdown)
        }
        return true
    }
    /** Puts words in the place of the selection, in one step to undo, with the caret behind them. */
    private fun insert(words: String) {
        settle()
        val start = minOf(selectionStart, selectionEnd).coerceAtLeast(0)
        val end = maxOf(selectionStart, selectionEnd).coerceAtLeast(0)
        val rest = length() - end
        text.replace(start, end, words)
        setSelection((length() - rest).coerceIn(0, length()))
        snapshot(immediate = false)
    }
    /** The signs of Markdown would only be letters where the selection begins or ends: in the properties, in code and in a cell. */
    private fun onlyWords(): Boolean {
        val (from, to) = minOf(selectionStart, selectionEnd).coerceAtLeast(0) to maxOf(selectionStart, selectionEnd).coerceAtLeast(0)
        if (from < afterProperties(text.toString()) || rowAt(from) || rowAt(to)) return true
        return if (desk.annotationsReady && bufferRevision == desk.revision) desk.structure.run { takesCode(text, from) || takesCode(text, to) }
            else inFence(text, from) || inFence(text, to)
    }
    /** The words of a part of the reading view, without the marks and lines that it leaves out. */
    private fun shownText(from: Int, to: Int): String {
        val gaps = text.getSpans(from, to, HiddenSpan::class.java).toList<Any>() + text.getSpans(from, to, GoneSpan::class.java) +
            text.getSpans(from, to, LetterSpan::class.java) + text.getSpans(from, to, SlimLineSpan::class.java)
        val shown = StringBuilder()
        var at = from
        for ((gap, start, end) in gaps.map { Triple(it, text.getSpanStart(it), text.getSpanEnd(it)) }.sortedBy { it.second }) {
            if (start > at) shown.append(text, at, minOf(start, to))
            if (gap is LetterSpan && end > at) shown.append(gap.letters)
            at = maxOf(at, end)
        }
        if (at < to) shown.append(text, at, to)
        return shown.toString()
    }
    /** A file is dragged over the text. */
    private var carriesFile = false
    /** The system asks here for the place of the insertion mark, and again for the place where it lets go. */
    override fun getOffsetForPosition(x: Float, y: Float): Int = if (carriesFile) dropPlace(x, y) else placeAt(x, y)
    /** Android looks for a line only inside of the padding. This page shows some there as well. */
    private fun placeAt(x: Float, y: Float): Int {
        val lines = layout
        if (lines == null || y >= totalPaddingTop && y < height - totalPaddingBottom) return super.getOffsetForPosition(x, y)
        val line = lines.getLineForVertical((y.toInt() - totalPaddingTop + scrollY).coerceIn(0, lines.height))
        val across = (x - totalPaddingLeft).coerceIn(0f, (width - totalPaddingLeft - totalPaddingRight - 1).coerceAtLeast(0).toFloat())
        return lines.getOffsetForHorizontal(line, across + scrollX)
    }
    /** Where a link goes that is let go over the text. Below the last line that is the end of the note. */
    private fun dropPlace(x: Float, y: Float): Int {
        val lines = layout ?: return length()
        if (y - totalPaddingTop + scrollY >= lines.height) return length()
        blockUnder(x, y)?.let { return it.caret }
        val at = placeAt(x, y).coerceIn(0, length())
        if (!desk.annotationsReady || bufferRevision != desk.revision) return at
        return besideLinks(at, desk.structure.targets + desk.structure.web)
    }
    override fun onDragEvent(event: DragEvent): Boolean {
        // Words may go anywhere, also into the name of a link.
        carriesFile = event.clipDescription.let { it != null && !it.hasMimeType("text/plain") && !it.hasMimeType("text/html") }
        try { return dragged(event) } finally { carriesFile = false }
    }
    private fun dragged(event: DragEvent): Boolean {
        if (showing == Mode.READ) return false
        if (Build.VERSION.SDK_INT < 31 && event.action == DragEvent.ACTION_DROP && files(event.clipData).isNotEmpty() &&
            showing != Mode.READ && isEnabled) {
            setSelection(getOffsetForPosition(event.x, event.y))
            return receive(event.clipData, (context as? Activity)?.requestDragAndDropPermissions(event))
        }
        return super.onDragEvent(event)
    }
    private var inserted = IntRange.EMPTY
    /** A heading takes along what is written at its end, but it ends with its line. */
    private fun endHeadings(value: Editable, now: IntRange) {
        val line = value.indexOf('\n', now.first)
        if (line !in now) return
        for ((mark, styles) in owned) if (mark.kind.startsWith("heading") && value.getSpanEnd(styles.first()) == now.last + 1) {
            val start = value.getSpanStart(styles.first())
            if (start < line) styles.forEach { value.setSpan(it, start, line, Spanned.SPAN_EXCLUSIVE_INCLUSIVE) }
        }
    }
    fun snapshot(immediate: Boolean = true) {
        forgetCapture()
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
            locateSection()
            if (paintMode != Mode.READ && !hasSelection()) {
                // After a tap the line stays under the finger. Otherwise the page goes along with the caret.
                if (!finger && !lifting) hold(Hold(end, Aim.Caret), soon = true)
                else spot()?.takeIf { it.line == end }?.let { hold(Hold(it), soon = true) }
            }
            if (isFocused) writing = true else lookAgain()
            if (watched) post(::locateCaret)
            // A caret that moves without an edit leaves the link that the candidates are for.
            // An edit moves the caret first and reports its change right after.
            if (desk.matching.isNotEmpty()) post {
                if (desk.settledMatching && (hasSelection() || typedName(text, selectionStart) != desk.matchingFor))
                    desk.dismissMatching()
            }
        }
    }
    /** The keyboard writes into this text and not into a field beside it. */
    internal var inText by mutableStateOf(false)
        private set
    override fun onFocusChanged(focused: Boolean, direction: Int, previouslyFocusedRect: Rect?) {
        super.onFocusChanged(focused, direction, previouslyFocusedRect)
        inText = focused
        if (shown > 0) lookAgain()
        if (!focused) leaveStop()
        if (watched) locateCaret()
    }
    /** The caret or the keyboard may show another part of the source by now. */
    private fun lookAgain() {
        if (paintMode == Mode.LIVE && desk.annotationsReady && bufferRevision == desk.revision && !restyleQueued &&
            lookedAt() != revealed) {
            restyleQueued = true
            post(restyle)
        }
    }
    /** Takes the text and the place of the note that was opened. Until then, a key would still go into the one before. */
    internal fun take() {
        if (writer != null || shown == desk.display) return
        val index = desk.cursor
        val end = desk.cursorEnd
        val y = desk.scroll
        val target = desk.place
        leaveStop()
        loading = true
        forgetCapture()
        removeCallbacks(restyleAll)
        removeCallbacks(restyle)
        restyleQueued = false
        // Moving to a heading changes display, but keeps the same native undo buffer.
        if (bufferRevision != desk.revision) {
            val texts = desk.texts
            // A new name of the note does not touch its text either.
            if (texts.shown == desk.note.path && !text.contentEquals(desk.source)) takeOver()
            else if (texts.shown != desk.note.path) {
                keepText()
                if (!bringBack(desk.note.path)) {
                    setText(desk.source)
                    // The text that was kept still has the ones from before.
                    owned = mutableMapOf()
                }
                embedded = emptyList()
                cardsWait = emptySet()
                rows.clear()
                formulas.clear()
                placed = emptyList()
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
        hold(if (target != null) Hold(target) else Hold(index, Aim.At(JUMP)))
        post {
            if (shown != generation || desk.display != generation) return@post
            // An earlier version of the app kept only the distance from the start of the note.
            if (target == null && y != 0) {
                scrollTo(0, y)
                spot()?.let { hold(Hold(it)) }
            }
            scheduleRestyle()
            lookAgain()
        }
    }
    internal fun update(foreground: Int, primary: Int, face: Typeface, code: Typeface, faded: Int = foreground) {
        val preferences = desk.preferences
        val along = scrollY == followed
        // Another view, size or look keeps the place on the page.
        val place = footing()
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
        if (repaint || codeFace !== paintedCode) {
            measured.clear()
            leaveSource()
        }
        if (writer != null) mirror() else take()
        // While someone searches, live preview has no folded callouts, so that every match can be seen.
        val turned = desk.turned to desk.findOpen
        val foldsChange = turned != paintedTurned
        paintedTurned = turned
        val changed = structure !== desk.structure || paintMode != showing || accent != paintedAccent || foldsChange ||
            codeFace !== paintedCode || muted != paintedMuted || desk.missing != paintedMissing || desk.vaultAge != paintedAge
        // Only the text is another one, and the next key may follow at once.
        val near = structure !== desk.structure && paintMode == showing && !foldsChange && accent == paintedAccent && codeFace === paintedCode &&
            muted == paintedMuted && desk.missing == paintedMissing && !repaint && SystemClock.uptimeMillis() - typed < 400
        if (changed) {
            structure = desk.structure
            paintedAge = desk.vaultAge
            if (paintMode != showing) {
                val editable = input
                val reads = showing == Mode.READ
                if (reads && isFocused) context.getSystemService(InputMethodManager::class.java)?.hideSoftInputFromWindow(windowToken, 0)
                keyListener = if (reads) null else editable
                // Android lets nobody select words without a kind of input. Without a key listener they cannot be changed.
                if (reads) setRawInputType(InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_FLAG_MULTI_LINE or
                    InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS)
                showSoftInputOnFocus = !reads
                // Each view draws in its own places.
                leaveSource()
                leaveStop()
                halt()
                paintMode = showing
                // Android asks what can be selected only when this changes.
                isCursorVisible = reads
                isCursorVisible = !reads
            }
        }
        if (changed || repaint && paintMode != Mode.RAW) decorate(near)
        if (changed) removeCallbacks(restyleAll)
        if (near) postDelayed(restyleAll, 400)
        if (changed || repaint) {
            applyTables()
            placeLinks(anew = repaint)
            applyFormulas()
            if (writer == null) settleOn(place)
            else if (along) post(::follow)
        }
        if (changed) locateSection()
        // A page or a source file over the window takes the keys.
        isEnabled = desk.ready && !desk.busy && desk.panel != Panel.APP
        if (wish != null) post(::grantWish)
    }
    /** The line to come back to: the one with the caret when it can be seen on a page of this height, or else the top one. */
    internal fun spot(page: Int = pageHeight): Spot? {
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
    private var section = -1
    /** Tells the outline which part of the note is on the screen. */
    private fun locateSection() {
        val lines = layout ?: return
        if (writer != null || lines.lineCount == 0) return
        val outline = structure?.outline.orEmpty()
        var now = -1
        if (outline.isNotEmpty()) {
            // A jump brings a heading to this height. At both ends of the note the page cannot go that far, so the caret tells.
            val line = lines.getLineForVertical(scrollY + (pageHeight * JUMP).toInt())
            val caret = lines.getLineForOffset(selectionEnd.coerceAtLeast(0))
            val seen = scrollY >= lines.height - pageHeight && lines.getLineTop(caret) - scrollY in 0..pageHeight
            now = if (scrollY == 0) outline.onFirstPage(lines.getLineEnd(lines.getLineForVertical(pageHeight)), selectionEnd)
                else outline.around(if (seen) selectionEnd else (lines.getLineEnd(line) - 1).coerceAtLeast(lines.getLineStart(line)))
        }
        if (now != section) {
            section = now
            desk.section = now
        }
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
        halt()
        held = next
        removeCallbacks(steady)
        if (soon) postOnAnimation(steady) else step()
        // The page belongs to the finger that is on it.
        if (finger) held = null
    }
    /** The person moves the page, so nothing else does, in this view or the one beside it. */
    private fun takePage() {
        held = null
        halt()
        (writer ?: reader)?.halt()
    }
    private fun takeOff(speed: Int) {
        // The end of the touch may have brought the caret along, and its line would stay where it is.
        held = null
        removeCallbacks(steady)
        caretMoved = false
        flies = true
        flown = 0
        flight.fling(0, 0, 0, speed, 0, 0, Int.MIN_VALUE, Int.MAX_VALUE)
        postOnAnimation(glide)
    }
    private fun fly() {
        val lines = layout
        if (!flies || lines == null) return halt()
        val goes = flight.computeScrollOffset()
        val goal = scrollY + flight.currY - flown
        flown = flight.currY
        val place = goal.coerceIn(0, (lines.height - pageHeight).coerceAtLeast(0))
        if (place != scrollY) handled { scrollTo(scrollX, place) }
        if (goes && place == goal) postOnAnimation(glide) else land()
    }
    private fun halt() {
        if (!flies) return
        flies = false
        flight.forceFinished(true)
        removeCallbacks(glide)
    }
    /** Ends the way after a flick. Android brings the caret along after a drag, so that the next word goes where the
     *  person looks. The same holds here. */
    private fun land() {
        if (!flies) return
        halt()
        if (!isFocused || !writing) return
        val before = lifting
        lifting = true
        try { moveCursorToVisibleOffset() } finally { lifting = before }
    }
    override fun onDetachedFromWindow() {
        halt()
        super.onDetachedFromWindow()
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
            locateSection()
        }
    }
    /** Changes how the text looks without moving the line that is being read. */
    private fun steadily(change: () -> Unit) {
        val place = footing()
        val along = scrollY == followed
        change()
        if (writer == null) settleOn(place)
        else if (along) follow()
    }
    /** The place that has to stay while the heights around it change. */
    private fun footing() =
        if (writer == null && shown == desk.display && (held == null || held?.aim == Aim.Caret)) spot() else null
    private fun settleOn(place: Spot?) {
        if (flies) {
            if (place != null) keep(place)
            return
        }
        val hold = held
        if (hold == null) {
            if (place != null) hold(Hold(place))
            return
        }
        // A caret on its way through the text does not jump either when a block above it opens or closes.
        if (hold.aim == Aim.Caret && place != null && place.line == selectionEnd) keep(place)
        hold.again()
    }
    private fun keep(place: Spot) {
        val lines = layout ?: return
        val top = lines.getLineTop(lines.getLineForOffset(place.line)) - place.below
        val goal = top.coerceIn(0, (lines.height - pageHeight).coerceAtLeast(0))
        if (goal != scrollY) scrollTo(scrollX, goal)
    }
    /** Android calls this after every change of the text, also after one of its styles, and before a frame.
     *  Only a caret that moved takes the page along. */
    override fun bringPointIntoView(offset: Int): Boolean {
        val aim = held?.aim
        return caretMoved && (aim == null || aim == Aim.Caret) && super.bringPointIntoView(offset)
    }
    /** Android cuts the text where the padding begins. Here the padding is only the room at both ends of the note, and the
     *  lines in between go on to the edges of the view. */
    override fun onDraw(canvas: Canvas) {
        layout?.let { lines ->
            val (first, last) = lines.getLineForVertical(scrollY - totalPaddingTop) to lines.getLineForVertical(scrollY + height)
            val blocks = text.getSpans(lines.getLineStart(first), lines.getLineEnd(last), BlockSpan::class.java)
            if (blocks.isNotEmpty()) canvas.withTranslation(totalPaddingLeft.toFloat(), totalPaddingTop.toFloat()) {
                blocks.forEach { it.draw(this, lines, text) }
            }
        }
        super.onDraw(canvas)
        if (scrollY > 0) drawEdge(canvas, scrollY, scrollY + totalPaddingTop)
        drawEdge(canvas, scrollY + height - totalPaddingBottom, scrollY + height)
    }
    private val markedPath = Path()
    private val markedInk = Paint()
    private fun drawEdge(canvas: Canvas, from: Int, to: Int) {
        val lines = layout ?: return
        // Only the lines in this part are drawn.
        if (from >= to || from - totalPaddingTop >= lines.height) return
        val (first, last) = minOf(selectionStart, selectionEnd) to maxOf(selectionStart, selectionEnd)
        val marked = isFocused && first in 0 until last
        if (marked) {
            markedInk.color = highlightColor
            lines.getSelectionPath(first, last, markedPath)
        }
        canvas.withTranslation(totalPaddingLeft.toFloat(), totalPaddingTop.toFloat()) {
            clipRect(0, from - totalPaddingTop, this@NativeEditor.width - totalPaddingLeft - totalPaddingRight, to - totalPaddingTop)
            lines.draw(this, if (marked) markedPath else null, markedInk, 0)
        }
    }
    override fun onPreDraw(): Boolean {
        val drawn = super.onPreDraw()
        caretMoved = false
        return drawn
    }
    /** Takes the text of the note once it was read, and only the part of it that differs. */
    private fun mirror() {
        if (shown != desk.display) halt()
        shown = desk.display
        if (bufferRevision == desk.revision || !desk.annotationsReady) return
        loading = true
        val change = propertyEdit(text.toString(), desk.source)
        if (change.start != change.end || change.value.isNotEmpty()) text.replace(change.start, change.end, change.value)
        bufferRevision = desk.revision
        loading = false
        post(::follow)
    }
    /** The scroll position that has the same part of the note at the top as the text beside this view. */
    private fun beside(other: NativeEditor): Int? {
        val lines = other.layout ?: return null
        val own = layout ?: return null
        if (other.length() != length()) return null
        val line = own.getLineForOffset(lines.getLineStart(lines.getLineForVertical(other.scrollY)))
        return if (other.scrollY == 0) 0 else own.getLineTop(line).coerceIn(0, (own.height - pageHeight).coerceAtLeast(0))
    }
    /** A person scrolls this view just now. What the app does to it does not move the text beside it. */
    private var byHand = false
    private inline fun <T> handled(run: () -> T): T {
        val before = byHand
        byHand = true
        try { return run() } finally { byHand = before }
    }
    /** This view goes along with the one beside it, which does not have to follow in turn. */
    private var led = false
    private fun lead(goal: Int) {
        led = true
        try { scrollTo(scrollX, goal) } finally { led = false }
    }
    /** The place that someone chose in this reading view, and where the source stood by then. It holds until the source
     *  is scrolled. The source can end earlier than this view, and this view must not jump back then. */
    private var chosen: Pair<Spot, Int>? = null
    /** Shows the place that the text beside this view shows at its top. */
    private fun follow() {
        val writer = writer ?: return
        val own = layout ?: return
        if (finger) return
        val place = chosen?.takeIf { it.second == writer.scrollY }?.first
        if (place == null) {
            if (flies) return
            lead(beside(writer) ?: return)
            chosen = null
        } else lead((own.getLineTop(own.getLineForOffset(place.line.coerceAtMost(length()))) - place.below)
            .coerceIn(0, (own.height - pageHeight).coerceAtLeast(0)))
        followed = scrollY
    }
    /** Shows in the source the place that someone scrolled the reading view to. */
    private fun goAlong(view: NativeEditor) {
        val goal = beside(view) ?: return
        held = null
        removeCallbacks(steady)
        lead(goal)
        val lines = view.layout ?: return
        val top = lines.getLineForVertical(view.scrollY)
        view.chosen = Spot(lines.getLineStart(top), lines.getLineTop(top) - view.scrollY) to scrollY
        view.followed = view.scrollY
    }
    /** The text of a tab as this view held it. [drawn] are the pictures and tables that the text carries along. */
    private class Kept(val hash: Int, val state: Parcelable, val owned: MutableMap<Span, List<Any>>,
                       val accent: Int, val muted: Int, val code: Typeface, val drawn: List<Any>)
    /** Puts the text of a tab away before another one takes its place. */
    private fun keepText() {
        val path = desk.texts.shown
        if (!desk.keepsSteps(path)) return
        clearMatch()
        val state = runCatching { onSaveInstanceState() }.getOrNull() ?: return
        // They are drawn anew when the tab comes back.
        for (span in embedded.map { it.span } + placed.flatMap { it.spans }) (span as? PictureSpan)?.bitmap = null
        desk.texts.keep(path, length(), Kept(text.toString().hashCode(), state, owned, paintedAccent, paintedMuted, paintedCode,
            embedded.map { it.span } + rows + formulas.values.flatten() + placed.flatMap { it.spans }))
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
    /** Takes the text that another program or device gave the open note. Only what differs is written, in one step that can
     *  be undone, and the steps before it stay. Looks and drawings move with their words until the new text was read. */
    private fun takeOver() {
        clearMatch()
        val composed = composing
        clearComposingText()
        val change = propertyEdit(text.toString(), desk.source)
        text.replace(change.start, change.end, change.value)
        // A keyboard would go on with the word as it was.
        if (composed) context.getSystemService(InputMethodManager::class.java)?.restartInput(this)
    }
    /** Takes every drawing out of the text, so that its source shows. */
    private fun leaveSource() {
        val drawn = embedded.map { it.span } + rows + formulas.values.flatten() + placed.flatMap { it.spans }
        if (drawn.isNotEmpty()) {
            beginBatchEdit()
            drawn.forEach { text.removeSpan(it) }
            endBatchEdit()
        }
        rows.clear()
        formulas.clear()
        embedded = emptyList()
        cardsWait = emptySet()
        placed = emptyList()
        widths.clear()
    }
    /** The paint of a drawing. The one of the view gets the colour of the text only when it draws. */
    private fun ink() = TextPaint().apply { set(paint); color = currentTextColor }
    /** Shows pictures and notes in the place of their links, and asks for those near the part that can be seen. What was shown
     *  once keeps its place, so that nothing jumps on the way back. Until something is there, its name stands in the text. */
    private fun placeLinks(anew: Boolean = false) {
        val parsed = structure ?: return
        val available = room
        // What belongs to an earlier text stays where it is until the new one is ready.
        if (available <= 0 || paintMode != Mode.READ || !desk.annotationsReady || parsed !== desk.structure ||
            bufferRevision != desk.revision || parsed.shown.isEmpty() && embedded.isEmpty()) return
        val wanted = linksNearby(parsed)
        val before = embedded.groupByTo(HashMap()) { it.look }
        val next = ArrayList<Shown>()
        val waiting = LinkedHashSet<Pair<FormulaLook, Int>>()
        var changed = false
        var away = unplaced
        fun touch(at: Int) {
            changed = true
            if (at !in searched) away = true
        }
        beginBatchEdit()
        for (block in parsed.shown) {
            if (block.end > length() || folded(block.start)) continue
            val link = block.item as NoteLink
            val note = if (block.note) desk.liveNotes[link.target]?.item ?: continue else null
            val size = if (block.note) null else desk.pictureSizes[link.target] ?: continue
            val about = if (note == null) available else cardLook(note.excerpt, available) { waiting.add(it) }
            val look = listOf(link.target, note ?: size, about, block.width)
            val known = if (anew) null else before[look]?.removeFirstOrNull()
            val shown = known ?: Shown(look, when {
                note != null -> NoteEmbedSpan(NoteEmbed(link, note), about as CardLook, ink(), accent, muted, codeFace, lineSpacingMultiplier)
                size != null -> PictureSpan(link, size.across, size.down, block.width, available,
                    resources.displayMetrics.density, lineSpacingMultiplier)
                else -> continue
            })
            next.add(shown)
            val span = shown.span
            val bitmap = if (note == null) desk.livePictures[link.target]?.item else null
            val drawn = span is PictureSpan && span.bitmap !== bitmap
            if (span is PictureSpan) span.bitmap = bitmap
            if (known == null) touch(block.start)
            // Android draws a span again that is set once more.
            if (drawn || known == null || text.getSpanStart(span) != block.start || text.getSpanEnd(span) != block.end)
                text.setSpan(span, block.start, block.end, Spanned.SPAN_EXCLUSIVE_EXCLUSIVE)
        }
        for (gone in before.values.flatten()) {
            touch(text.getSpanStart(gone.span))
            text.removeSpan(gone.span)
        }
        endBatchEdit()
        embedded = next
        cardsWait = waiting
        desk.loadBlocks(wanted) { if (isAttachedToWindow) steadily { lookForLinks() } }
        if (!changed) return
        // The names have looks that nothing may show above what took their place.
        decorate(near = !away)
        if (misses()) scheduleRestyle()
    }
    /** What the links in the part that can be seen lack, and then those a page above it and one below, the nearest first. */
    private fun linksNearby(parsed: Structure): Wanted {
        val wanted = Wanted(memory = PICTURE_MEMORY)
        val lines = layout
        unplaced = lines == null || height <= 0
        if (lines == null || unplaced) return wanted
        val seen = lines.getLineForVertical(scrollY)..lines.getLineForVertical(scrollY + height)
        var first = lines.getLineStart(lines.getLineForVertical((scrollY - height).coerceAtLeast(0)))
        var last = lines.getLineEnd(lines.getLineForVertical(scrollY + 2 * height))
        val page = lines.getLineStart(seen.first)..lines.getLineEnd(seen.last)
        val (notes, pictures) = parsed.shown.filter { it.end > first && it.start <= last && !folded(it.start) }
            .sortedBy { maxOf(page.first - it.start, it.start - page.last, 0) }.partition { it.note }
        fun LiveBlock.target() = (item as NoteLink).target
        notes.map { it.target() }.filterTo(wanted.notes) { desk.liveNotes[it]?.age != desk.vaultAge }
        val chosen = fitting(pictures.map { it.target() }.distinct().take(NEAR_PICTURES), wanted.memory) { desk.pictureSizes[it]?.bytes }
        wanted.seen.addAll(chosen)
        chosen.filterTo(wanted.pictures) { desk.livePictures[it]?.age != desk.vaultAge }
        // A picture that has to wait has its turn as soon as it can be seen.
        for (block in pictures) if (block.target() !in chosen) {
            if (block.start > page.last) last = minOf(last, block.start - 1)
            else if (block.end < page.first) first = maxOf(first, block.end)
        }
        searched = first..last
        desk.letGo(wanted)
        return wanted
    }
    /** Something is there by now, or another part can be seen. */
    private fun lookForLinks() {
        val before = cardsWait
        placeLinks()
        if (cardsWait != before && cardsWait.isNotEmpty()) askFormulas()
    }
    private fun applyTables() {
        // The rows of the text before stay until this one was read.
        if (paintMode == Mode.READ && !desk.annotationsReady) return
        rows.forEach { text.removeSpan(it) }
        rows.clear()
        tablesWait = emptySet()
        if (paintMode == Mode.LIVE) return
        val before = measured
        measured = HashMap()
        val parsed = structure ?: return
        if (room <= 0 || paintMode != Mode.READ || parsed.tables.isEmpty() || !desk.annotationsReady ||
            parsed !== desk.structure || bufferRevision != desk.revision) return
        var cells = 0
        var sources = 0
        val waiting = LinkedHashSet<Pair<FormulaLook, Int>>()
        val missing = desk.missing
        val (found, faded) = accent to muted
        val colour: (CellPiece) -> Int = { if (it.target != null && it.target in missing) faded else found }
        for (table in parsed.tables) {
            cells += table.rows.size * table.align.size
            // The rest of a very large note keeps its source.
            if (cells > MOST_CELLS || table.end > length()) break
            if (folded(table.start)) continue
            val inset = parsed.read.margin(table.start)
            val available = (room - dp(inset)).coerceAtLeast(1)
            sources += table.formulas.size
            val ready = cellFormulas(if (sources > 3 * MOST_CELL_FORMULAS) emptyList() else table.formulas, available) { waiting.add(it) }
            val look = TableLook(table.align, table.rows, available, formulas = ready)
            val drawn = before[look] ?: TableLayout(look, ink(), codeFace)
            measured[look] = drawn
            for ((line, range) in tableLines(text, table).withIndex()) {
                val row = when { line == 0 -> 0; line == 1 -> null; line - 1 < table.rows.size -> line - 1; else -> break }
                val span = TableRowSpan(drawn, row, colour, lineSpacingMultiplier)
                text.setSpan(span, range.first, range.last + 1, Spanned.SPAN_EXCLUSIVE_EXCLUSIVE)
                rows.add(span)
            }
        }
        tablesWait = waiting
    }
    /** The picture of a formula, if it is there. It [asks] for one that is missing. One that was made for another width stays
     *  until the right one is there. */
    private inline fun pictureOf(look: FormulaLook, room: Int, asks: (Pair<FormulaLook, Int>) -> Unit): FormulaPicture? {
        val picture = desk.formulas[look]
        if (if (picture == null) look !in desk.formulas else !picture.fits(room)) asks(look to room)
        return picture
    }
    /** The pictures of the formulas in cells that are there, by their source. */
    private inline fun cellFormulas(sources: List<String>, room: Int, asks: (Pair<FormulaLook, Int>) -> Unit): Map<String, FormulaPicture> {
        if (sources.isEmpty()) return emptyMap()
        val found = HashMap<String, FormulaPicture>()
        for (tex in sources) {
            val picture = pictureOf(lookOf(tex), room, asks)
            if (picture != null) found[tex] = picture
        }
        return found
    }
    private inline fun cardLook(shown: Excerpt?, width: Int, asks: (Pair<FormulaLook, Int>) -> Unit): CardLook {
        val cells = cellFormulas(shown?.formulas.orEmpty(), width, asks)
        val math = ArrayList<FormulaPicture?>()
        if (shown != null) for (formula in shown.math)
            math.add(pictureOf(lookOf(formula), shown.roomAt(formula.start, cardRoom(width, paint.density), paint.density), asks))
        return CardLook(width, cells, math)
    }
    /** Comes last, as it asks for what the tables and the cards wait for as well. */
    private fun applyFormulas() {
        if (paintMode == Mode.READ && !desk.annotationsReady) return
        formulas.values.forEach { spans -> spans.forEach { text.removeSpan(it) } }
        formulas.clear()
        // The source beside a reading view must not stop the pictures of that view.
        if (paintMode != Mode.READ && !drawsFormulas) return
        drawsFormulas = paintMode == Mode.READ
        if (drawsFormulas) askFormulas() else desk.drawFormulas(emptyList()) {}
    }
    private fun askFormulas() = desk.drawFormulas(placeFormulas() + tablesWait + cardsWait) { steadily { placeFormulas(); placeCells() } }
    /** Draws the tables and the cards again that waited for a picture that is there now. */
    private fun placeCells() {
        if (paintMode != Mode.READ || !desk.annotationsReady || bufferRevision != desk.revision) return
        if (tablesWait.any { it.first in desk.formulas }) applyTables()
        if (cardsWait.any { it.first in desk.formulas }) placeLinks()
    }
    /** Shows the pictures that are ready and returns the others, each with the width it has. */
    private fun placeFormulas(): List<Pair<FormulaLook, Int>> {
        val parsed = structure ?: return emptyList()
        if (room <= 0 || paintMode != Mode.READ || parsed.math.isEmpty() || !desk.annotationsReady ||
            parsed !== desk.structure || bufferRevision != desk.revision) return emptyList()
        val waiting = mutableListOf<Pair<FormulaLook, Int>>()
        beginBatchEdit()
        for (formula in parsed.math.take(1000)) {
            if (formula in formulas || formula.end > length() || folded(formula.start)) continue
            val look = lookOf(formula)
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
    /** The callouts that are folded in this view. The caret opens one in live preview while someone [writes]. */
    private fun shutNow(writes: Boolean): Set<Fold> {
        val folds = structure?.folds.orEmpty()
        return when {
            folds.isEmpty() || paintMode == Mode.RAW || paintMode == Mode.LIVE && desk.findOpen -> emptySet()
            paintMode == Mode.LIVE && writes -> folds.shut(desk.turned, minOf(selectionStart, selectionEnd), maxOf(selectionStart, selectionEnd))
            else -> folds.shut(desk.turned)
        }
    }
    private fun folded(at: Int) = paintedShut.any { at in it.start until it.end }
    /** The lines of the selection, whose marks live preview shows. */
    private fun lookedAt(): Revealed? {
        val from = minOf(selectionStart, selectionEnd)
        if (paintMode != Mode.LIVE || from < 0) return null
        val to = maxOf(selectionStart, selectionEnd)
        val touched = structure?.touched(text, from, to).orEmpty()
        val writes = isFocused && writing || from < to
        // The lines of a block that stays drawn have no marks, and the caret would be as tall as the block.
        val shut = shutNow(writes)
        if (!writes && touched.any { it.alone }) return Revealed(-1, -1, -1, emptySet(), shut)
        val end = text.indexOf('\n', to).let { if (it < 0) length() else it }
        val start = text.lastIndexOf('\n', from - 1) + 1
        return Revealed(start, end, structure?.markerAt(selectionEnd) ?: -1,
            if (writes) touched.map { it.start }.toSet() else emptySet(), shut,
            if (writes) structure?.live?.codeAround(text, start, end) ?: start..end else start..end)
    }
    /** The rest of a line keeps its look while the caret is on it. A bullet or a box stays until the caret touches it. */
    private fun Revealed.hides(mark: Span) = when (mark.kind) {
        "hidden", "tail", "capital", "rule", "footnote", "spent" -> mark.end <= start || mark.start >= end
        "fence", "fence-end" -> mark.end <= code.first || mark.start >= code.last
        "bullet", "checked", "unchecked" -> mark.start != marker
        "lead" -> mark.end != marker
        else -> lettersOf(mark.kind) == null || mark.end <= start || mark.start >= end
    }
    /** Live preview and the reading view look for blocks in the part that can be seen, a page above it and one below. */
    private fun misses(): Boolean {
        val lines = layout ?: return false
        val blocks = when (paintMode) { Mode.LIVE -> structure?.drawable; Mode.READ -> structure?.shown; else -> null }
        if (blocks.isNullOrEmpty() || height <= 0) return false
        return lines.getLineStart(lines.getLineForVertical(scrollY)) < searched.first ||
            lines.getLineEnd(lines.getLineForVertical(scrollY + height)) > searched.last
    }
    /** What the drawing of a block depends on. Null leaves its source, and [WAITING] what is there until it was loaded. */
    private fun lookOf(block: LiveBlock, parsed: Structure, wanted: Wanted): Any? {
        val item = block.item
        val available = (room - dp(parsed.live.margin(item.start))).coerceAtLeast(1)
        return when (item) {
            is NoteTable -> {
                val missing = desk.missing
                val lost = if (missing.isEmpty()) emptySet() else
                    item.rows.flatten().flatMap { it.pieces }.mapNotNull { it.target }.filter { it in missing }.toSet()
                TableLook(item.align, item.rows, available, shrinks = true, cellFormulas(item.formulas, available) { wanted.ask(it) }) to lost
            }
            is Formula -> {
                val look = lookOf(item)
                val picture = desk.formulas[look]
                if (picture != null && picture.fits(available)) picture to available
                else if (picture == null && look in desk.formulas) null
                else {
                    wanted.ask(look to available)
                    WAITING
                }
            }
            is NoteLink -> {
                val target = item.target
                val known = if (block.note) desk.liveNotes[target] else desk.livePictures[target]
                if (known?.age != desk.vaultAge) (if (block.note) wanted.notes else wanted.pictures).add(target)
                val shown = known?.item
                if (known == null) WAITING
                else if (shown is NoteText) shown to cardLook(shown.excerpt, available) { wanted.ask(it) }
                else shown?.let { it to available }
            }
            else -> null
        }
    }
    /** The same formula on places of different widths has one picture. Each width asks for its own only once. */
    private fun Wanted.ask(what: Pair<FormulaLook, Int>) {
        if (desk.formulas[what.first] == null || loads && widths.add(what)) formulas.add(what)
    }
    /** A formula in a cell, as large as its words. */
    private fun lookOf(tex: String) = FormulaLook(tex, false, textSize * 1.12f, currentTextColor)
    private fun lookOf(formula: Formula) = FormulaLook(formula.tex, formula.display,
        textSize * 1.12f * if (formula.heading > 0) headingScale(formula.heading) else 1f, currentTextColor)
    /** The spans of the reading view for the lines of a block. */
    private fun drawingOf(block: LiveBlock, look: Any, lines: Int): List<ReplacementSpan> {
        val (what, about) = look as Pair<*, *>
        val item = block.item
        val first = when (what) {
            is TableLook -> {
                if (measured.size > 40) measured.clear()
                val table = measured.getOrPut(what) { TableLayout(what, ink(), codeFace) }
                val lost = about as Set<*>
                val (found, faded) = accent to muted
                val colour: (CellPiece) -> Int = { if (it.target != null && it.target in lost) faded else found }
                return List(lines) { line ->
                    val row = if (line == 0) 0 else line - 1
                    if (line == 1 || row >= what.rows.size) TableRowSpan(table, null, colour, lineSpacingMultiplier)
                    else TableRowSpan(table, row, colour, lineSpacingMultiplier)
                }
            }
            is FormulaPicture -> FormulaSpan(what, (item as Formula).tex, about as Int, item.alone, lineSpacingMultiplier)
            is Bitmap -> PictureSpan(item as NoteLink, what.width, what.height, block.width, about as Int,
                resources.displayMetrics.density, lineSpacingMultiplier, what)
            is NoteText -> NoteEmbedSpan(NoteEmbed(item as NoteLink, what), about as CardLook, ink(), accent, muted, codeFace, lineSpacingMultiplier)
            else -> return emptyList()
        }
        return List(lines) { if (it == 0) first else SpentLineSpan() }
    }
    /** Draws the blocks near the part that can be seen, apart from the ones that are open. What is drawn already and
     *  still right is not touched, so a keystroke changes nothing here, and the layout comes to rest. */
    private fun placeBlocks(now: Revealed?) {
        val parsed = structure ?: return
        if (parsed.drawable.isEmpty() && placed.isEmpty()) return
        val lines = layout
        unplaced = lines == null || height <= 0 || room <= 0
        if (lines == null || unplaced) return
        val first = lines.getLineStart(lines.getLineForVertical((scrollY - height).coerceAtLeast(0)))
        val last = lines.getLineEnd(lines.getLineForVertical(scrollY + 2 * height))
        searched = first..last
        val wanted = Wanted()
        val next = LinkedHashMap<LiveBlock, Any>()
        fun consider(block: LiveBlock, loads: Wanted) {
            if (now != null && (block.start in now.open || now.shut.any { block.start in it.start until it.end })) return
            val picture = (block.item as? NoteLink)?.takeIf { !block.note }
            if (picture != null && picture.target !in loads.seen) {
                if (loads.seen.size >= MOST_PICTURES) return
                loads.seen.add(picture.target)
            }
            lookOf(block, parsed, loads)?.let { next[block] = it }
        }
        parsed.blocks.forEach(first, last + 1) { consider(it, wanted) }
        // Drawings further away stay, so that nothing jumps on the way back, as long as they are few.
        if (placed.sumOf { it.weight } <= MOST_PLACED) {
            val spare = Wanted(loads = false)
            for (drawn in placed) {
                val block = parsed.blockAt(text.getSpanStart(drawn.spans.first())) ?: continue
                if (block.end <= first || block.start > last) consider(block, spare)
            }
        }
        val before = placed
        val kept = ArrayList<Placed>()
        var changed = false
        beginBatchEdit()
        for (drawn in before) {
            val block = parsed.blockAt(text.getSpanStart(drawn.spans.first()))
            val look = block?.let(next::get)
            // The look of a table holds all of its cells.
            val same = if (block == null || look == null) false else if (look === WAITING) block.same(drawn.block)
                else look == drawn.look && (block.item is NoteTable || block.same(drawn.block))
            if (block != null && same &&
                drawn.spans.indices.all { text.getSpanStart(drawn.spans[it]) == block.start + drawn.places[it].first &&
                    text.getSpanEnd(drawn.spans[it]) == block.start + drawn.places[it].last + 1 }) {
                drawn.block = block
                next.remove(block)
                kept.add(drawn)
            } else {
                drawn.spans.forEach { text.removeSpan(it) }
                changed = true
            }
        }
        for ((block, look) in next) {
            if (look === WAITING || block.end > length()) continue
            val places = tableLines(text, block)
            val spans = drawingOf(block, look, places.size)
            if (spans.isEmpty()) continue
            spans.forEachIndexed { line, span ->
                text.setSpan(span, places[line].first, places[line].last + 1, Spanned.SPAN_EXCLUSIVE_EXCLUSIVE)
            }
            kept.add(Placed(block, look, spans, places.map { it.first - block.start..it.last - block.start }))
            changed = true
        }
        endBatchEdit()
        placed = kept
        desk.loadBlocks(wanted) { if (isAttachedToWindow) steadily { decorate() } }
        // Drawings can be shorter than their source, and then more of the note can be seen.
        if (changed && misses()) scheduleRestyle()
    }
    /** Paints the marks that differ from what is there. With [near], only those around the part that can be seen, so that
     *  a key costs the same in a short note and in a long one. The rest follows after a pause. */
    private fun decorate(near: Boolean = false) {
        // Many keyboards compose a word as soon as the caret is in it. Styles do not disturb that.
        if (composing && !desk.annotationsReady || !desk.ready || bufferRevision != desk.revision) return
        val buffer = text ?: return
        val wanted = linkedSetOf<Span>()
        val long = buffer.length > LONG_NOTE
        val view = layout
        val now = lookedAt()
        val shut = now?.shut ?: shutNow(false)
        val part = near && !long && view != null && height > 0 &&
            shut.size == paintedShut.size && shut.all { fold -> paintedShut.any { it.key == fold.key } }
        var first = 0
        var last = buffer.length
        if (paintMode == Mode.RAW) paintedShut = emptySet()
        else {
            if (!desk.annotationsReady || structure !== desk.structure) return
            if (long) unplaced = view == null
            if (long || part) {
                if (view == null || height <= 0) return
                first = view.getLineStart(view.getLineForVertical((scrollY - height).coerceAtLeast(0)))
                last = min(last, view.getLineEnd(view.getLineForVertical(scrollY + 2 * height)))
            }
            revealed = now
            paintedShut = shut
            if (paintMode == Mode.LIVE) placeBlocks(now)
            val instead = placed.map { Span("", it.block.start, it.block.end) } +
                embedded.map { Span("", buffer.getSpanStart(it.span), buffer.getSpanEnd(it.span)) }.filter { it.start < it.end }
            val drawn = if (instead.isEmpty()) null else MarkIndex(instead)
            fun gone(start: Int, end: Int) = shut.any { it.start <= start && end <= it.end }
            // Android draws a block once for every style that begins inside it. The ground around it stays.
            fun covers(mark: Span) = shut.isNotEmpty() && gone(mark.start, mark.end) ||
                drawn?.at(mark.start)?.let { it.start <= mark.start && it.end >= mark.end } == true &&
                mark.kind != "inset" && mark.kind != "quote" && !mark.kind.startsWith("callout")
            val missing = desk.missing
            val links = structure?.destinations
            fun lost(at: Int) = missing.isNotEmpty() && links?.at(at)?.target.let { it != null && it in missing }
            val marks = if (paintMode == Mode.READ) structure?.read else structure?.live
            marks?.forEach(first, last) { mark ->
                val start = if (part) mark.start else maxOf(first, mark.start)
                val end = minOf(if (part) buffer.length else last, mark.end)
                if (start < end && (now == null || now.hides(mark)) && !covers(mark)) {
                    var sign: String? = null
                    if (mark.kind == "hidden") structure?.signs?.forEach(mark.start, mark.end) { sign = it.kind }
                    wanted.add(Span(when {
                        mark.kind == "link" && lost(mark.start) -> "missing"
                        mark.kind == "tail" && lost(mark.start) -> "absent"
                        sign != null -> if (shut.any { it.key == sign }) "sign-closed" else "sign-open"
                        else -> mark.kind
                    }, start, end))
                }
            }
            for (fold in structure?.folds.orEmpty()) {
                if (gone(fold.title, fold.start)) continue
                val closed = fold in shut
                val lines = Span(if (closed) "fold-closed" else "fold-open", fold.title, fold.start - 1)
                for (mark in if (closed) goneMarks(buffer, fold.start, fold.end) + lines else listOf(lines))
                    if (!part || mark.end > first && mark.start < last) wanted.add(mark)
            }
        }
        // Android moves spans with the text. Keep every style already in the right place,
        // and only touch spans installed here, never an IME, selection or accessibility span.
        val retained = mutableMapOf<Span, List<Any>>()
        val pen = Pen(accent, muted, codeFace, lightInk(currentTextColor), resources.displayMetrics.density,
            paintMode == Mode.LIVE, { layout }, lineSpacingMultiplier) { room }
        beginBatchEdit()
        for ((old, styles) in owned) {
            val actual = Span(old.kind, buffer.getSpanStart(styles.first()), buffer.getSpanEnd(styles.first()))
            if (part && actual.start < actual.end && (actual.end <= first || actual.start >= last))
                retained.put(actual, styles)?.forEach { buffer.removeSpan(it) }
            else if (paintedAccent == accent && paintedMuted == muted && (old.kind != "code" && old.kind != "mono" || paintedCode === codeFace) &&
                (!old.kind.startsWith("fence") || paintedLines == lineSpacingMultiplier) && wanted.remove(actual)) retained[actual] = styles
            else styles.forEach { buffer.removeSpan(it) }
        }
        // What moves the later rows of an item in has to be there when its margin breaks the lines anew.
        val (hanging, others) = wanted.partition { it.kind == "hang" }
        for (span in hanging + others) {
            val kind = span.kind
            val styles = pen.spans(kind) ?: continue
            // What is written at the end of a heading looks like it at once.
            val flags = if (kind.startsWith("heading")) Spanned.SPAN_EXCLUSIVE_INCLUSIVE else Spanned.SPAN_EXCLUSIVE_EXCLUSIVE
            styles.forEach { buffer.setSpan(it, span.start, span.end, flags) }
            retained[span] = styles
        }
        endBatchEdit()
        owned = retained
        // The caret of a block that stays drawn would be as tall as the block.
        val seen = paintMode != Mode.READ && !(paintMode == Mode.LIVE && (revealed?.start ?: 0) < 0)
        if (isCursorVisible != seen) isCursorVisible = seen
        paintedAccent = accent
        paintedMuted = muted
        paintedMissing = desk.missing
        paintedCode = codeFace
        paintedLines = lineSpacingMultiplier
    }
    /** Inserts a candidate only while the caret still follows the text it was ranked for. */
    fun complete(candidate: Candidate): Boolean {
        if (showing == Mode.READ || hasSelection() || typedName(text, selectionStart) != desk.matchingFor) return false
        settle()
        val link = completed(text, selectionStart, candidate.insert, rowAt(selectionStart)) ?: return false
        requestFocus()
        text.replace(link.start, link.end, link.value)
        setSelection((link.start + link.value.length).coerceAtMost(length()))
        desk.tookMatching(link.value, selectionStart)
        snapshot(immediate = false)
        return true
    }
    /** Follows the caret while candidates for a link or a tag are open. */
    fun locateLink() {
        linkSpot = if (desk.matching.isEmpty()) null else layout?.let { lines ->
            val caret = selectionStart
            val typed = typedName(text, caret)?.text ?: return@let null
            val line = lines.getLineForOffset(caret)
            val start = caret - typed.length
            // A name that wrapped continues at the start of the next line.
            val x = lines.getPrimaryHorizontal(if (lines.getLineForOffset(start) == line) start else caret)
            val top = lines.getLineTop(line) + totalPaddingTop - scrollY
            val bottom = lines.getLineBottom(line) + totalPaddingTop - scrollY
            if (bottom < 0 || top > height) null else LinkSpot(x.toInt() + totalPaddingLeft, top, bottom)
        }
    }
    /** The line with the caret in the pixels of the view, where someone writes, for a notice that must not cover it. */
    internal var caretLine by mutableStateOf<IntRange?>(null)
        private set
    private val watched get() = writer == null && (desk.news != null || desk.underway)
    internal fun locateCaret() {
        val lines = layout
        caretLine = if (lines == null || !isFocused || showing == Mode.READ || selectionEnd < 0) null else {
            val line = lines.getLineForOffset(selectionEnd.coerceAtMost(length()))
            val from = totalPaddingTop - scrollY
            (lines.getLineTop(line) + from..lines.getLineBottom(line) + from).takeIf { it.last > 0 && it.first < height }
        }
    }
    override fun onKeyDown(keyCode: Int, event: KeyEvent) = handled {
        if (!KeyEvent.isModifierKey(keyCode)) {
            land()
            (writer ?: reader)?.halt()
        }
        press(keyCode, event)
    }
    private fun press(keyCode: Int, event: KeyEvent): Boolean {
        if (event.hasNoModifiers() && desk.canComplete && !composing && linkSpot != null) {
            when (keyCode) {
                KeyEvent.KEYCODE_TAB, KeyEvent.KEYCODE_ENTER ->
                    if (complete(desk.matching[desk.matchingIndex])) return true
                KeyEvent.KEYCODE_DPAD_DOWN, KeyEvent.KEYCODE_DPAD_UP -> {
                    desk.stepMatching(if (keyCode == KeyEvent.KEYCODE_DPAD_DOWN) 1 else -1)
                    // The keyboard stays in the text, and so does a screen reader.
                    announceForAccessibility(desk.matching[desk.matchingIndex].label)
                    return true
                }
                KeyEvent.KEYCODE_ESCAPE -> { desk.refuseMatching(); return true }
            }
        }
        if (showing == Mode.READ && desk.panel == Panel.CLOSED && walk(keyCode, event)) return true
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
    /** Nobody sees a caret in the reading view. The keys move the page there, and Tab goes to what a tap can do. */
    private fun walk(keyCode: Int, event: KeyEvent): Boolean {
        val lines = layout ?: return false
        val back = event.hasModifiers(KeyEvent.META_SHIFT_ON)
        if (keyCode == KeyEvent.KEYCODE_TAB && (back || event.hasNoModifiers())) {
            if (tabLeaves) { leaveStop(); return false }
            val parsed = structure?.takeIf { desk.annotationsReady && it === desk.structure } ?: return false
            // The first one is on the page that is being read.
            val top = lines.getLineForVertical(scrollY)
            val from = stop?.start ?: if (back) lines.getLineEnd(lines.getLineForVertical(scrollY + pageHeight)) else lines.getLineStart(top) - 1
            leaveStop()
            val next = parsed.stops.filter { !folded(it.start) }.beside(from, back) ?: return false
            stop = next
            text.setSpan(stopMark, next.start, next.end, Spanned.SPAN_EXCLUSIVE_EXCLUSIVE)
            setSelection(next.start)
            hold(Hold(next.start, Aim.Show(.25f)))
            val fold = parsed.folds.firstOrNull { it.title == next.start && next.kind == "fold" }
            announceForAccessibility((if (fold == null) "" else tr(if (folded(fold.start)) "Collapsed" else "Expanded") + " ") +
                shownText(next.start, next.end))
            return true
        }
        val opens = keyCode == KeyEvent.KEYCODE_ENTER || keyCode == KeyEvent.KEYCODE_NUMPAD_ENTER || keyCode == KeyEvent.KEYCODE_SPACE
        if (opens && stop != null && event.hasNoModifiers()) { activate(); return true }
        val far = (pageHeight - 2 * lineHeight).coerceAtLeast(lineHeight)
        val way = when (keyCode) {
            KeyEvent.KEYCODE_DPAD_DOWN -> 3 * lineHeight
            KeyEvent.KEYCODE_DPAD_UP -> -3 * lineHeight
            KeyEvent.KEYCODE_PAGE_DOWN -> far
            KeyEvent.KEYCODE_PAGE_UP -> -far
            KeyEvent.KEYCODE_SPACE -> if (back) -far else far
            KeyEvent.KEYCODE_MOVE_HOME -> -lines.height
            KeyEvent.KEYCODE_MOVE_END -> lines.height
            KeyEvent.KEYCODE_DPAD_LEFT, KeyEvent.KEYCODE_DPAD_RIGHT -> 0
            else -> return false
        }
        val whole = keyCode == KeyEvent.KEYCODE_MOVE_HOME || keyCode == KeyEvent.KEYCODE_MOVE_END
        // With Shift the keys go on with a selection.
        if (!event.hasNoModifiers() && !(whole && event.hasModifiers(KeyEvent.META_CTRL_ON)) &&
            !(back && keyCode == KeyEvent.KEYCODE_SPACE)) return false
        held = null
        removeCallbacks(steady)
        scrollTo(scrollX, (scrollY + way).coerceIn(0, (lines.height - pageHeight).coerceAtLeast(0)))
        return true
    }
    private fun leaveStop() {
        if (stop == null) return
        stop = null
        text?.removeSpan(stopMark)
    }
    /** After Esc, Tab moves the focus. A keyboard alone could not reach the bars around the text otherwise. */
    private var tabLeaves = false
    private fun continueList(): Boolean {
        if (!isEnabled || selectionStart < 0 || composing || showing == Mode.READ || desk.panel != Panel.CLOSED) return false
        return enterAsks(text, minOf(selectionStart, selectionEnd), maxOf(selectionStart, selectionEnd),
            desk.preferences.smartLists, ::rowAt) && format("enter")
    }
    /** Runs one of the commands of the core on the lines of the selection. False where the key keeps its own meaning. */
    fun format(action: String): Boolean {
        settle()
        if (showing == Mode.READ || !isEnabled || selectionStart < 0) return false
        val from = minOf(selectionStart, selectionEnd)
        val to = maxOf(selectionStart, selectionEnd)
        val (first, lines) = linesFor(action, text, from, to)
        val next = editLines(action, lines, desk.preferences.indent) ?: return false
        write(first, lines, next)
        return true
    }
    /** Puts what the core made of the [lines] from [first] on in their place, with its selection. */
    private fun write(first: Int, lines: EditLines, next: EditLines) {
        requestFocus()
        // One replacement is one step to undo, and only what differs is written.
        val change = propertyEdit(lines.all, next.all)
        if (change.start != change.end || change.value.isNotEmpty())
            text.replace(first + change.start, first + change.end, change.value)
        val start = first + next.before.length
        setSelection(start, start + next.selected.length)
        snapshot(immediate = false)
    }
    /** Writes links to files or notes, one to a line. The core keeps a table, code or the properties whole, and then they
     *  can land beside the caret. */
    fun insertLinks(links: String) {
        settle()
        if (showing == Mode.READ) return
        val from = minOf(selectionStart, selectionEnd).coerceAtLeast(0)
        val to = maxOf(selectionStart, selectionEnd).coerceAtLeast(0)
        val note = EditLines(text.substring(0, from), text.substring(from, to), text.substring(to, length()))
        write(0, note, editLines("insert", note, links = links) ?: EditLines(note.before + links, "", note.after))
    }
    /** Writes a link at a place of the view, where someone let go of a file from the list. */
    fun drop(link: String, x: Float, y: Float) {
        if (showing == Mode.READ || !isEnabled) return
        settle()
        setSelection(dropPlace(x, y))
        insertLinks(link)
    }
    private fun tableAt(at: Int): Boolean = if (desk.annotationsReady) desk.structure.inTable(at) else inTable(text, at)
    /** Whether a place is in a row, also in one without a bar at its start. */
    private fun rowAt(at: Int) = inRow(text, at) || tableAt(at)
    /** Whether the rows and the columns around the caret can be changed. */
    val inTable: Boolean get() = showing != Mode.READ && selectionEnd >= 0 && tableAt(selectionEnd)
    private fun addTableCommands(menu: Menu) {
        for (edit in TableEdit.entries) menu.add(R.id.table_commands, edit.ordinal + 1, 50 + edit.ordinal, tr(edit.label))
    }
    private fun runTable(item: MenuItem): Boolean {
        if (item.groupId != R.id.table_commands) return false
        val edit = TableEdit.entries.getOrNull(item.itemId - 1) ?: return false
        changeTable(edit)
        return true
    }
    /** Changes the rows or the columns around the caret, and says why when nothing would be left. */
    internal fun changeTable(edit: TableEdit) {
        if (!format(edit.action) && edit.refusal != null && inTable) desk.news = Notice(tr(edit.refusal))
    }
    /** A mouse opens this menu. Android asks for it before every other menu as well, and only then has no items of its own. */
    override fun onCreateContextMenu(menu: ContextMenu) {
        super.onCreateContextMenu(menu)
        if (menu.size() == 0 || writer != null) return
        addLinkCommands(menu)
        for (i in 0 until menu.size()) menu.getItem(i).takeIf { it.groupId == R.id.link_commands }?.setOnMenuItemClickListener { runLink(it) }
        if (!inTable) return
        val table = menu.addSubMenu(Menu.NONE, Menu.NONE, 50, tr("Table"))
        addTableCommands(table)
        for (i in 0 until table.size()) table.getItem(i).setOnMenuItemClickListener { runTable(it) }
    }
    /** Puts the selection between the brackets of a link or takes it out of them. */
    fun wikiLink() {
        settle()
        if (!hasSelection()) { replace("[["); return }
        if (showing == Mode.READ || !isEnabled) return
        val start = minOf(selectionStart, selectionEnd)
        val end = maxOf(selectionStart, selectionEnd)
        val selected = linkWords(text, start, end, rowAt(start))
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
        if (showing == Mode.READ) desk.unfold(start)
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
    private fun replaces(revision: Long) = !composing && isEnabled && showing != Mode.READ && desk.findOpen &&
        bufferRevision == revision && desk.revision == revision
    /** Puts the text with all matches replaced in the place of this one, in one step to undo. The selection is from [start]
     *  to [end] there, and the line of [place] stays where it is on the page. */
    internal fun replaceMatches(revision: Long, updated: String, start: Int, end: Int, place: Spot?): Boolean {
        if (!replaces(revision)) return false
        beginBatchEdit()
        try {
            clearMatch()
            val change = propertyEdit(text.toString(), updated)
            text.replace(change.start, change.end, change.value)
            setSelection(start.coerceIn(0, length()), end.coerceIn(0, length()))
        } finally { endBatchEdit() }
        if (place != null) hold(Hold(place))
        snapshot()
        return true
    }
    fun replaceMatch(revision: Long, start: Int, end: Int, value: String): Boolean {
        if (!replaces(revision) || start !in 0..end || end > length()) return false
        beginBatchEdit()
        try {
            clearMatch()
            text.replace(start, end, value)
            setSelection(start + value.length)
        } finally { endBatchEdit() }
        snapshot()
        return true
    }
    fun replace(value: String, delta: Int = 0) {
        settle()
        if (showing == Mode.READ) return
        requestFocus()
        val start = minOf(selectionStart, selectionEnd).coerceAtLeast(0)
        val end = maxOf(selectionStart, selectionEnd).coerceAtLeast(0)
        text.replace(start, end, value)
        setSelection((start + value.length + delta).coerceIn(0, length()))
        snapshot(immediate = false)
    }
}

/** Names a field for a screen reader. A content description can get in the way of the text in it, a hint does not.
 *  With [activate], its menu also does what a tap on a link or on the box of a task does. While someone only [reads],
 *  it is no field to write in. */
internal fun EditText.speakAs(label: String, activate: (() -> Boolean)? = null, reads: () -> Boolean = { false }) {
    accessibilityDelegate = object : View.AccessibilityDelegate() {
        override fun onInitializeAccessibilityNodeInfo(host: View, info: AccessibilityNodeInfo) {
            super.onInitializeAccessibilityNodeInfo(host, info)
            val name = tr(label)
            info.hintText = name
            if (text.isNullOrEmpty()) {
                info.text = name
                info.isShowingHintText = true
            }
            if (reads()) {
                info.isEditable = false
                info.className = "android.widget.TextView"
            }
            if (activate != null) info.addAction(AccessibilityNodeInfo.AccessibilityAction(R.id.activate_line,
                tr("Toggle a task or follow a link")))
        }
        override fun performAccessibilityAction(host: View, action: Int, args: Bundle?): Boolean =
            if (action == R.id.activate_line && activate != null) activate()
            else if (reads() && action == AccessibilityNodeInfo.ACTION_SET_TEXT) false
            else super.performAccessibilityAction(host, action, args)
    }
}
