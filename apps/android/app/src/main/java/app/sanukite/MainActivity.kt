package app.sanukite

import android.content.Intent
import android.content.res.Configuration
import android.graphics.Color as AndroidColor
import android.net.Uri
import android.os.Bundle
import android.text.format.Formatter
import android.view.KeyEvent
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
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextDecoration
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.core.content.FileProvider
import androidx.lifecycle.lifecycleScope
import com.google.mlkit.vision.codescanner.GmsBarcodeScanning
import org.json.JSONObject

class MainActivity : ComponentActivity() {
    private val desk by viewModels<Desk>()
    private val store by lazy { PlayStore(this, lifecycleScope, desk) }
    private lateinit var editor: NativeEditor
    private var foreground by mutableStateOf(false)
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()
        editor = NativeEditor(this, desk)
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
            val colors = if (dark) darkColorScheme(
                primary = Color(0xFFA5DFCD), onPrimary = Color(0xFF123530),
                primaryContainer = Color(0xFF185343), onPrimaryContainer = Color(0xFFC3F3E3),
                secondaryContainer = Color(0xFF324C45), onSecondaryContainer = Color(0xFFD0E9E1),
                surface = Color(0xFF171D1B), surfaceContainer = Color(0xFF212C29),
                surfaceContainerLow = Color(0xFF1B2421), surfaceContainerHigh = Color(0xFF26322F),
                surfaceContainerHighest = Color(0xFF303D39), onSurfaceVariant = Color(0xFFBACAC2),
                outline = Color(0xFF899B93), outlineVariant = Color(0xFF3E4C46),
                background = Color(0xFF171D1B), onSurface = Color(0xFFE7F1E9)
            ) else lightColorScheme(
                primary = Color(0xFF176451), onPrimary = Color.White,
                primaryContainer = Color(0xFFBAEADB), onPrimaryContainer = Color(0xFF123B30),
                secondaryContainer = Color(0xFFD0E9E1), onSecondaryContainer = Color(0xFF182D27),
                surface = Color(0xFFFCFDF9), surfaceContainer = Color(0xFFEFF4EF),
                surfaceContainerLow = Color(0xFFF6F9F5), surfaceContainerHigh = Color(0xFFEBF2ED),
                surfaceContainerHighest = Color(0xFFE1ECE5), onSurfaceVariant = Color(0xFF414D47),
                outline = Color(0xFF6C7B74), outlineVariant = Color(0xFFC0CCC4),
                background = Color(0xFFFCFDF9), onSurface = Color(0xFF202D29)
            )
            MaterialTheme(colorScheme = colors) {
                Surface(Modifier.fillMaxSize()) { Workspace(desk, editor, store) }
                LaunchedEffect(foreground, desk.canTransfer, desk.provider, desk.vaultName) {
                    if (foreground) desk.watch()
                }
                LaunchedEffect(desk.ready, desk.busy, Inbox.waiting) {
                    if (desk.ready && !desk.busy) Inbox.take()?.let {
                        editor.settle()
                        editor.snapshot()
                        desk.receive(it)
                    }
                }
                LaunchedEffect(desk.typing) {
                    if (desk.typing > 0) {
                        withFrameNanos { }
                        editor.requestFocus()
                        getSystemService(InputMethodManager::class.java)?.showSoftInput(editor, 0)
                    }
                }
                LaunchedEffect(desk.ready, desk.vaultName) {
                    if (desk.ready) {
                        withFrameNanos { }
                        reportFullyDrawn()
                        store.restore()
                        desk.sync()
                    }
                }
                LaunchedEffect(desk.ready, desk.preferences.theme) {
                    if (desk.ready) startInTheme(applicationContext, desk.preferences.theme)
                }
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
        BackgroundSync.enter(applicationContext)
    }
    override fun onStop() {
        BackgroundSync.leave()
        super.onStop()
    }
    override fun onResume() {
        super.onResume()
        foreground = true
        if (desk.ready) { store.restore(); desk.sync(); desk.checkSource() }
    }
    override fun onPause() {
        foreground = false
        editor.snapshot()
        desk.checkpoint(editor.composing)
        super.onPause()
    }
    override fun onDestroy() { store.close(); super.onDestroy() }
    override fun dispatchKeyEvent(event: KeyEvent): Boolean {
        if (event.action == KeyEvent.ACTION_DOWN && desk.panel == Panel.CLOSED) {
            if (event.keyCode == KeyEvent.KEYCODE_ESCAPE && desk.findOpen) {
                desk.findOpen = false
                return true
            }
            if (desk.ready && !desk.busy && press(event)) return true
        }
        return super.dispatchKeyEvent(event)
    }
    /** False for keys that belong to the text or to Android. */
    private fun press(event: KeyEvent): Boolean {
        val ctrl = event.isCtrlPressed || event.isMetaPressed
        val shortcut = Shortcut.of(event.keyCode, ctrl, event.isShiftPressed, event.isAltPressed)
        if (shortcut == null) {
            if (!ctrl || event.isShiftPressed || event.isAltPressed ||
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
        when (shortcut) {
            Shortcut.NEW, Shortcut.NEW_TAB -> desk.go()
            Shortcut.OPEN -> desk.showNotes(search = true)
            Shortcut.SEARCH -> desk.showNotes(search = true, term = if (editor.hasFocus()) desk.selectedQuery() else null)
            Shortcut.COMMANDS -> desk.showCommands(focus = true)
            Shortcut.SETTINGS -> desk.panel = Panel.SETTINGS
            Shortcut.FIND, Shortcut.REPLACE -> {
                desk.findOpen = true
                desk.replaceOpen = shortcut == Shortcut.REPLACE && desk.mode != Mode.READ
            }
            Shortcut.SAVE -> desk.checkpoint(false)
            Shortcut.CLOSE_TAB -> desk.closeTab()
            Shortcut.REOPEN_TAB -> if (desk.canReopen) desk.reopenTab()
            Shortcut.NEXT_TAB, Shortcut.NEXT_PAGE -> desk.nextTab(1)
            Shortcut.PREVIOUS_TAB, Shortcut.PREVIOUS_PAGE -> desk.nextTab(-1)
            Shortcut.BACK -> desk.back()
            Shortcut.FORWARD -> desk.forward()
            Shortcut.READING -> desk.toggleReading()
            Shortcut.ACTIVATE -> if (!editor.hasFocus()) return false else editor.activate()
            Shortcut.SIDEBAR -> if (resources.configuration.screenWidthDp >= WIDE) {
                desk.preferences.showSidebar(!desk.preferences.sidebar)
            } else desk.showNotes(search = false)
            Shortcut.OUTLINE -> if (resources.configuration.screenWidthDp >= WIDE) {
                desk.preferences.showOutline(!desk.preferences.outline)
            } else desk.panel = Panel.OUTLINE
            Shortcut.LINK -> editor.wikiLink()
            Shortcut.LARGER -> desk.resizeText(1)
            Shortcut.SMALLER -> desk.resizeText(-1)
            Shortcut.DEFAULT_SIZE -> desk.resizeText(0)
            Shortcut.PROPERTIES -> desk.panel = Panel.PROPERTIES
            Shortcut.GRAPH, Shortcut.GRAPH_SHIFT -> desk.showIndex(Panel.GRAPH)
            else -> shortcut.format?.let(editor::format)
        }
        return true
    }
}

/** From this width in dp on, the lists stay beside the text. */
internal const val WIDE = 800

@Composable internal fun Action(label: String, image: ImageVector, run: () -> Unit) =
    IconButton(onClick = run) { Icon(image, label) }

/** The commands that write Markdown. [action] is their name in the core. */
private enum class EditorTool(val label: String, val glyph: String, private val action: String? = null) {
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
    QUOTE("Quote", "❝", "quote"),
    BLOCK("Code block", "{ }", "codeblock"),
    TABLE("Table", "⊞", "table"),
    RULE("Horizontal line", "―", "rule"),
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
}

@Composable
private fun EditorToolbar(editor: NativeEditor) {
    Row(Modifier.horizontalScroll(rememberScrollState())) {
        for (tool in EditorTool.entries) {
            IconButton(onClick = { tool.use(editor) },
                modifier = Modifier.semantics { contentDescription = tr(tool.label) }) {
                Text(tool.glyph, maxLines = 1,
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

@OptIn(ExperimentalMaterial3Api::class, ExperimentalLayoutApi::class)
@Composable
private fun Workspace(d: Desk, editor: NativeEditor, store: PlayStore) {
    val color = MaterialTheme.colorScheme
    val face = editorTypeface(d.preferences.font)
    val list = rememberLazyListState()
    val sidebarList = rememberLazyListState()
    val prefs = d.preferences
    val embeds = readingEmbeds(d)
    val pictures = readingPictures(d)
    PdfReady(d)
    var renaming by remember(d.vaultName) { mutableStateOf<String?>(null) }
    fun checked(run: () -> Unit) {
        editor.settle()
        editor.snapshot()
        if (!d.busy) run()
    }
    fun panel(p: Panel) = checked { d.panel = p }
    BackHandler(d.panel != Panel.CLOSED || d.findOpen || d.canGoBack) {
        checked { if (d.panel == Panel.CLOSED && d.findOpen) d.findOpen = false else d.back() }
    }
    val attachment = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { uri ->
        if (uri != null) d.attach(uri) { editor.replace(it) }
    }
    val width = LocalConfiguration.current.screenWidthDp
    val wide = width >= WIDE
    Column(Modifier.fillMaxSize().safeDrawingPadding().imePadding()) {
        Box(Modifier.weight(1f)) {
            val bothPanes = width >= 1000
            val outline = wide && prefs.outline
            val sidebar = wide && prefs.sidebar && (bothPanes || !outline)
            LaunchedEffect(wide, sidebar, d.restoreList) {
                val restore = d.restoreList
                if (restore != null && !restore.sheet && (!wide || !sidebar)) {
                    d.restoreList = restore.copy(sheet = true)
                    d.panel = Panel.NOTES
                }
            }
            Row(Modifier.fillMaxSize()) {
                if (sidebar) {
                    Column(Modifier.width(300.dp).fillMaxHeight().background(color.surfaceContainer).padding(14.dp)) {
                        Notes(d, sidebarList, false) { path, from -> checked { d.go(path, from) } }
                    }
                }
                Column(Modifier.weight(1f)) {
                    Row(Modifier.fillMaxWidth().padding(horizontal = 8.dp), verticalAlignment = Alignment.CenterVertically) {
                        Action(if (wide) tr("Toggle sidebar") else tr("Files"), Icons.Default.Menu) {
                            if (wide) {
                                if (!sidebar && !bothPanes) prefs.showOutline(false)
                                prefs.showSidebar(!sidebar)
                            } else checked { d.showNotes(search = false) }
                        }
                        Column(Modifier.weight(1f).clickable(enabled = !d.external, onClickLabel = tr("Rename")) {
                            checked { renaming = d.note.path }
                        }) {
                            // The first line names the note when it is finished.
                            val unnamed = d.note.version.isEmpty()
                            Text(if (unnamed) tr("New note") else d.note.path.substringAfterLast('/').dropLast(3),
                                fontWeight = FontWeight.SemiBold, maxLines = 1, overflow = TextOverflow.Ellipsis)
                            if (!unnamed || d.dirty) Text(tr(d.status), style = MaterialTheme.typography.labelSmall,
                                color = color.primary, maxLines = 1, overflow = TextOverflow.Ellipsis)
                        }
                        if (d.linked || d.external) TextButton(onClick = { panel(Panel.SYNC) }) {
                            Text(tr(d.connection), style = MaterialTheme.typography.labelMedium,
                                maxLines = 1, overflow = TextOverflow.Ellipsis, modifier = Modifier.widthIn(max = 120.dp))
                        }
                        if (!wide && d.tabs.isNotEmpty()) {
                            IconButton({ panel(Panel.TABS) }) {
                                Box(Modifier.border(1.5.dp, color.onSurfaceVariant, RoundedCornerShape(6.dp))
                                    .sizeIn(minWidth = 24.dp, minHeight = 24.dp).padding(horizontal = 4.dp)
                                    .semantics { contentDescription = tr("Tabs") }, contentAlignment = Alignment.Center) {
                                    Text(d.tabs.size.toString(), style = MaterialTheme.typography.labelMedium)
                                }
                            }
                        }
                        Action(tr("Commands"), Icons.Default.MoreVert) { checked { d.showCommands() } }
                    }
                    if (wide && d.tabs.size > 1) Tabs(d, vertical = false)
                    HorizontalDivider(color = color.outlineVariant.copy(alpha = .45f))
                    if (d.findOpen) FindBar(d, editor)
                    Box(Modifier.weight(1f).align(Alignment.CenterHorizontally)
                        .then(if (prefs.limitWidth) Modifier.widthIn(max = 720.dp) else Modifier).fillMaxWidth()) {
                        AndroidView(factory = { editor }, modifier = Modifier.fillMaxSize()) {
                            it.update(color.onSurface.toArgb(), color.primary.toArgb(), face, embeds, pictures)
                        }
                        // A hardware keyboard keeps the on-screen keyboard hidden.
                        val keys = LocalConfiguration.current.let {
                            it.keyboard == Configuration.KEYBOARD_QWERTY &&
                                it.hardKeyboardHidden != Configuration.HARDKEYBOARDHIDDEN_YES
                        }
                        if (d.canComplete && (WindowInsets.isImeVisible || keys)) LinkSuggestions(d, editor)
                    }
                }
                if (outline) {
                    Column(Modifier.width(252.dp).fillMaxHeight().background(color.surfaceContainer).padding(12.dp)
                        .verticalScroll(rememberScrollState())) {
                        Outline(d, ::checked) { prefs.showOutline(false) }
                    }
                }
            }
        }
        if (d.problem.isNotEmpty()) {
            Surface(color = color.errorContainer) {
                Row(Modifier.fillMaxWidth().padding(start = 12.dp), verticalAlignment = Alignment.CenterVertically) {
                    Text(d.problem, Modifier.weight(1f), maxLines = 3, overflow = TextOverflow.Ellipsis)
                    Action(tr("Close"), Icons.Default.Close) { d.problem = "" }
                }
            }
        }
        Surface(color = color.surfaceContainer) {
            Row(Modifier.fillMaxWidth().padding(horizontal = 10.dp), verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.SpaceBetween) {
                if (WindowInsets.isImeVisible && !d.findOpen && d.mode != Mode.READ && d.panel == Panel.CLOSED) {
                    if (prefs.toolbar) EditorToolbar(editor)
                } else if (!WindowInsets.isImeVisible) {
                    Action(tr("Back"), Icons.AutoMirrored.Filled.ArrowBack) {
                        checked { if (d.canGoBack) d.back() else d.panel = Panel.NOTES }
                    }
                    if (d.canGoForward) Action(tr("Forward"), Icons.AutoMirrored.Filled.ArrowForward) {
                        checked { d.forward() }
                    }
                    Action(tr("Search"), Icons.Default.Search) { checked { d.showNotes(search = true) } }
                    FilledIconButton(onClick = { checked { d.go() } }, modifier = Modifier.padding(4.dp)) {
                        Icon(Icons.Default.Add, tr("New note"))
                    }
                    Action(tr("Outline and links"), Icons.AutoMirrored.Filled.List) {
                        if (wide) prefs.showOutline(!prefs.outline) else panel(Panel.OUTLINE)
                    }
                    Action(tr("Settings"), Icons.Default.Settings) { panel(Panel.SETTINGS) }
                }
            }
        }
    }
    renaming?.let { FileDialog(d, Entry(it), FileAction.RENAME) { renaming = null } }
    d.missingLink?.let { path ->
        AlertDialog(onDismissRequest = { d.settleMissingLink(false) },
            title = { Text(tr("Create “{0}”?", path)) },
            confirmButton = { TextButton({ d.settleMissingLink(true) }, enabled = !d.busy) { Text(tr("Create")) } },
            dismissButton = { TextButton({ d.settleMissingLink(false) }) { Text(tr("Cancel")) } })
    }
    if (d.panel == Panel.APP) HtmlApp(d)
    else if (d.panel == Panel.GRAPH) GraphPanel(d)
    else if (d.panel != Panel.CLOSED) {
        ModalBottomSheet(onDismissRequest = d::closePanel,
            sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true),
            containerColor = color.surface) {
            Column(Modifier.fillMaxWidth().fillMaxHeight(.87f).padding(horizontal = 20.dp)) {
                if (d.panel == Panel.NOTES) Notes(d, list, true) { path, from -> d.go(path, from) }
                else if (d.panel == Panel.TABS) Tabs(d, vertical = true)
                else if (d.panel == Panel.TAGS) Tags(d)
                else if (d.panel == Panel.PROPERTIES) PropertiesPanel(d, editor)
                else if (d.panel == Panel.COMMANDS) Commands(d, editor) { attachment.launch(arrayOf("*/*")) }
                else if (d.panel == Panel.BOOKMARKS || d.panel == Panel.TEMPLATES) NotePicker(d, editor)
                else if (d.panel == Panel.SYNC_HISTORY) SyncHistory(d)
                else if (d.panel == Panel.MISSING) MissingNotes(d)
                else if (d.panel == Panel.SYNC_REVIEW) SyncReview(d)
                else if (d.panel == Panel.COMMAND_LIST) CommandListPanel(d)
                else if (d.panel == Panel.REVIEW) ProposalReview(d)
                // Each panel has a position of its own and starts at its top.
                else Column(Modifier.verticalScroll(key(d.panel) { rememberScrollState() }).padding(bottom = 40.dp),
                    verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    when (d.panel) {
                        Panel.OUTLINE -> Outline(d, ::checked, d::closePanel)
                        Panel.VAULT -> Vault(d, store)
                        Panel.SETTINGS -> Settings(d, store, face)
                        Panel.SYNC -> Sync(d, store)
                        Panel.AD -> Ads(store)
                        Panel.PREVIEW -> {
                            Header(BundledCommand.MARKDOWN_LIST.title)
                            val p = d.proposal
                            Compare(tr("Before"), p?.getString("before").orEmpty())
                            Compare(tr("After"), p?.getString("after").orEmpty())
                            Row {
                                Button({ d.review(true) }) { Text(tr("Apply changes")) }
                                TextButton({ d.review(false) }) { Text(tr("Reject")) }
                            }
                        }
                        Panel.RECOVERY, Panel.CONFLICT -> Versions(d)
                        Panel.ATTACHMENT -> AttachmentPreview(d)
                        Panel.SOURCES -> Sources(d) { path, open -> Item(path, run = open) }
                        else -> Unit
                    }
                    if (d.problem.isNotEmpty()) Text(d.problem, color = color.error)
                    if (d.busy) LinearProgressIndicator(Modifier.fillMaxWidth())
                }
            }
        }
    }
}

@Composable
private fun Outline(d: Desk, checked: (() -> Unit) -> Unit, close: () -> Unit) {
    PanelTitle(tr("Outline"), close)
    for ((title, start) in d.structure.outline) Item(title) { checked { d.jump(start) } }
    if (d.choices.isNotEmpty()) {
        Header(tr("Choose link destination"))
        d.choices.forEach { path -> Item(path) { checked { d.chooseLink(path) } } }
    }
    Header(tr("Links"))
    d.structure.links.forEach { link -> Item(link) { checked { d.resolve(link) } } }
    d.structure.web.map { it.target }.distinct().forEach { address -> Item(address) { d.openWeb(address) } }
    Backlinks(d, checked)
    UnlinkedMentions(d, checked)
    Item(tr("Tags")) { checked { d.showIndex(Panel.TAGS) } }
    Item(tr("Graph view")) { checked { d.showIndex(Panel.GRAPH) } }
}

@Composable internal fun Header(title: String) {
    Text(title, style = MaterialTheme.typography.titleLarge, fontWeight = FontWeight.SemiBold,
        modifier = Modifier.padding(vertical = 8.dp))
}
@Composable internal fun Item(title: String, subtitle: String? = null, run: () -> Unit) {
    Column(Modifier.fillMaxWidth().clickable(onClick = run).padding(vertical = 13.dp)) {
        Text(title, fontSize = 16.sp, fontWeight = FontWeight.Medium)
        if (!subtitle.isNullOrBlank()) Text(subtitle, maxLines = 2, overflow = TextOverflow.Ellipsis,
            color = MaterialTheme.colorScheme.onSurfaceVariant, style = MaterialTheme.typography.bodySmall)
    }
}
private class PaletteAction(val label: String, val enabled: Boolean, val run: () -> Unit)

@Composable private fun ColumnScope.Commands(d: Desk, editor: NativeEditor, attach: () -> Unit) {
    var query by rememberSaveable { mutableStateOf("") }
    var action by remember { mutableStateOf<FileAction?>(null) }
    val commands = mutableListOf<PaletteAction>()
    // The commands that write Markdown are many. They have a list of their own.
    var formatting by remember { mutableStateOf(false) }
    fun command(label: String, enabled: Boolean = true, writes: Boolean = false, run: () -> Unit) {
        if (formatting && !writes || !label.contains(query.trim(), ignoreCase = true)) return
        commands.add(PaletteAction(label, enabled && !d.busy, run))
    }
    if (formatting) command(tr("Back"), writes = true) { formatting = false }
    command(if (d.mode == Mode.READ) tr("Find") else tr("Find and replace")) {
        d.replaceOpen = false
        d.findOpen = true
        d.closePanel()
    }
    command(tr("Rename"), !d.external) { action = FileAction.RENAME }
    if (d.note.version.isNotEmpty()) command(tr("Move to"), !d.external) { action = FileAction.MOVE }
    if (d.note.version.isNotEmpty()) command(tr("Duplicate")) { action = FileAction.DUPLICATE }
    command(tr("Export as PDF…"), d.source.isNotBlank()) { d.closePanel(); d.exportPdf() }
    if (d.mode != Mode.READ) command(tr("Formatting…")) { query = ""; formatting = true }
    if (d.mode != Mode.READ) command(tr("Insert attachment")) { d.closePanel(); attach() }
    if (d.mode != Mode.READ) command(tr("Insert template")) { d.showTemplates() }
    command(tr("Open today’s note")) { d.openDailyNote() }
    if (d.note.version.isNotEmpty()) command(d.bookmarkAction(d.note.path)) { d.toggleBookmark(d.note.path) }
    command(tr("Bookmarks")) { d.panel = Panel.BOOKMARKS }
    command(tr("Properties")) { d.panel = Panel.PROPERTIES }
    command(tr("Tags")) { d.showIndex(Panel.TAGS) }
    command(tr("Graph view")) { d.showIndex(Panel.GRAPH) }
    command(tr("Outline and links")) { d.panel = Panel.OUTLINE }
    command(tr("Search notes")) { d.showNotes(true, d.selectedQuery()) }
    command(tr("New note")) { d.go() }
    command(tr("New folder"), !d.external) { action = FileAction.FOLDER }
    if (d.canGoBack) command(tr("Back")) { d.closePanel(); d.back() }
    if (d.canGoForward) command(tr("Forward")) { d.forward() }
    if (d.tabs.isNotEmpty()) command(tr("Tabs")) { d.panel = Panel.TABS }
    if (d.note.path in d.tabs) {
        command(if (d.note.path in d.pinned) tr("Unpin tab") else tr("Pin tab")) {
            d.pinTab(d.note.path)
            d.closePanel()
        }
        if (d.tabs.any { it != d.note.path && it !in d.pinned }) command(tr("Close other tabs")) {
            d.closeOtherTabs(d.note.path)
            d.closePanel()
        }
    }
    if (d.canReopen) command(tr("Reopen closed tab")) { d.reopenTab() }
    if (d.note.version.isNotEmpty()) command(tr("Close tab")) { d.closeTab() }
    val (start, end) = remember(d.display) { minOf(d.cursor, d.cursorEnd) to maxOf(d.cursor, d.cursorEnd) }
    val selected = start in 0 until end && end <= d.source.length
    if (query.isNotBlank() || selected || formatting) {
        if (d.mode != Mode.READ) for (tool in EditorTool.entries) {
            command(tr(tool.label), writes = true) { d.closePanel(); tool.use(editor) }
        }
        if (query.isNotBlank()) for (mode in Mode.entries) {
            command(mode.title) { d.mode = mode; d.closePanel() }
        }
    }
    if (selected) for (item in BundledCommand.entries) {
        val canRun = !editor.composing && !d.dirty && !d.busy && (d.mode != Mode.READ || item == BundledCommand.TASK_LIST)
        command(item.title, canRun) { d.command(item, start, end) }
    }
    if (d.lastApproved != null) command(tr("Undo last change")) { d.undoCommand() }
    command(tr("Pending changes")) { d.openReview(false) }
    command(tr("Approval history")) { d.openReview(true) }
    command(tr("Drafts and history")) { d.recoveries() }
    command(tr("Restore deleted notes")) { d.panel = Panel.MISSING }
    if (d.hasSyncHistory) command(tr("Sync history")) { d.panel = Panel.SYNC_HISTORY }
    if (d.dirty) command(tr("Save a copy")) { d.copyRecovery(d.source) }
    command(tr("Vaults")) { d.panel = Panel.VAULT }
    command(tr("Sync")) { d.panel = Panel.SYNC }
    command(tr("Settings")) { d.panel = Panel.SETTINGS }
    if (d.note.version.isNotEmpty()) command(tr("Delete"), !d.external) { action = FileAction.DELETE }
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
        if (index != null && list.layoutInfo.visibleItemsInfo.none { it.index == index }) list.scrollToItem(index)
    }
    ResultField(tr("Search commands"), query, { query = it }, focus,
        step = { if (available.isNotEmpty()) active = (active + it).mod(available.size) },
        submit = { if (index != null) commands[index].run() }, escape = d::closePanel) {
        if (query.isNotEmpty()) Action(tr("Clear search"), Icons.Default.Close) { query = "" }
    }
    if (query.isBlank()) {
        SingleChoiceSegmentedButtonRow(Modifier.fillMaxWidth()) {
            Mode.entries.forEachIndexed { i, mode ->
                SegmentedButton(selected = d.mode == mode, shape = SegmentedButtonDefaults.itemShape(i, Mode.entries.size),
                    onClick = { d.mode = mode; d.closePanel() }) { Text(mode.title) }
            }
        }
    }
    if (d.problem.isNotEmpty()) Text(d.problem, color = MaterialTheme.colorScheme.error)
    if (d.busy) LinearProgressIndicator(Modifier.fillMaxWidth())
    if (d.external) Text(tr("Rename, move, delete and add folders in the original folder."),
        Modifier.padding(horizontal = 8.dp, vertical = 4.dp), style = MaterialTheme.typography.bodySmall,
        color = MaterialTheme.colorScheme.onSurfaceVariant)
    if (commands.isEmpty()) Text(tr("No matches"), Modifier.padding(vertical = 16.dp))
    LazyColumn(Modifier.weight(1f), state = list) {
        itemsIndexed(commands) { i, item ->
            val highlight = index == i && (keyboard || query.isNotBlank())
            Text(item.label, Modifier.fillMaxWidth()
                .background(if (highlight) MaterialTheme.colorScheme.primaryContainer else Color.Transparent,
                    MaterialTheme.shapes.small)
                .clickable(enabled = item.enabled, onClick = item.run).padding(horizontal = 8.dp, vertical = 14.dp),
                color = when {
                    !item.enabled -> LocalContentColor.current.copy(alpha = .38f)
                    item.label == tr("Delete") -> MaterialTheme.colorScheme.error
                    highlight -> MaterialTheme.colorScheme.onPrimaryContainer
                    else -> LocalContentColor.current
                })
        }
    }
    action?.let {
        val target = if (it == FileAction.FOLDER) Entry("", folder = true) else Entry(d.note.path)
        FileDialog(d, target, it) { action = null }
    }
}

@Composable private fun ColumnScope.CommandListPanel(d: Desk) {
    val result = d.commandList ?: return
    Header(BundledCommand.TASK_LIST.title)
    Text(result.source + " · " + result.items.size, style = MaterialTheme.typography.bodySmall,
        color = MaterialTheme.colorScheme.onSurfaceVariant)
    LazyColumn(Modifier.fillMaxWidth().weight(1f)) {
        if (result.items.isEmpty()) item {
            Text(tr("No open tasks in selection"), Modifier.padding(vertical = 20.dp))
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
    TextButton(d::closePanel, Modifier.align(Alignment.End)) { Text(tr("Close")) }
}

@Composable private fun Vault(d: Desk, store: PlayStore) {
    val live = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocumentTree()) {
        if (it != null) d.copyIn(it, live = true)
    }
    val choose = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocumentTree()) { if (it != null) d.copyIn(it) }
    val export = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocumentTree()) { if (it != null) d.export(it) }
    var creating by remember { mutableStateOf(false) }
    var choosingFolder by remember { mutableStateOf(false) }
    Row(verticalAlignment = Alignment.CenterVertically) {
        Text(tr("Vaults"), Modifier.weight(1f), fontWeight = FontWeight.SemiBold,
            style = MaterialTheme.typography.titleLarge)
        Action(tr("New vault"), Icons.Default.Add) { creating = true }
    }
    d.vaults.forEach { name ->
        Row(Modifier.fillMaxWidth().clickable { if (name == d.vaultName) d.closePanel() else d.openVault(name) }
            .heightIn(min = 48.dp), verticalAlignment = Alignment.CenterVertically) {
            Column(Modifier.weight(1f)) {
                Text(d.title(name))
                if (d.opensFolder(name)) Text(tr("Device folder"), style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant)
            }
            if (name == d.vaultName) Icon(Icons.Default.Check, tr("Current vault"))
        }
    }
    if (creating) {
        var name by rememberSaveable { mutableStateOf("") }
        AlertDialog(onDismissRequest = { creating = false }, title = { Text(tr("New vault")) },
            text = { OutlinedTextField(name, { name = it }, singleLine = true, label = { Text(tr("Name")) }) },
            confirmButton = { TextButton({
                d.openVault(name.trim(), true)
                creating = false
            }, enabled = name.isNotBlank() && !d.busy) { Text(tr("Create")) } },
            dismissButton = { TextButton({ creating = false }) { Text(tr("Cancel")) } })
    }
    HorizontalDivider()
    Item(tr("Open folder")) { choosingFolder = true }
    if (choosingFolder) AlertDialog(onDismissRequest = { choosingFolder = false },
        title = { Text(tr("Open folder")) },
        text = { Text(tr("Your storage provider may also sync settings and other files in this folder.")) },
        confirmButton = { TextButton({ choosingFolder = false; live.launch(null) }) { Text(tr("Choose folder")) } },
        dismissButton = { TextButton({ choosingFolder = false }) { Text(tr("Cancel")) } })
    Item(tr("Import a copy")) { choose.launch(null) }
    if (d.hasTree) Item(tr("Import last folder again")) { d.copyIn() }
    Item(tr("Export vault")) { export.launch(null) }
    Item(tr("HTML apps and sources")) { d.listSources() }
    Item(tr("Sync"), tr(d.connection)) { d.panel = Panel.SYNC }
    Item(tr("Settings")) { d.panel = Panel.SETTINGS }
    if (store.confirmed && !store.removed && d.official.canShowSponsor) Sponsor()
}
@Composable private fun Sponsor() {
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
@Composable private fun Ads(store: PlayStore) {
    Header(tr("Ads"))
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
    Header(tr("Sync location"))
    Text(d.title() + " · " + tr(d.connection))
    if (d.linked && d.syncFailure.isNotEmpty()) Text(d.syncFailure)
    if (d.external) {
        Text(tr("To rename, move or delete files here, or to add a folder, use a file manager. This app keeps its copy, and Compare entire folder lists the difference under Needs review."),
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
            Header(tr("Needs review ({0})", d.folderIssues.size))
            if (d.folderIssues.size > pageSize) Row {
                TextButton({ page-- }, enabled = page > 0) { Text(tr("Previous")) }
                TextButton({ page++ }, enabled = (page + 1) * pageSize < d.folderIssues.size) { Text(tr("Next")) }
            }
            d.folderIssues.drop(page * pageSize).take(pageSize).forEach { issue ->
                Text(issue.path, fontWeight = FontWeight.Medium)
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
                        tr("Restore “{0}” in the external folder?", issue.path)
                    else tr("Restore “{0}” on this device?", issue.path)) },
                    confirmButton = { TextButton({
                        restoring = null
                        d.restoreFolderFile(issue)
                    }, enabled = !d.busy && !d.scanningFolder) { Text(tr("Restore")) } },
                    dismissButton = { TextButton({ restoring = null }) { Text(tr("Cancel")) } })
            }
        }
        TextButton({ d.detachTree() }, enabled = !d.scanningFolder && !d.busy) { Text(tr("Disconnect and keep local copy")) }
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
    var open by remember(proposals) { mutableStateOf<String?>(null) }
    Header(if (history) tr("Undo approvals") else tr("Proposed changes"))
    if (d.busy) LinearProgressIndicator(Modifier.fillMaxWidth())
    LazyColumn(Modifier.fillMaxWidth().weight(1f)) {
        if (proposals.isEmpty()) item {
            Text(if (history) tr("No approvals to undo") else tr("No pending changes"),
                Modifier.padding(vertical = 20.dp))
        }
        items(proposals, key = { it.id }) { item ->
            val done = item.id in d.reviewDone
            Row(verticalAlignment = Alignment.CenterVertically) {
                Checkbox(checked = item.id in d.reviewSelected, enabled = !done && !d.busy,
                    onCheckedChange = { d.selectProposal(item.id, it) },
                    modifier = Modifier.semantics { contentDescription = tr("Select {0}", item.path) })
                Column(Modifier.weight(1f).clickable { open = if (open == item.id) null else item.id }
                    .padding(vertical = 10.dp)) {
                    Text(item.path.removeSuffix(".md"), fontWeight = FontWeight.Medium, maxLines = 2,
                        overflow = TextOverflow.Ellipsis)
                    Text(item.source + "　" + (d.reviewStatus[item.id] ?: if (history) tr("Approved") else tr("Pending")),
                        style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                }
            }
            if (open == item.id) {
                val diff = remember(item) { replacement(item.before, item.after) }
                SelectionContainer {
                    Text(diff, fontFamily = FontFamily.Monospace, fontSize = 13.sp,
                        modifier = Modifier.fillMaxWidth().background(MaterialTheme.colorScheme.surfaceContainer).padding(10.dp))
                }
            }
            HorizontalDivider()
        }
    }
    if (d.problem.isNotEmpty()) Text(d.problem, color = MaterialTheme.colorScheme.error)
    Row(Modifier.horizontalScroll(rememberScrollState()), verticalAlignment = Alignment.CenterVertically) {
        val chosen = d.reviewSelected.isNotEmpty() && !d.busy
        Button({ d.processReview(if (history) "undo" else "approve") }, enabled = chosen) {
            Text(if (history) tr("Undo selected") else tr("Approve selected"))
        }
        if (!history) TextButton({ d.processReview("reject") }, enabled = chosen) { Text(tr("Reject selected")) }
        TextButton({ d.selectAllProposals() }, enabled = proposals.isNotEmpty() && !d.busy) { Text(tr("Select or clear all")) }
        TextButton({ d.openReview(!history) }, enabled = !d.busy) { Text(if (history) tr("Back to changes") else tr("Approval history")) }
    }
}

@Composable private fun AttachmentPreview(d: Desk) {
    val item = d.attachment ?: return
    val context = LocalContext.current
    Header(item.path.substringAfterLast('/'))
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
    SelectionContainer { Text(text, modifier = Modifier.fillMaxWidth().background(MaterialTheme.colorScheme.surfaceContainer)
        .padding(10.dp)) }
}
/** The marks say which side a line is from, and the colours repeat it. */
@Composable private fun Differences(compare: JSONObject) {
    Text(compare.getString("summary"), fontWeight = FontWeight.Bold)
    val rows = remember(compare) { compare.getJSONArray("rows").objects().map { it.getString("kind") to it.getString("text") } }
    if (rows.isEmpty()) return
    Text(compare.getString("legend"), style = MaterialTheme.typography.bodySmall)
    // The list of conflicts scrolls as a whole, so a long comparison starts folded.
    var whole by remember(compare) { mutableStateOf(false) }
    SelectionContainer {
        Column(Modifier.fillMaxWidth().background(MaterialTheme.colorScheme.surfaceContainer)) {
            for ((kind, text) in if (whole) rows else rows.take(60)) {
                val mark = when (kind) { "local" -> "− "; "remote" -> "+ "; "gap" -> "⋯ "; else -> "   " }
                val back = when (kind) {
                    "local" -> Color(0x3CD6781E)
                    "remote" -> Color(0x3C288CDC)
                    else -> Color.Transparent
                }
                Text(mark + text, Modifier.fillMaxWidth().background(back).padding(horizontal = 10.dp, vertical = 2.dp),
                    style = if (kind == "gap") MaterialTheme.typography.bodySmall else MaterialTheme.typography.bodyMedium)
            }
        }
    }
    if (!whole && rows.size > 60) TextButton({ whole = true }) { Text(tr("Show all lines ({0})", rows.size)) }
}
@Composable private fun Versions(d: Desk) {
    val conflict = d.panel == Panel.CONFLICT
    Header(if (conflict) tr("Sync conflicts") else tr("Drafts and versions"))
    if (!conflict && d.hasSyncHistory) Item(tr("Sanukite Sync history")) { d.panel = Panel.SYNC_HISTORY }
    if (d.records.isEmpty()) Text(tr("No versions"))
    if (conflict && d.records.size > 1) {
        var asking by remember { mutableStateOf(false) }
        val title = tr("Keep both for all ({0})", d.records.size)
        TextButton({ asking = true }, enabled = !d.busy) { Text(title) }
        if (asking) AlertDialog(onDismissRequest = { asking = false }, title = { Text(title) },
            text = { Text(tr("This keeps both versions of every file in the list. This device’s version gets a new name next to the other one.")) },
            dismissButton = { TextButton({ asking = false }) { Text(tr("Cancel")) } },
            confirmButton = { TextButton({ asking = false; d.keepAllConflicts() }) { Text(tr("Keep both")) } })
    }
    val dates = remember(Messages.language) {
        java.text.DateFormat.getDateTimeInstance(java.text.DateFormat.MEDIUM, java.text.DateFormat.SHORT, Messages.locale)
    }
    for (record in d.records) {
        val id = record.getString("id")
        Text(record.optString("path", d.note.path))
        if (conflict) {
            fun version(key: String) = if (record.isNull(key)) tr("(deleted)") else record.getString(key)
            val compare = record.optJSONObject("compare")
            var full by remember(id) { mutableStateOf(compare == null) }
            if (compare != null) {
                Differences(compare)
                TextButton({ full = !full }) { Text(tr("Full text")) }
            }
            if (full) {
                Compare(tr("This device"), version("local"))
                Compare(tr("Remote"), version("remote"))
            }
            val choices = record.getJSONArray("choices").let { items ->
                List(items.length()) { items.getString(it) }
            }
            var merged by remember(id) { mutableStateOf(if (record.isNull("local")) version("remote") else version("local")) }
            var saving by remember(id) { mutableStateOf<String?>(null) }
            if ("manual" in choices) OutlinedTextField(merged, { merged = it }, label = { Text(tr("Manual merge")) })
            Row(Modifier.horizontalScroll(rememberScrollState())) {
                for (choice in choices) {
                    val title = when (choice) {
                        "both" -> tr("Keep both")
                        "local" -> tr("Local")
                        "remote" -> tr("Remote")
                        else -> tr("Merge")
                    }
                    TextButton({
                        if (choice == "both") d.resolveConflict(id, choice, merged) else saving = choice
                    }) { Text(title) }
                }
            }
            saving?.let { choice ->
                val title = when (choice) {
                    "local" -> tr("Use the local version?")
                    "remote" -> tr("Use the remote version?")
                    else -> tr("Save the merged version?")
                }
                AlertDialog(onDismissRequest = { saving = null }, title = { Text(title) },
                    text = { Text(if (choice != "manual" && record.isNull(choice))
                        tr("This will delete the file.") else tr("This will replace both versions.")) },
                    dismissButton = { TextButton({ saving = null }) { Text(tr("Cancel")) } },
                    confirmButton = { TextButton({ saving = null; d.resolveConflict(id, choice, merged) }) { Text(tr("Apply")) } })
            }
        } else {
            val text = record.getString("text")
            if (record.optLong("until") > 0) Text(tr("Until {0}", dates.format(java.util.Date(record.getLong("until") * 1000))),
                style = MaterialTheme.typography.bodySmall)
            Compare(tr("Saved text"), text)
            // Only a draft carries its path. A restored draft is discarded, history is kept.
            TextButton({ d.copyRecovery(text, id.takeIf { record.has("path") }) }) { Text(tr("Restore as a new note")) }
        }
    }
    if (!conflict) d.olderThan?.let { last ->
        TextButton({ d.recoveries(last) }) { Text(tr("Load earlier versions")) }
    }
}
