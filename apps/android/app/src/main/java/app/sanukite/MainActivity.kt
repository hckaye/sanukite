package app.sanukite

import android.content.Intent
import android.content.res.Configuration
import android.graphics.Color as AndroidColor
import android.net.Uri
import android.os.Bundle
import android.text.format.Formatter
import android.view.KeyEvent
import android.view.KeyboardShortcutGroup
import android.view.KeyboardShortcutInfo
import android.view.Menu
import android.view.inputmethod.InputMethodManager
import androidx.activity.ComponentActivity
import androidx.activity.SystemBarStyle
import androidx.activity.compose.*
import androidx.activity.enableEdgeToEdge
import androidx.activity.result.contract.ActivityResultContracts
import androidx.activity.viewModels
import androidx.compose.foundation.*
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.*
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.ArrowBack
import androidx.compose.material.icons.automirrored.filled.ArrowForward
import androidx.compose.material.icons.automirrored.filled.List
import androidx.compose.material.icons.filled.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.saveable.rememberSaveableStateHolder
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.graphics.toArgb
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextDecoration
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.core.content.FileProvider
import androidx.lifecycle.lifecycleScope
import com.google.mlkit.vision.codescanner.GmsBarcodeScanning
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.withContext

class MainActivity : ComponentActivity() {
    private val desk by viewModels<Desk>()
    private val store by lazy { PlayStore(this, lifecycleScope, desk) }
    private lateinit var editor: NativeEditor
    private var foreground by mutableStateOf(false)
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()
        editor = NativeEditor(this, desk)
        desk.settle = { editor.settle(); editor.snapshot() }
        desk.hand = editor::take
        desk.rest = editor::rest
        QuickNoteWidget.refresh(applicationContext)
        // A rotation or a start from the recent apps brings the old intent once more.
        if (savedInstanceState == null && intent.flags and Intent.FLAG_ACTIVITY_LAUNCHED_FROM_HISTORY == 0) accept(intent)
        setContent {
            val dark = when (desk.preferences.theme) {
                "light" -> false
                "dark" -> true
                else -> isSystemInDarkTheme()
            }
            DisposableEffect(dark) {
                val clear = SystemBarStyle.auto(AndroidColor.TRANSPARENT, AndroidColor.TRANSPARENT) { dark }
                enableEdgeToEdge(clear, SystemBarStyle.auto(AndroidColor.argb(0xE6, 0xFF, 0xFF, 0xFF),
                    AndroidColor.argb(0x80, 0x1B, 0x1B, 0x1B)) { dark })
                onDispose { }
            }
            AppTheme(dark, desk.strong) {
                Surface(Modifier.fillMaxSize()) { Workspace(desk, editor, store) }
                FadeNews(desk, foreground)
                LaunchedEffect(foreground, desk.canTransfer, desk.provider, desk.vaultName) {
                    if (foreground) { if (desk.provider.isEmpty()) desk.watch() else desk.keepSyncing() }
                }
                LaunchedEffect(desk.ready, desk.busy, Inbox.waiting) {
                    if (desk.ready && !desk.busy) Inbox.take()?.let {
                        editor.settle()
                        editor.snapshot()
                        desk.receive(it)
                    }
                }
                // A rotation does not repeat what was asked for before it.
                val before = remember { desk.focusing }
                LaunchedEffect(desk.focusing) { if (desk.focusing != before) focusText(desk.typing) }
                LaunchedEffect(desk.ready, desk.vaultName) {
                    if (desk.ready) {
                        withFrameNanos { }
                        reportFullyDrawn()
                        store.restore()
                        desk.sync()
                        desk.lookAtFolder()
                    }
                }
                LaunchedEffect(desk.ready, desk.preferences.theme) {
                    if (desk.ready) startInTheme(applicationContext, desk.preferences.theme)
                }
            }
        }
    }
    /** Puts the caret into the text once the panel or the dialog before it is gone, and then shows the [keyboard]. */
    private suspend fun focusText(keyboard: Boolean) {
        repeat(120) {
            withFrameNanos { }
            if (desk.panel == Panel.CLOSED && !desk.busy && editor.isEnabled && editor.hasWindowFocus()) {
                editor.requestFocus()
                // A window that has just come back takes a moment to accept the keyboard.
                if (keyboard) repeat(20) {
                    if (getSystemService(InputMethodManager::class.java)?.showSoftInput(editor, 0) != false) return
                    withFrameNanos { }
                }
                return
            }
        }
    }
    private fun accept(intent: Intent) = when (intent.action) {
        NEW_NOTE -> Inbox.add(Inbox.Blank)
        DAILY_NOTE -> Inbox.add(Inbox.Daily)
        else -> Unit
    }
    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        accept(intent)
        val uri = intent.data ?: return
        if (intent.action == Intent.ACTION_VIEW && uri.scheme == OAuthScheme && uri.host == "callback") {
            desk.completeOAuth(uri.toString())
        }
    }
    override fun onStart() {
        super.onStart()
        desk.strong = wantsContrast(this)
        BackgroundSync.enter(applicationContext)
    }
    override fun onStop() {
        BackgroundSync.leave()
        super.onStop()
    }
    override fun onResume() {
        super.onResume()
        foreground = true
        if (desk.ready) { store.restore(); desk.sync(); desk.lookAtFolder(); desk.checkSource() }
    }
    override fun onPause() {
        foreground = false
        editor.snapshot()
        desk.checkpoint(editor.composing)
        desk.keepSource()
        super.onPause()
    }
    override fun onDestroy() {
        desk.settle = {}
        desk.hand = {}
        desk.rest = {}
        store.close()
        super.onDestroy()
    }
    override fun dispatchKeyEvent(event: KeyEvent): Boolean {
        if (event.action == KeyEvent.ACTION_DOWN && desk.panel == Panel.CLOSED) {
            if (event.keyCode == KeyEvent.KEYCODE_ESCAPE && event.hasNoModifiers() &&
                (event.repeatCount > 0 || escape())) return true
            if (desk.ready && !desk.busy && press(event)) return true
        }
        // A page or a source file is over the window. Of the commands, only this one is about it.
        if (event.action == KeyEvent.ACTION_DOWN && desk.panel == Panel.APP &&
            desk.preferences.keys.find(Chord.of(event)) == Shortcut.SAVE) {
            desk.saveSource()
            return true
        }
        return super.dispatchKeyEvent(event) || undo(event)
    }
    /** Esc goes back one step. Menus, dialogs and sheets take it before it comes here. False leaves it to the text,
     *  where it closes the list of links and lets Tab move the focus. */
    private fun escape(): Boolean {
        when {
            desk.canComplete && editor.hasFocus() && editor.linkSpot != null -> return false
            desk.findOpen -> desk.findOpen = false
            desk.wide && desk.focused -> desk.focused = false
            !editor.hasFocus() -> editor.requestFocus()
            // Android would go back to the note before.
            else -> return desk.mode == Mode.READ
        }
        return true
    }
    /** A button that cannot be pressed any more loses the focus. What it did can still be undone. */
    private fun undo(event: KeyEvent): Boolean {
        if (event.action != KeyEvent.ACTION_DOWN || desk.panel != Panel.CLOSED || !desk.ready || desk.busy ||
            desk.mode == Mode.READ || editor.hasFocus() || !event.isCtrlPressed || event.isAltPressed) return false
        val back = event.keyCode == KeyEvent.KEYCODE_Z && !event.isShiftPressed
        val again = event.keyCode == KeyEvent.KEYCODE_Z && event.isShiftPressed || event.keyCode == KeyEvent.KEYCODE_Y && !event.isShiftPressed
        if (!back && !again) return false
        editor.settle()
        editor.requestFocus()
        return editor.onTextContextMenuItem(if (back) android.R.id.undo else android.R.id.redo)
    }
    /** Android shows these beside its own when the person holds the Meta key and presses the slash. */
    override fun onProvideKeyboardShortcuts(data: MutableList<KeyboardShortcutGroup>, menu: Menu?, deviceId: Int) {
        super.onProvideKeyboardShortcuts(data, menu, deviceId)
        data.add(KeyboardShortcutGroup("Sanukite",
            Shortcut.entries.filter { desk.wide || !it.needsRoom }.flatMap { shortcut ->
                desk.preferences.keys.of(shortcut).map { KeyboardShortcutInfo(tr(shortcut.label), it.code, it.modifiers) }
            }))
    }
    /** False for keys that belong to the text or to Android. */
    private fun press(event: KeyEvent): Boolean {
        val pressed = Chord.of(event)
        val shortcut = desk.preferences.keys.find(pressed)
        if (shortcut == null) {
            if (!pressed.ctrl || pressed.shift || pressed.alt ||
                event.keyCode !in KeyEvent.KEYCODE_1..KeyEvent.KEYCODE_9) return false
            editor.settle()
            val at = if (event.keyCode == KeyEvent.KEYCODE_9) desk.tabs.lastIndex else event.keyCode - KeyEvent.KEYCODE_1
            desk.tabs.getOrNull(at)?.let { desk.go(it) }
            return true
        }
        val writes = shortcut.format != null || shortcut == Shortcut.LINK
        if (writes && !editor.hasFocus()) return false
        editor.settle()
        editor.snapshot()
        // Ctrl+Enter opens the link that the caret is on. The other keys are for the task.
        if (shortcut == Shortcut.ACTIVATE && event.keyCode != KeyEvent.KEYCODE_ENTER && editor.hasFocus()) {
            editor.activate(links = false)
            return true
        }
        return perform(desk, editor, shortcut)
    }
}

/** What a command does, for its keys and for the list of commands. False leaves the keys to the text. */
private fun perform(desk: Desk, editor: NativeEditor, shortcut: Shortcut): Boolean {
    when (shortcut) {
        Shortcut.NEW, Shortcut.NEW_TAB -> desk.go()
        Shortcut.OPEN -> desk.panel = Panel.OPEN
        Shortcut.SEARCH -> desk.showNotes(search = true, term = if (editor.hasFocus()) desk.selectedQuery() else null)
        Shortcut.COMMANDS -> desk.showCommands(focus = true)
        Shortcut.SETTINGS -> desk.panel = Panel.SETTINGS
        Shortcut.SHORTCUTS -> desk.panel = Panel.SHORTCUTS
        Shortcut.MANUAL -> desk.openManual()
        Shortcut.FIND, Shortcut.REPLACE -> {
            desk.findOpen = true
            desk.replaceOpen = shortcut == Shortcut.REPLACE && desk.mode != Mode.READ
        }
        Shortcut.NEXT_MATCH -> desk.findNext(1)
        Shortcut.PREVIOUS_MATCH -> desk.findNext(-1)
        Shortcut.RENAME -> desk.asking = Entry(desk.note.path) to FileAction.RENAME
        Shortcut.NEW_FOLDER -> desk.asking = Entry("", folder = true) to FileAction.FOLDER
        Shortcut.TAB_LEFT -> desk.moveTab(desk.note.path, desk.tabs.indexOf(desk.note.path) - 1)
        Shortcut.TAB_RIGHT -> desk.moveTab(desk.note.path, desk.tabs.indexOf(desk.note.path) + 1)
        Shortcut.SAVE -> desk.saveNow()
        Shortcut.CLOSE_TAB -> desk.closeTab()
        Shortcut.REOPEN_TAB -> if (desk.canReopen) desk.reopenTab()
        Shortcut.NEXT_TAB -> desk.nextTab(1)
        Shortcut.PREVIOUS_TAB -> desk.nextTab(-1)
        Shortcut.BACK -> desk.back()
        Shortcut.FORWARD -> desk.forward()
        Shortcut.READING -> desk.toggleReading()
        Shortcut.ACTIVATE -> if (!editor.hasFocus()) return false else editor.activate()
        Shortcut.SPLIT -> if (desk.wide) desk.mode = Mode.SPLIT else desk.news = Notice(tr("Not enough space for split view."))
        Shortcut.FOCUS -> if (desk.wide) {
            desk.focused = !desk.focused
            // The fields of the lists leave with them.
            if (desk.focused) editor.requestFocus()
        }
        Shortcut.SIDEBAR -> if (desk.wide) {
            desk.preferences.showSidebar(desk.focused || !desk.preferences.sidebar)
            desk.focused = false
            if (!desk.preferences.sidebar) editor.requestFocus()
        } else desk.showNotes(search = false)
        Shortcut.OUTLINE -> if (desk.wide) {
            desk.preferences.showOutline(desk.focused || !desk.preferences.outline)
            desk.focused = false
        } else desk.panel = Panel.OUTLINE
        Shortcut.LINK -> editor.wikiLink()
        Shortcut.LARGER -> desk.resizeText(1)
        Shortcut.SMALLER -> desk.resizeText(-1)
        Shortcut.DEFAULT_SIZE -> desk.resizeText(0)
        Shortcut.PROPERTIES -> desk.panel = Panel.PROPERTIES
        Shortcut.AGENT -> if (desk.agent.shown && desk.wide && !desk.focused) {
            desk.agent.shown = false
            editor.requestFocus()
        } else desk.showAgent()
        Shortcut.GRAPH -> desk.showIndex(Panel.GRAPH)
        else -> shortcut.format?.let(editor::format)
    }
    return true
}

/** A hardware keyboard is there to be used. */
@Composable private fun hasKeyboard() = LocalConfiguration.current.let {
    it.keyboard == Configuration.KEYBOARD_QWERTY && it.hardKeyboardHidden != Configuration.HARDKEYBOARDHIDDEN_YES
}

/** While nobody writes, live preview draws the block with the caret as well. */
@OptIn(ExperimentalLayoutApi::class)
@Composable private fun Writing(editor: NativeEditor) {
    val writes = WindowInsets.isImeVisible || hasKeyboard()
    LaunchedEffect(writes) { editor.writing = writes }
}

@Composable internal fun Action(label: String, image: ImageVector, run: () -> Unit) =
    IconButton(onClick = run) { Icon(image, label) }

/** The commands that write Markdown. [action] is their name in the core. By the [words] a search finds them as well. */
private enum class EditorTool(val label: String, val glyph: String, private val action: String? = null, val words: String = "") {
    UNDO("Undo", "↶"),
    REDO("Redo", "↷"),
    LINK("Insert link", "[[ ]]"),
    TASK("Insert task", "☐", "tasks"),
    INDENT("Indent", "→", "indent"),
    OUTDENT("Outdent", "←", "outdent"),
    HEADING1("Heading 1", "H1", "heading1"),
    HEADING2("Heading 2", "H2", "heading2"),
    HEADING3("Heading 3", "H3", "heading3"),
    TEXT("Plain text", "¶", "text"),
    BOLD("Bold", "B", "bold"),
    ITALIC("Italic", "I", "italic"),
    STRIKE("Strikethrough", "S", "strike"),
    CODE("Inline code", "</>", "code"),
    BULLET("Bulleted list", "• ≡", "bullets"),
    NUMBER("Numbered list", "1.", "numbers"),
    QUOTE("Quote", "❝", "quote", "Insert quote"),
    BLOCK("Code block", "{ }", "codeblock", "Insert code"),
    TABLE("Table", "⊞", "table", "Insert table"),
    RULE("Horizontal line", "―", "rule", "Insert line"),
    WEB_LINK("Web link", "www", "weblink");

    fun use(editor: NativeEditor) {
        if (action != null) { editor.format(action); return }
        editor.settle()
        when (this) {
            UNDO -> editor.onTextContextMenuItem(android.R.id.undo)
            REDO -> editor.onTextContextMenuItem(android.R.id.redo)
            else -> editor.wikiLink()
        }
    }

    companion object {
        /** In the order of the list of commands, which is the same on every system. */
        val listed = listOf(BOLD, ITALIC, STRIKE, CODE, TEXT, HEADING1, HEADING2, HEADING3, NUMBER, BULLET, TASK,
            QUOTE, BLOCK, TABLE, RULE, WEB_LINK, LINK)
    }
}

@Composable
private fun EditorToolbar(editor: NativeEditor, pickers: Pickers) {
    Row(Modifier.horizontalScroll(rememberScrollState())) {
        for (tool in EditorTool.entries) {
            if (tool == EditorTool.INDENT) AttachButton(pickers)
            // The button grows with large letters instead of cutting them.
            TextButton(onClick = { tool.use(editor) }, shape = CircleShape,
                colors = ButtonDefaults.textButtonColors(contentColor = LocalContentColor.current),
                contentPadding = PaddingValues(horizontal = 6.dp),
                modifier = Modifier.sizeIn(minWidth = 48.dp, minHeight = 48.dp).semantics { contentDescription = tr(tool.label) }) {
                Text(tool.glyph, maxLines = 1, softWrap = false,
                    fontWeight = if (tool == EditorTool.BOLD || tool.glyph[0] == 'H') FontWeight.Bold else FontWeight.Medium,
                    fontStyle = if (tool == EditorTool.ITALIC) FontStyle.Italic else FontStyle.Normal,
                    textDecoration = if (tool == EditorTool.STRIKE) TextDecoration.LineThrough else null,
                    fontSize = when (tool) {
                        EditorTool.UNDO, EditorTool.REDO, EditorTool.TASK, EditorTool.QUOTE, EditorTool.TABLE -> 24.sp
                        EditorTool.LINK, EditorTool.CODE, EditorTool.BULLET, EditorTool.BLOCK, EditorTool.WEB_LINK -> 15.sp
                        else -> 18.sp
                    })
            }
        }
    }
}

/** The way to all commands. A number tells that suggested changes wait there. */
@Composable
private fun CommandsButton(waiting: Int, open: () -> Unit) {
    IconButton(open) {
        if (waiting == 0) Icon(Icons.Default.MoreVert, tr("Commands"))
        else BadgedBox(badge = {
            Badge(containerColor = MaterialTheme.colorScheme.primary, contentColor = MaterialTheme.colorScheme.onPrimary) {
                Text(waiting.toString(), Modifier.clearAndSetSemantics { contentDescription = tr("Suggested changes: {0}", waiting) })
            }
        }) { Icon(Icons.Default.MoreVert, tr("Commands")) }
    }
}

@OptIn(ExperimentalMaterial3Api::class, ExperimentalLayoutApi::class)
@Composable
private fun Workspace(d: Desk, editor: NativeEditor, store: PlayStore) {
    val color = MaterialTheme.colorScheme
    val face = editorTypeface(d.preferences.font)
    val code = editorTypeface(d.preferences.codeFont, code = true)
    val list = rememberLazyListState()
    val sidebarList = rememberLazyListState()
    val prefs = d.preferences
    val embeds = readingEmbeds(d)
    val pictures = readingPictures(d)
    PdfReady(d)
    Writing(editor)
    fun checked(run: () -> Unit) {
        editor.settle()
        editor.snapshot()
        if (!d.busy) run()
    }
    fun panel(p: Panel) = checked { d.panel = p }
    // A sheet has a window of its own and takes this key itself.
    BackHandler(d.panel != Panel.CLOSED || d.findOpen || d.canGoBack) {
        checked { if (d.panel == Panel.CLOSED && d.findOpen) d.findOpen = false else d.back() }
    }
    val pickers = rememberPickers(d)
    LaunchedEffect(d.ready, d.busy, d.attaching, d.picked) {
        if (d.ready && !d.busy) d.attachPicked { editor.insertLinks(it) }
    }
    val rescue = rememberLauncherForActivityResult(ActivityResultContracts.CreateDocument("text/markdown")) {
        if (it != null) d.rescue(it)
    }
    LaunchedEffect(d.rescuing) {
        if (d.rescuing) rescue.launch(d.note.path.substringAfterLast('/'))
        d.rescuing = false
    }
    val width = LocalConfiguration.current.screenWidthDp
    val wide = isWide(width, LocalConfiguration.current.screenHeightDp)
    SideEffect { d.wide = wide }
    val focused = wide && d.focused
    Column(Modifier.fillMaxSize().safeDrawingPadding().imePadding()) {
        Box(Modifier.weight(1f)) {
            val bothPanes = width >= 1000
            val outline = wide && prefs.outline && !focused
            val sidebar = wide && prefs.sidebar && !focused && (bothPanes || !outline)
            SideEffect { d.sidebarShown = sidebar }
            LaunchedEffect(wide, sidebar, d.restoreList) {
                val restore = d.restoreList
                if (restore != null && !restore.sheet && (!wide || !sidebar)) {
                    d.restoreList = restore.copy(sheet = true)
                    d.panel = Panel.NOTES
                }
            }
            Row(Modifier.fillMaxSize()) {
                if (sidebar) {
                    SidebarTheme(d.strong) {
                        Surface(Modifier.width(300.dp).fillMaxHeight()) {
                            Column(Modifier.padding(14.dp)) {
                                Notes(d, sidebarList, false, editor) { path, from -> checked { d.go(path, from) } }
                            }
                        }
                    }
                }
                Column(Modifier.weight(1f)) {
                    Row(Modifier.fillMaxWidth().padding(horizontal = 8.dp), verticalAlignment = Alignment.CenterVertically) {
                        Action(if (wide) tr("Sidebar") else tr("Notes"), Icons.Default.Menu) {
                            if (wide) {
                                if (!sidebar && !bothPanes) prefs.showOutline(false)
                                prefs.showSidebar(!sidebar)
                                d.focused = false
                            } else checked { d.showNotes(search = false) }
                        }
                        Column(Modifier.weight(1f).clickable(onClickLabel = tr("Rename")) {
                            checked { perform(d, editor, Shortcut.RENAME) }
                        }.heightIn(min = 48.dp), verticalArrangement = Arrangement.Center) {
                            // The first line names the note when it is finished.
                            val unnamed = d.note.version.isEmpty()
                            Text(if (unnamed) tr("New note") else d.note.path.substringAfterLast('/').dropLast(3),
                                fontWeight = FontWeight.SemiBold, maxLines = 1, overflow = TextOverflow.Ellipsis)
                            if (!unnamed || d.dirty) Text(tr(noteState(d, wide)), style = MaterialTheme.typography.labelSmall,
                                color = color.primary, maxLines = 1, overflow = TextOverflow.Ellipsis)
                        }
                        if (wide && (d.linked || d.external)) TextButton(onClick = { panel(Panel.SYNC) }) {
                            Text(tr(d.connection), style = MaterialTheme.typography.labelMedium,
                                maxLines = 1, overflow = TextOverflow.Ellipsis, modifier = Modifier.widthIn(max = 120.dp))
                        }
                        ViewSwitch(d) { mode -> checked { if (mode == null) d.toggleReading() else d.mode = mode } }
                        if (wide) IconToggleButton(focused, { d.focused = it }) {
                            Icon(painterResource(R.drawable.focus), tr("Focus mode"))
                        }
                        if (!wide && d.tabs.isNotEmpty()) {
                            IconButton({ panel(Panel.TABS) }) {
                                Box(Modifier.border(1.5.dp, color.onSurfaceVariant, RoundedCornerShape(6.dp))
                                    .sizeIn(minWidth = 24.dp, minHeight = 24.dp).padding(horizontal = 4.dp)
                                    .semantics { contentDescription = tr("All open tabs") }, contentAlignment = Alignment.Center) {
                                    Text(d.tabCount.toString(), style = MaterialTheme.typography.labelMedium)
                                }
                            }
                        }
                        CommandsButton(d.waitingChanges) { checked { d.showCommands() } }
                    }
                    if (wide && !focused && d.tabCount > 1) Tabs(d, vertical = false)
                    HorizontalDivider(color = color.outlineVariant.copy(alpha = .45f))
                    if (d.findOpen) FindBar(d, editor)
                    val column = if (prefs.limitWidth) Modifier.widthIn(max = 720.dp).fillMaxSize() else Modifier.fillMaxSize()
                    val show: (NativeEditor) -> Unit = {
                        it.update(color.onSurface.toArgb(), color.primary.toArgb(), face, code, embeds, pictures,
                            color.onSurfaceVariant.toArgb())
                    }
                    Box(Modifier.weight(1f)) {
                        Row(Modifier.fillMaxSize()) {
                            Box(Modifier.weight(1f), contentAlignment = Alignment.TopCenter) {
                                Box(column) {
                                    AndroidView(factory = { editor }, modifier = Modifier.fillMaxSize(), update = show)
                                    // A hardware keyboard keeps the on-screen keyboard hidden.
                                    val keys = hasKeyboard()
                                    if (d.canComplete && (WindowInsets.isImeVisible || keys)) LinkSuggestions(d, editor)
                                }
                            }
                            if (d.mode == Mode.SPLIT) {
                                VerticalDivider(color = color.outlineVariant)
                                Box(Modifier.weight(1f), contentAlignment = Alignment.TopCenter) {
                                    Box(column) { ReadingBeside(d, editor, show) }
                                }
                            }
                        }
                        if (d.panel == Panel.CLOSED) PassingNotices(d, editor)
                    }
                    if (wide && d.agent.shown && !focused) {
                        HorizontalDivider(color = color.outlineVariant)
                        // Its share of the height is that of the other clients. The larger one leaves a few lines of the text.
                        Surface(Modifier.weight(if (d.agent.expanded) 5f else .72f), color = color.surfaceContainer) {
                            Column(Modifier.padding(horizontal = 14.dp, vertical = 4.dp)) {
                                AgentPanel(d, docked = true) { d.agent.shown = false; editor.requestFocus() }
                            }
                        }
                    }
                }
                if (outline) {
                    Column(Modifier.width(252.dp).fillMaxHeight().background(color.surfaceContainer).padding(12.dp)) {
                        Outline(d, ::checked) { prefs.showOutline(false) }
                    }
                }
            }
        }
        if (d.emptyVault && d.note.version.isEmpty() && !d.dirty && d.panel == Panel.CLOSED && !(wide && prefs.sidebar) &&
            !WindowInsets.isImeVisible) EmptyVault(d, Modifier.padding(horizontal = 20.dp))
        // A sheet covers this place and shows them itself.
        if (d.panel == Panel.CLOSED) Problems(d)
        if (!focused || WindowInsets.isImeVisible) Surface(color = color.surfaceContainer) {
            Row(Modifier.fillMaxWidth().padding(horizontal = 10.dp), verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.SpaceBetween) {
                if (WindowInsets.isImeVisible && editor.inText && !d.findOpen && !d.agent.typing && d.mode != Mode.READ && d.panel == Panel.CLOSED) {
                    if (prefs.toolbar) EditorToolbar(editor, pickers)
                } else if (!WindowInsets.isImeVisible) {
                    Action(tr("Back"), Icons.AutoMirrored.Filled.ArrowBack) {
                        checked { if (d.canGoBack) d.back() else d.showNotes(search = false) }
                    }
                    if (d.canGoForward) Action(tr("Forward"), Icons.AutoMirrored.Filled.ArrowForward) {
                        checked { d.forward() }
                    }
                    Action(tr("Search"), Icons.Default.Search) { checked { d.showNotes(search = true) } }
                    FilledIconButton(onClick = { checked { d.go() } }, modifier = Modifier.padding(4.dp),
                        colors = IconButtonDefaults.filledIconButtonColors(containerColor = CreateFill, contentColor = CreateInk)) {
                        Icon(Icons.Default.Add, tr("New note"))
                    }
                    Action(tr("Outline and links"), Icons.AutoMirrored.Filled.List) {
                        if (wide) prefs.showOutline(!prefs.outline) else panel(Panel.OUTLINE)
                    }
                    if (wide) TextButton({ if (d.agent.shown) { d.agent.shown = false; editor.requestFocus() } else d.showAgent() },
                        Modifier.semantics { contentDescription = tr("AI panel") }) { Text(tr("AI"), fontWeight = FontWeight.SemiBold) }
                    Action(tr("Settings"), Icons.Default.Settings) { panel(Panel.SETTINGS) }
                }
            }
        }
    }
    d.asking?.let { (entry, action) -> FileDialog(d, entry, action) { d.asking = null } }
    FolderProgress(d)
    d.missingLink?.let { path ->
        AlertDialog(onDismissRequest = { d.settleMissingLink(false) },
            title = { Text(tr("Create “{0}”?", noteName(path))) },
            confirmButton = { TextButton({ d.settleMissingLink(true) }, Modifier.takesEnter(), enabled = !d.busy) { Text(tr("Create")) } },
            dismissButton = { TextButton({ d.settleMissingLink(false) }) { Text(tr("Cancel")) } })
    }
    if (d.panel == Panel.APP) HtmlApp(d)
    else if (d.panel == Panel.GRAPH) GraphPanel(d)
    else if (d.panel != Panel.CLOSED) {
        ModalBottomSheet(onDismissRequest = d::closePanel,
            sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true),
            containerColor = color.surface) {
            // Back goes one step up from a page, and only from the first one to the text.
            val steps = d.trail.isNotEmpty()
            BackHandler(steps) { d.leavePanel() }
            val pages = rememberSaveableStateHolder()
            LaunchedEffect(d.panel, d.trail) {
                for (page in Panel.entries) if (page != d.panel && page !in d.trail) pages.removeState(page.name)
            }
            CompositionLocalProvider(LocalStepBack provides (if (steps) d::leavePanel else null)) { Box(Modifier.fillMaxWidth()
                .fillMaxHeight(.87f).imePadding().padding(horizontal = 20.dp)) {
                Column(Modifier.fillMaxSize()) {
                    Problems(d)
                    if (d.panel == Panel.NOTES) Notes(d, list, true, editor) { path, from -> d.go(path, from) }
                    else if (d.panel == Panel.OPEN) OpenNote(d)
                    else if (d.panel == Panel.TABS) Tabs(d, vertical = true)
                    else if (d.panel == Panel.TAGS) Tags(d)
                    else if (d.panel == Panel.PROPERTIES) PropertiesPanel(d, editor)
                    else if (d.panel == Panel.COMMANDS) Commands(d, editor, pickers)
                    else if (d.panel == Panel.BOOKMARKS || d.panel == Panel.TEMPLATES) NotePicker(d, editor)
                    else if (d.panel == Panel.AGENT) AgentPanel(d, docked = false, d::closePanel)
                    else if (d.panel == Panel.SYNC_HISTORY) SyncHistory(d)
                    else if (d.panel == Panel.MISSING) MissingNotes(d)
                    else if (d.panel == Panel.SYNC_REVIEW) SyncReview(d)
                    else if (d.panel == Panel.COMMAND_LIST) CommandListPanel(d)
                    else if (d.panel == Panel.REVIEW) ProposalReview(d)
                    else if (d.panel == Panel.RECOVERY) History(d)
                    else if (d.panel == Panel.SHORTCUTS) Shortcuts(d)
                    else if (d.panel == Panel.LICENCES) Licences(d)
                    else if (d.panel == Panel.OUTLINE) Outline(d, ::checked, d::closePanel)
                    // Each panel starts at its top. One that led to another is found again as it was left.
                    else pages.SaveableStateProvider(d.panel.name) { Column(Modifier.verticalScroll(rememberScrollState()).padding(bottom = 40.dp),
                        verticalArrangement = Arrangement.spacedBy(8.dp)) {
                        when (d.panel) {
                            Panel.VAULT -> Vault(d, store)
                            Panel.SETTINGS -> Settings(d, store, face, code)
                            Panel.SYNC -> Sync(d, store)
                            Panel.AI -> AiSettings(d)
                            Panel.AD -> Ads(d, store)
                            Panel.ABOUT -> About(d)
                            Panel.PREVIEW -> {
                                PanelTitle(BundledCommand.MARKDOWN_LIST.title, d::closePanel)
                                val p = d.proposal
                                if (p != null) Changes(d, p.getString("before"), p.getString("after"))
                                Row {
                                    Button({ d.review(true) }) { Text(tr("Apply changes")) }
                                    TextButton({ d.review(false) }) { Text(tr("Reject")) }
                                }
                            }
                            Panel.CONFLICT -> Conflicts(d)
                            Panel.ATTACHMENT -> AttachmentPreview(d)
                            Panel.SOURCES -> Sources(d) { path, open -> Item(path, run = open) }
                            else -> Unit
                        }
                        if (d.busy) LinearProgressIndicator(Modifier.fillMaxWidth())
                    } }
                }
                PassingNotices(d)
            } }
        }
    }
}

/** The headings scroll in a place of their own, so that the links below them can always be seen. */
@Composable
private fun ColumnScope.Outline(d: Desk, checked: (() -> Unit) -> Unit, close: () -> Unit) {
    PanelTitle(tr("Outline"), close)
    WordCount(d)
    val outline = d.structure.outline
    val here = d.section
    if (outline.isEmpty()) Hint(tr("Headings of the note appear here."))
    else {
        val list = rememberLazyListState()
        LaunchedEffect(here, outline.size) {
            // The list knows its rows only after it was laid out with them.
            withFrameNanos { }
            if (here in outline.indices) list.show(here)
        }
        LazyColumn(Modifier.fillMaxWidth().heightIn(max = (LocalConfiguration.current.screenHeightDp * .4f).dp), state = list) {
            itemsIndexed(outline) { at, heading ->
                val shown = at == here
                val color = MaterialTheme.colorScheme
                Text(heading.plain, Modifier.fillMaxWidth()
                    .background(if (shown) color.primaryContainer else Color.Transparent, MaterialTheme.shapes.small)
                    .clickable { checked { d.visit(at) } }.semantics { selected = shown }
                    .padding(horizontal = 8.dp, vertical = 13.dp), fontSize = 16.sp,
                    fontWeight = if (shown) FontWeight.SemiBold else FontWeight.Medium,
                    color = if (shown) color.primary else LocalContentColor.current)
            }
        }
    }
    Column(Modifier.weight(1f).fillMaxWidth().verticalScroll(rememberScrollState()).padding(bottom = 40.dp)) {
        if (d.choices.isNotEmpty()) {
            Header(tr("Choose link destination"))
            d.choices.map { Entry(it) }.forEach { note -> Item(note.title, note.parent) { checked { d.chooseLink(note.path) } } }
        }
        Header(tr("Links"))
        if (d.structure.links.isEmpty() && d.structure.web.isEmpty()) Hint(tr("Links of the note appear here."))
        d.structure.links.forEach { link -> Item(linkName(link)) { checked { d.resolve(link) } } }
        d.structure.web.map { it.target }.distinct().forEach { address -> Item(address) { d.openWeb(address) } }
        Backlinks(d, checked)
        UnlinkedMentions(d, checked)
        Item(tr("Tags")) { checked { d.showIndex(Panel.TAGS) } }
        Item(tr("Graph")) { checked { d.showIndex(Panel.GRAPH) } }
        if (d.busy) LinearProgressIndicator(Modifier.fillMaxWidth())
    }
}

/** The size of the selection, or of the whole note. It is counted only where it is shown, and after a pause. */
@Composable
private fun WordCount(d: Desk) {
    val source = d.source
    val from = minOf(d.cursor, d.cursorEnd).coerceIn(0, source.length)
    val to = maxOf(d.cursor, d.cursorEnd).coerceIn(0, source.length)
    var count by remember { mutableStateOf<Pair<Int, Int>?>(null) }
    LaunchedEffect(source, from, to) {
        if (count != null) delay(400)
        count = withContext(Dispatchers.Default) { countText(if (from == to) source else source.substring(from, to)) }
    }
    val (words, characters) = count ?: return
    Text(if (from == to) tr("Words: {0} · Characters: {1}", words, characters)
        else tr("Selection · Words: {0} · Characters: {1}", words, characters),
        color = MaterialTheme.colorScheme.onSurfaceVariant, style = MaterialTheme.typography.bodySmall)
}

@Composable internal fun Header(title: String) {
    Text(title, style = MaterialTheme.typography.titleLarge, fontWeight = FontWeight.SemiBold,
        modifier = Modifier.padding(vertical = 8.dp).semantics { heading() })
}
/** Says what belongs in a list that is empty. */
@Composable internal fun Hint(text: String) {
    Text(text, Modifier.padding(vertical = 8.dp), color = MaterialTheme.colorScheme.onSurfaceVariant)
}
/** Says in the middle of its space that there is nothing, or what belongs there. */
@Composable internal fun EmptyPlace(text: String, modifier: Modifier = Modifier.fillMaxWidth()) {
    Box(modifier.padding(24.dp), contentAlignment = Alignment.Center) {
        Text(text, textAlign = TextAlign.Center, color = MaterialTheme.colorScheme.onSurfaceVariant)
    }
}
@Composable internal fun Item(title: String, subtitle: String? = null, run: () -> Unit) {
    Column(Modifier.fillMaxWidth().clickable(onClick = run).padding(vertical = 13.dp)) {
        Text(title, fontSize = 16.sp, fontWeight = FontWeight.Medium)
        if (!subtitle.isNullOrBlank()) Text(subtitle, maxLines = 2, overflow = TextOverflow.Ellipsis,
            color = MaterialTheme.colorScheme.onSurfaceVariant, style = MaterialTheme.typography.bodySmall)
    }
}
/** [detail] says a number or a state at the end of the line, and [keys] what a keyboard does instead. A search looks at the
 *  [words] as well, and puts what is for a [table] after everything else. */
private class PaletteAction(val label: String, val enabled: Boolean, val detail: String, val keys: String, val table: Boolean,
                            val words: String, val run: () -> Unit)

@Composable private fun ColumnScope.Commands(d: Desk, editor: NativeEditor, pickers: Pickers) {
    val context = LocalContext.current
    var query by rememberSaveable { mutableStateOf("") }
    var action by remember { mutableStateOf<FileAction?>(null) }
    var naming by remember { mutableStateOf(false) }
    val openFolder = folderOpener(d)
    val export = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocumentTree()) {
        if (it != null) { d.closePanel(); d.export(it) }
    }
    val hints: Map<String, Chord?> = if (hasKeyboard()) Shortcut.entries.associate { tr(it.label) to d.preferences.keys.of(it).firstOrNull() }
        else emptyMap()
    val all = mutableListOf<PaletteAction>()
    fun command(label: String, enabled: Boolean = true, detail: String = "", keys: String = label, table: Boolean = false, words: String = "", run: () -> Unit) {
        all.add(PaletteAction(label, enabled && !d.busy, detail, hints[keys]?.toString().orEmpty(), table, words, run))
    }
    fun keyed(shortcut: Shortcut) { command(tr(shortcut.label)) { d.closePanel(); perform(d, editor, shortcut) } }
    fun write(tool: EditorTool) { command(tr(tool.label), words = if (tool.words.isEmpty()) "" else tr(tool.words)) { d.closePanel(); tool.use(editor) } }
    val path = d.note.path
    val saved = d.note.version.isNotEmpty()
    val writes = d.mode != Mode.READ
    val waiting = d.waitingChanges
    fun changes() = command(tr("Suggested changes"), detail = if (waiting > 0) waiting.toString() else "") { d.openReview(false) }
    val attention = d.connection in NEEDS_PERSON
    fun sync() = command(tr("Sync and conflicts"), detail = tr(d.connection)) { d.panel = Panel.SYNC }
    // What waits for the person comes first. The rest has the same order on every system.
    if (waiting > 0) changes()
    if (attention) sync()

    command(tr("New note")) { d.go() }
    command(tr("New tab")) { d.go() }
    command(tr("New folder")) { action = FileAction.FOLDER }
    command(tr("Open note")) { d.panel = Panel.OPEN }
    command(tr("Search notes")) { d.showNotes(true, d.selectedQuery()) }
    command(tr("Open today’s note")) { d.openDailyNote() }
    command(tr("Bookmarks")) { d.panel = Panel.BOOKMARKS }
    if (saved) command(d.bookmarkAction(path)) { d.toggleBookmark(path) }
    if (writes) command(tr("Insert template…")) { d.showTemplates() }
    command(tr("Properties")) { d.panel = Panel.PROPERTIES }
    command(tr("Tags")) { d.showIndex(Panel.TAGS) }
    command(tr("Graph")) { d.showIndex(Panel.GRAPH) }
    if (saved) command(tr("Unlinked mentions")) { d.showMentions() }

    keyed(Shortcut.FIND)
    if (writes) keyed(Shortcut.REPLACE)
    keyed(Shortcut.NEXT_MATCH)
    keyed(Shortcut.PREVIOUS_MATCH)

    if (writes) {
        EditorTool.listed.forEach(::write)
        // Outside of a table they only show in a search.
        val inTable = editor.inTable
        if (inTable || query.isNotBlank()) for (edit in TableEdit.entries) command(tr(edit.label), inTable, table = true) {
            d.closePanel()
            editor.changeTable(edit)
        }
        command(tr("Attach file…")) { d.closePanel(); pickers.file() }
        command(tr("Add photo…")) { d.closePanel(); pickers.picture() }
        pickers.photo?.let { command(tr("Take a photo…")) { d.closePanel(); it() } }
        command(if (editor.onLink) tr("Open link") else tr("Toggle task"), keys = tr("Toggle task")) { d.closePanel(); editor.activate() }
        // Without the keyboard on the screen, the buttons above it are gone as well.
        write(EditorTool.UNDO)
        write(EditorTool.REDO)
        if (!d.preferences.toolbar) { write(EditorTool.INDENT); write(EditorTool.OUTDENT) }
    }

    keyed(Shortcut.SAVE)
    command(tr("Rename…")) { action = FileAction.RENAME }
    if (saved) {
        command(tr("Move to…")) { action = FileAction.MOVE }
        command(tr("Duplicate")) { d.duplicate(path) }
        command(tr("Copy link")) { context.copyText(noteName(path), linkTo(path)); d.closePanel() }
        command(tr("Copy path")) { context.copyText(path, path); d.closePanel() }
    }
    if (d.source.isNotBlank()) command(tr("Share text…")) { d.shareText() }
    if (saved) command(tr("Share file…")) { d.shareFile() }
    command(tr("Export as PDF…"), d.source.isNotBlank() && !d.makingPdf) { d.closePanel(); d.exportPdf() }
    if (saved) command(tr("Delete…")) { action = FileAction.DELETE }

    if (d.tabs.any { it != path }) {
        keyed(Shortcut.NEXT_TAB)
        keyed(Shortcut.PREVIOUS_TAB)
    }
    val place = d.tabs.indexOf(path)
    if (d.canMoveTab(path, place - 1)) keyed(Shortcut.TAB_LEFT)
    if (d.canMoveTab(path, place + 1)) keyed(Shortcut.TAB_RIGHT)
    if (place >= 0) {
        command(if (path in d.pinned) tr("Unpin tab") else tr("Pin tab")) { d.pinTab(path); d.closePanel() }
        if (d.tabs.any { it != path && it !in d.pinned }) command(tr("Close other tabs")) {
            d.closeOtherTabs(path)
            d.closePanel()
        }
    }
    if (d.tabs.isNotEmpty()) command(tr("All open tabs")) { d.panel = Panel.TABS }
    if (saved || d.unnamedTab) command(tr("Close tab")) { d.closeTab() }
    if (d.canReopen) command(tr("Reopen closed tab")) { d.reopenTab() }

    if (d.canGoBack) keyed(Shortcut.BACK)
    if (d.canGoForward) keyed(Shortcut.FORWARD)
    for (mode in d.modes) command(mode.title) { d.mode = mode; d.closePanel() }
    keyed(Shortcut.READING)
    if (d.wide) {
        keyed(Shortcut.FOCUS)
        keyed(Shortcut.SIDEBAR)
    }
    keyed(Shortcut.OUTLINE)
    if (d.folderPaths.any { it !in d.collapsedFolders }) command(tr("Collapse all")) { d.collapseAll(true); d.showFolders() }
    if (d.collapsedFolders.isNotEmpty()) command(tr("Expand all")) { d.collapseAll(false); d.showFolders() }
    keyed(Shortcut.LARGER)
    keyed(Shortcut.SMALLER)
    keyed(Shortcut.DEFAULT_SIZE)

    command(tr("Switch vault…")) { d.panel = Panel.VAULT }
    command(tr("Open folder…"), run = openFolder)
    command(tr("New vault…")) { naming = true }
    command(tr("Export vault…"), d.exported == null) { export.launch(null) }
    command(tr("HTML apps and source")) { d.listSources() }
    if (!attention) sync()
    if (d.hasSyncHistory) command(tr("Sync history")) { d.panel = Panel.SYNC_HISTORY }
    command(tr("Drafts and history")) { d.recoveries() }
    command(tr("Restore deleted notes")) { d.panel = Panel.MISSING }
    if (waiting == 0) changes()
    command(tr("Approval history")) { d.openReview(true) }
    if (d.lastApproved != null) command(tr("Undo last change")) { d.undoCommand() }
    val (start, end) = remember(d.display) { minOf(d.cursor, d.cursorEnd) to maxOf(d.cursor, d.cursorEnd) }
    if (start in 0 until end && end <= d.source.length) for (item in BundledCommand.entries) {
        val canRun = !editor.composing && !d.dirty && (writes || item == BundledCommand.TASK_LIST)
        command(item.title, canRun) { d.command(item, start, end) }
    }
    // After "Move to…" of the note, which more people look for with the same word.
    if (writes) {
        keyed(Shortcut.LINE_UP)
        keyed(Shortcut.LINE_DOWN)
    }

    keyed(Shortcut.AGENT)
    command(tr("AI settings")) { d.panel = Panel.AI }
    command(tr("Settings")) { d.panel = Panel.SETTINGS }
    command(tr("Keyboard shortcuts")) { d.panel = Panel.SHORTCUTS }
    command(tr("Manual")) { d.openManual() }
    command(tr("About Sanukite")) { d.panel = Panel.ABOUT }
    val commands = all.namedLike(query, last = { it.table }) { it.label + "\n" + it.words }
    val focus = remember { FocusRequester() }
    val keyboard = remember { d.focusCommands }
    LaunchedEffect(Unit) {
        if (keyboard) focus.requestFocus()
        d.focusCommands = false
    }
    val list = rememberLazyListState()
    val available = commands.indices.filter { commands[it].enabled }
    var active by remember(query) { mutableIntStateOf(0) }
    val index = available.getOrNull(active) ?: available.firstOrNull()
    LaunchedEffect(index, query) {
        if (index != null) list.show(index)
    }
    PanelTitle(tr("Commands"), d::closePanel)
    ResultField(tr("Search commands"), query, { query = it }, focus,
        step = { if (available.isNotEmpty()) active = (active + it).mod(available.size) },
        submit = { if (index != null) commands[index].run() }, escape = d::closePanel,
        chosen = if (index != null && (keyboard || query.isNotBlank())) commands[index].label else "") {
        if (query.isNotEmpty()) Action(tr("Clear search"), Icons.Default.Close) { query = "" }
    }
    if (query.isBlank()) {
        SingleChoiceSegmentedButtonRow(Modifier.fillMaxWidth()) {
            d.modes.forEachIndexed { i, mode ->
                SegmentedButton(selected = d.mode == mode, shape = SegmentedButtonDefaults.itemShape(i, d.modes.size),
                    onClick = { d.mode = mode; d.closePanel() }, modifier = Modifier.heightIn(min = 52.dp)) {
                    // The longest name takes two lines on a phone.
                    Text(mode.title, style = MaterialTheme.typography.labelMedium, textAlign = TextAlign.Center, maxLines = 2)
                }
            }
        }
    }
    if (d.busy) LinearProgressIndicator(Modifier.fillMaxWidth())
    if (commands.isEmpty()) EmptyPlace(tr("No results"), Modifier.weight(1f).fillMaxWidth())
    else LazyColumn(Modifier.weight(1f), state = list) {
        itemsIndexed(commands) { i, item ->
            val highlight = index == i && (keyboard || query.isNotBlank())
            val colour = when {
                !item.enabled -> LocalContentColor.current.copy(alpha = .38f)
                item.label == tr("Delete…") -> MaterialTheme.colorScheme.error
                highlight -> MaterialTheme.colorScheme.onPrimaryContainer
                else -> LocalContentColor.current
            }
            Row(Modifier.fillMaxWidth()
                .background(if (highlight) MaterialTheme.colorScheme.primaryContainer else Color.Transparent,
                    MaterialTheme.shapes.small)
                .clickable(enabled = item.enabled, onClick = item.run).padding(horizontal = 8.dp, vertical = 14.dp),
                horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                Text(item.label, Modifier.weight(1f), color = colour)
                if (item.detail.isNotEmpty()) Text(item.detail, color = colour, fontWeight = FontWeight.SemiBold)
                if (item.keys.isNotEmpty()) Text(item.keys, color = colour, style = MaterialTheme.typography.bodyMedium)
            }
        }
    }
    action?.let {
        val target = if (it == FileAction.FOLDER) Entry("", folder = true) else Entry(d.note.path)
        FileDialog(d, target, it) { action = null }
    }
    if (naming) NewVault(d) { naming = false }
}

@Composable private fun ColumnScope.CommandListPanel(d: Desk) {
    val result = d.commandList ?: return
    PanelTitle(BundledCommand.TASK_LIST.title, d::closePanel)
    Text(noteName(result.source) + " · " + result.items.size, style = MaterialTheme.typography.bodySmall,
        color = MaterialTheme.colorScheme.onSurfaceVariant)
    LazyColumn(Modifier.fillMaxWidth().weight(1f)) {
        if (result.items.isEmpty()) item {
            EmptyPlace(tr("No open tasks in selection"), Modifier.fillParentMaxSize())
        }
        items(result.items) { row ->
            SelectionContainer {
                Column(Modifier.fillMaxWidth().padding(vertical = 12.dp)) {
                    Text(row.title, style = MaterialTheme.typography.bodyLarge)
                    if (!row.description.isNullOrBlank()) Text(row.description,
                        style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                }
            }
            HorizontalDivider()
        }
    }
}

@Composable internal fun Sponsor() {
    val context = LocalContext.current
    val contact = BuildConfig.SPONSOR_REPORT
    if (BuildConfig.SPONSOR.isBlank() || contact.isBlank()) return
    Surface(color = MaterialTheme.colorScheme.surfaceContainer, shape = RoundedCornerShape(14.dp)) {
        Column(Modifier.padding(16.dp)) {
            Text(tr("Ad · {0}", BuildConfig.SPONSOR), fontWeight = FontWeight.Bold)
            TextButton({
                val report = Intent(Intent.ACTION_SENDTO, Uri.parse("mailto:$contact"))
                runCatching { context.startActivity(report) }
            }) { Text(tr("Report ad · {0}", contact)) }
        }
    }
}
@Composable private fun Ads(d: Desk, store: PlayStore) {
    PanelTitle(tr("Ads"), d::closePanel)
    Text(tr("One-time purchase. Restore with the same Google Play account. Does not transfer to iOS."))
    if (store.removed) Text(tr("Purchased"))
    else if (store.enabled) Button({ store.purchase() }, enabled = store.confirmed && store.price.isNotBlank()) {
        Text(tr("Remove ads · {0}", store.price))
    }
    if (store.enabled) TextButton({ store.restore() }) { Text(tr("Restore purchases")) }
    Text(store.message)
}
@Composable private fun Sync(d: Desk, store: PlayStore) {
    var invite by remember { mutableStateOf("") }
    var pin by remember(invite) { mutableStateOf("") }
    val context = LocalContext.current
    PanelTitle(tr("Sync destination"), d::closePanel)
    Text(d.title() + " · " + tr(d.connection))
    if (d.linked && d.syncFailure.isNotEmpty()) Text(d.syncFailure)
    if (d.external) {
        Text(tr("When another app moves or deletes a file of this folder, this app keeps its copy. Compare entire folder lists it under Needs attention."),
            style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
        val reconnect = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocumentTree()) {
            if (it != null) d.scanFolder(it)
        }
        if (d.scanningFolder) {
            LinearProgressIndicator(Modifier.fillMaxWidth())
            TextButton({ d.stopScan() }) { Text(tr("Stop comparison")) }
        } else {
            if (d.connection != "Reconnect folder") {
                Button({ d.scanFolder() }, enabled = !d.busy) { Text(tr("Compare entire folder")) }
                TextButton({ d.sync() }, enabled = !d.busy && !d.dirty && d.note.version.isNotEmpty()) {
                    Text(tr("Compare current note"))
                }
            }
            TextButton({ reconnect.launch(null) }, enabled = !d.busy) { Text(tr("Reconnect folder")) }
        }
        if (d.folderIssues.isNotEmpty() && d.connection != "Reconnect folder") {
            var restoring by remember(d.vaultName, d.folderIssues) { mutableStateOf<FolderIssue?>(null) }
            var page by remember(d.folderIssues) { mutableIntStateOf(0) }
            val pageSize = 20
            Header(tr("Needs attention ({0})", d.folderIssues.size))
            if (d.folderIssues.size > pageSize) Row {
                TextButton({ page-- }, enabled = page > 0) { Text(tr("Previous")) }
                TextButton({ page++ }, enabled = (page + 1) * pageSize < d.folderIssues.size) { Text(tr("Next")) }
            }
            d.folderIssues.drop(page * pageSize).take(pageSize).forEach { issue ->
                Text(noteName(issue.path), fontWeight = FontWeight.Medium)
                if (issue.conflict) {
                    Text(tr("The local copy will be renamed. The external file will keep its name."))
                    TextButton({ d.keepBoth(issue.path) }, enabled = !d.scanningFolder && !d.busy) { Text(tr("Keep both")) }
                } else if (issue.missing != null) {
                    TextButton({ restoring = issue }, enabled = !d.scanningFolder && !d.busy) {
                        Text(if (issue.missing.external) tr("Restore to external folder") else tr("Restore on this device"))
                    }
                } else Text(issue.reason ?: tr("Check the destination and finish editing before comparing again."))
            }
            restoring?.let { issue ->
                AlertDialog(onDismissRequest = { restoring = null },
                    title = { Text(if (issue.missing?.external == true)
                        tr("Restore “{0}” in the external folder?", noteName(issue.path))
                    else tr("Restore “{0}” on this device?", noteName(issue.path))) },
                    confirmButton = { TextButton({
                        restoring = null
                        d.restoreFolderFile(issue)
                    }, enabled = !d.busy && !d.scanningFolder) { Text(tr("Restore")) } },
                    dismissButton = { TextButton({ restoring = null }) { Text(tr("Cancel")) } })
            }
        }
        var leaving by remember(d.vaultName) { mutableStateOf(false) }
        TextButton({ leaving = true }, enabled = !d.scanningFolder && !d.busy) { Text(tr("Disconnect and keep local copy")) }
        if (leaving) AlertDialog(onDismissRequest = { leaving = false },
            title = { Text(tr("Disconnect this folder?")) },
            text = { Text(tr("The notes stay in this app and in the folder. Later changes in one place no longer reach the other.")) },
            confirmButton = { TextButton({ leaving = false; d.detachTree() }, enabled = !d.busy) { Text(tr("Disconnect")) } },
            dismissButton = { TextButton({ leaving = false }) { Text(tr("Cancel")) } })
        return
    }
    if (d.linked) SyncSummary(d)
    if (!d.linked || d.provider == "official") OfficialPlan(d, store)
    if (!d.linked) {
        Providers(d)
        Header("Sanukite Server")
        var origin by remember(invite) { mutableStateOf<String?>(null) }
        LaunchedEffect(invite) {
            if (invite.isNotBlank()) origin = d.inviteOrigin(invite)
        }
        Text(tr("Server administrators may be able to read synced notes and attachments."))
        Button(onClick = {
            GmsBarcodeScanning.getClient(context).startScan().addOnSuccessListener {
                invite = it.rawValue.orEmpty()
                pin = ""
            }.addOnFailureListener { d.problem = tr("Couldn’t scan the code. Paste the invitation.") }
        }) { Text(tr("Scan QR code")) }
        OutlinedTextField(invite, { invite = it }, label = { Text(tr("Invitation code")) }, singleLine = true,
            visualTransformation = androidx.compose.ui.text.input.PasswordVisualTransformation())
        origin?.let {
            if (it.isEmpty()) Text(tr("Check the invitation code."), color = MaterialTheme.colorScheme.error)
            else Text(tr("Server: {0}", it))
        }
        val valid = !origin.isNullOrEmpty()
        OutlinedTextField(pin, { if (it.length <= 12) pin = it }, enabled = valid, label = { Text(tr("PIN (if required)")) },
            keyboardOptions = androidx.compose.foundation.text.KeyboardOptions(keyboardType = androidx.compose.ui.text.input.KeyboardType.NumberPassword),
            singleLine = true, visualTransformation = androidx.compose.ui.text.input.PasswordVisualTransformation())
        Button({ d.pair(invite, pin); invite = ""; pin = "" }, enabled = valid && !d.busy) { Text(tr("Connect and review")) }
    }
}
@Composable private fun ColumnScope.ProposalReview(d: Desk) {
    val history = d.reviewHistory
    val proposals = d.reviewItems
    var open by remember(proposals) { mutableStateOf(proposals.singleOrNull()?.id) }
    LaunchedEffect(proposals, d.reviewDone) {
        if (d.reviewDone.isNotEmpty()) open = nextToReview(proposals.map { it.id }, d.reviewDone, open)
    }
    PanelTitle(if (history) tr("Approval history") else tr("Suggested changes"), d::closePanel)
    if (d.busy) LinearProgressIndicator(Modifier.fillMaxWidth())
    LazyColumn(Modifier.fillMaxWidth().weight(1f)) {
        if (proposals.isEmpty()) item {
            EmptyPlace(if (history) tr("Nothing to undo. Changes that you approve appear here.") else tr("No suggested changes. They wait here for your approval."),
                Modifier.fillParentMaxSize())
        }
        items(proposals, key = { it.id }) { item ->
            val done = item.id in d.reviewDone
            Row(verticalAlignment = Alignment.CenterVertically) {
                Checkbox(checked = item.id in d.reviewSelected, enabled = !done && !d.busy,
                    onCheckedChange = { d.selectProposal(item.id, it) },
                    modifier = Modifier.semantics { contentDescription = tr("Select {0}", noteName(item.path)) })
                Column(Modifier.weight(1f).clickable { open = if (open == item.id) null else item.id }
                    .padding(vertical = 10.dp)) {
                    Text(noteName(item.path), fontWeight = FontWeight.Medium, maxLines = 2,
                        overflow = TextOverflow.Ellipsis)
                    Text(item.source + "　" + (d.reviewStatus[item.id] ?: if (history) tr("Approved") else tr("Pending")),
                        style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                }
            }
            if (open == item.id) {
                Changes(d, item.before, item.after)
            }
            HorizontalDivider()
        }
    }
    Row(Modifier.horizontalScroll(rememberScrollState()), verticalAlignment = Alignment.CenterVertically) {
        val chosen = d.reviewSelected.isNotEmpty() && !d.busy
        Button({ d.processReview(if (history) "undo" else "approve") }, enabled = chosen) {
            Text(if (history) tr("Undo selected") else tr("Approve selected"))
        }
        if (!history) TextButton({ d.processReview("reject") }, enabled = chosen) { Text(tr("Reject selected")) }
        TextButton({ d.selectAllProposals() }, enabled = proposals.any { it.id !in d.reviewDone } && !d.busy) {
            Text(if (d.allSelected) tr("Deselect all") else tr("Select all"))
        }
        TextButton({ d.openReview(!history) }, enabled = !d.busy) { Text(if (history) tr("Back to suggested changes") else tr("Approval history")) }
    }
}

@Composable private fun AttachmentPreview(d: Desk) {
    val item = d.attachment ?: return
    val context = LocalContext.current
    PanelTitle(item.path.substringAfterLast('/'), d::closePanel)
    Text(item.path + "　" + Formatter.formatShortFileSize(context, item.size), style = MaterialTheme.typography.bodySmall,
        color = MaterialTheme.colorScheme.onSurfaceVariant)
    val picture = d.picture
    if (picture != null) {
        val pixels = remember(picture) { picture.asImageBitmap() }
        Image(pixels, item.path, Modifier.fillMaxWidth(), contentScale = ContentScale.FillWidth)
    } else if (item.type in PREVIEW_IMAGES || item.type == "svg") {
        Text(tr("Can’t display this image. Open it in another app."))
    }
    Button({
        // The viewer receives read access to this single file, never to the Vault.
        val type = mediaType(item.type)
        val opened = type != null && runCatching {
            val uri = FileProvider.getUriForFile(context, context.packageName + ".attachments", item.file)
            context.startActivity(Intent(Intent.ACTION_VIEW).setDataAndType(uri, type)
                .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION))
        }.isSuccess
        if (!opened) d.problem = tr("No app can open this file type.")
    }) { Text(tr("Open in another app")) }
}

@Composable private fun Compare(title: String, text: String) {
    Text(title, fontWeight = FontWeight.Bold)
    SelectionContainer { Text(remember(text) { withoutFiles(text) }, modifier = Modifier.fillMaxWidth().background(MaterialTheme.colorScheme.surfaceContainer)
        .padding(10.dp)) }
}
@Composable private fun Conflicts(d: Desk) {
    PanelTitle(tr("Sync conflicts"), d::closePanel)
    if (d.records.isEmpty()) Hint(tr("No conflicts. A file that changed on two devices at once waits here."))
    if (d.records.size > 1) {
        var asking by remember { mutableStateOf(false) }
        val title = tr("Keep both for all ({0})", d.records.size)
        TextButton({ asking = true }, enabled = !d.busy) { Text(title) }
        if (asking) AlertDialog(onDismissRequest = { asking = false }, title = { Text(title) },
            text = { Text(tr("This keeps both versions of every file in the list. This device’s version gets a new name next to the other one.")) },
            dismissButton = { TextButton({ asking = false }) { Text(tr("Cancel")) } },
            confirmButton = { TextButton({ asking = false; d.keepAllConflicts() }) { Text(tr("Keep both")) } })
    }
    for (record in d.records) {
        val id = record.getString("id")
        Text(noteName(record.getString("path")), fontWeight = FontWeight.Medium)
        fun version(key: String) = if (record.isNull(key)) tr("(deleted)") else record.getString(key)
        val compare = remember(record) { record.optJSONObject("compare")?.let { Comparison(it) } }
        var full by remember(id) { mutableStateOf(compare == null) }
        if (compare != null) {
            Differences(compare)
            TextButton({ full = !full }) { Text(tr("Full text")) }
        }
        if (full) {
            Compare(tr("This device"), version("local"))
            Compare(tr("Sync destination"), version("remote"))
        }
        val choices = record.getJSONArray("choices").let { items ->
            List(items.length()) { items.getString(it) }
        }
        val merged = d.merges[id] ?: if (record.isNull("local")) version("remote") else version("local")
        var saving by remember(id) { mutableStateOf<String?>(null) }
        if ("manual" in choices) OutlinedTextField(merged, { d.merges.put(id, record.getString("path"), it) }, label = { Text(tr("Merge by hand")) })
        Row(Modifier.horizontalScroll(rememberScrollState())) {
            for (choice in choices) {
                val title = when (choice) {
                    "both" -> tr("Keep both")
                    "local" -> tr("Use this device’s")
                    "remote" -> tr("Use the synced one")
                    else -> tr("Merge by hand")
                }
                TextButton({
                    if (choice == "both") d.resolveConflict(id, choice, merged) else saving = choice
                }) { Text(title) }
            }
        }
        saving?.let { choice ->
            val title = when (choice) {
                "local" -> tr("Use this device’s version?")
                "remote" -> tr("Use the synced version?")
                else -> tr("Save the merged version?")
            }
            AlertDialog(onDismissRequest = { saving = null }, title = { Text(title) },
                text = { Text(if (choice != "manual" && record.isNull(choice))
                    tr("This file will be deleted.") else tr("This will replace both versions.")) },
                dismissButton = { TextButton({ saving = null }) { Text(tr("Cancel")) } },
                confirmButton = { TextButton({ saving = null; d.resolveConflict(id, choice, merged) }) { Text(tr("Apply")) } })
        }
    }
}
