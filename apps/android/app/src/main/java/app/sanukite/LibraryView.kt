package app.sanukite

import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.view.KeyEvent
import androidx.compose.foundation.*
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.*
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.KeyboardArrowRight
import androidx.compose.material.icons.filled.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.input.key.onPreviewKeyEvent
import androidx.compose.ui.input.pointer.*
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.*
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.TextFieldValue
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import kotlin.math.abs

internal enum class FileAction(val label: String) {
    NOTE("New note"), FOLDER("New folder"), RENAME("Rename"), DUPLICATE("Duplicate"), MOVE("Move…"), DELETE("Delete")
}

@Composable
internal fun PathPicker(title: String, paths: List<String>, default: String, close: () -> Unit,
                        notes: Boolean = false, create: Boolean = false, choose: (String) -> Unit) {
    var query by remember { mutableStateOf("") }
    val choices = remember(paths, default, query) {
        paths.filter { it.ifEmpty { default }.contains(query.trim(), ignoreCase = true) }
    }
    AlertDialog(onDismissRequest = close, title = { Text(title) }, text = {
        Column {
            SearchBox(if (notes) tr("Search notes") else tr("Search folders"), query) { query = it }
            if (choices.isEmpty()) Text(if (notes || paths.size > 1) tr("No matches") else tr("No folders"), Modifier.padding(vertical = 16.dp))
            LazyColumn(Modifier.heightIn(max = 300.dp)) {
                val typed = query.trim().trim('/')
                if (create && folderName(typed) && typed !in paths) item {
                    Item(typed, tr("New folder")) { choose(typed); close() }
                }
                items(choices, key = { it }) { path ->
                    Item(path.ifEmpty { default }) { choose(path); close() }
                }
            }
        }
    }, confirmButton = { TextButton(onClick = close) { Text(tr("Cancel")) } })
}

@Composable
internal fun FileDialog(d: Desk, entry: Entry, action: FileAction, close: () -> Unit) {
    val creating = action == FileAction.NOTE || action == FileAction.FOLDER
    val parent = if (creating) entry.path else entry.parent
    if (action == FileAction.DELETE) {
        AlertDialog(onDismissRequest = close, title = { Text(tr("Delete “{0}”?", entry.name)) },
            text = {
                Text(if (entry.folder) tr("Only empty folders can be deleted.")
                    else if (d.linked) tr("This note will also be deleted on synced devices.") else entry.path)
            },
            confirmButton = {
                TextButton({
                    if (entry.folder) d.deleteFolder(entry.path) else d.trash(entry.path)
                    close()
                }, enabled = !d.busy) { Text(tr("Delete"), color = MaterialTheme.colorScheme.error) }
            }, dismissButton = { TextButton(onClick = close) { Text(tr("Cancel")) } })
        return
    }
    if (action == FileAction.MOVE) {
        val choices = remember(d.folderPaths, entry) {
            (listOf("") + d.folderPaths).filter { folder ->
                folder != parent && (!entry.folder || folder != entry.path && !folder.startsWith(entry.path + "/"))
            }
        }
        PathPicker(tr("Move “{0}”", entry.name), choices, tr("Vault root"), close) { folder ->
            d.rename(childPath(folder, entry.name), entry.path, entry.folder)
        }
        return
    }
    var input by rememberSaveable(entry.path, action, stateSaver = TextFieldValue.Saver) {
        val initial = when {
            creating || entry.path == d.note.path && d.note.version.isEmpty() -> ""
            action == FileAction.DUPLICATE -> tr("{0} copy", entry.title)
            else -> entry.title
        }
        mutableStateOf(TextFieldValue(initial, TextRange(0, initial.length)))
    }
    val field = remember { FocusRequester() }
    LaunchedEffect(Unit) { field.requestFocus() }
    val name = input.text.trim()
    val valid = name.isNotEmpty() && name !in listOf(".", "..") && '/' !in name && '\\' !in name &&
        !d.busy && (action != FileAction.RENAME || name != entry.title)
    fun submit() {
        if (!valid) return
        val path = childPath(parent, name)
        when (action) {
            FileAction.NOTE -> d.createNote(path)
            FileAction.FOLDER -> d.createFolder(path)
            FileAction.DUPLICATE -> d.createNote(path, entry.path)
            FileAction.RENAME -> d.rename(path, entry.path, entry.folder)
            else -> return
        }
        close()
    }
    AlertDialog(onDismissRequest = close, title = { Text(tr(action.label)) }, text = {
        Column {
            if (parent.isNotEmpty()) Text(parent, color = MaterialTheme.colorScheme.onSurfaceVariant,
                style = MaterialTheme.typography.bodySmall)
            OutlinedTextField(input, { input = it }, Modifier.fillMaxWidth().focusRequester(field),
                label = { Text(tr("Name")) }, singleLine = true,
                keyboardOptions = KeyboardOptions(imeAction = ImeAction.Done),
                keyboardActions = KeyboardActions(onDone = { submit() }))
        }
    }, confirmButton = { TextButton(onClick = ::submit, enabled = valid) {
        Text(if (creating) tr("Create") else tr(action.label))
    } }, dismissButton = { TextButton(onClick = close) { Text(tr("Cancel")) } })
}

private fun Context.copy(label: String, value: String) {
    getSystemService(ClipboardManager::class.java)?.setPrimaryClip(ClipData.newPlainText(label, value))
}
private fun linkTo(path: String) = "[[./" + path.dropLast(3) + "]]"

/** A right click, the menu key and Shift+F10 open what a long press opens. */
private fun Modifier.opensMenu(key: Any, open: () -> Unit) = onPreviewKeyEvent {
    val event = it.nativeKeyEvent
    if (event.action == KeyEvent.ACTION_DOWN && (event.keyCode == KeyEvent.KEYCODE_MENU ||
            event.isShiftPressed && event.keyCode == KeyEvent.KEYCODE_F10)) {
        open()
        true
    } else false
}.pointerInput(key) {
    awaitPointerEventScope {
        while (true) {
            val event = awaitPointerEvent(PointerEventPass.Initial)
            if (event.type == PointerEventType.Press && event.buttons.isSecondaryPressed) {
                event.changes.forEach { it.consume() }
                open()
            }
        }
    }
}

@Composable
private fun FileMenu(d: Desk, entry: Entry, expanded: Boolean, open: () -> Unit, close: () -> Unit,
                     request: (FileAction) -> Unit) {
    val context = LocalContext.current
    fun copy(value: String) { close(); context.copy(entry.name, value) }
    @Composable fun action(which: FileAction, enabled: Boolean = true) {
        DropdownMenuItem(text = {
            val color = if (enabled && which == FileAction.DELETE) MaterialTheme.colorScheme.error else LocalContentColor.current
            // Three dots say that a dialog asks for more first.
            Text(tr(if (which == FileAction.RENAME) "Rename…" else which.label), color = color)
        }, onClick = { close(); request(which) }, enabled = enabled)
    }
    DropdownMenu(expanded, onDismissRequest = close) {
        if (entry.folder) {
            action(FileAction.NOTE)
            action(FileAction.FOLDER, !d.external)
        } else {
            DropdownMenuItem(text = { Text(tr("Open")) }, onClick = { close(); open() })
            DropdownMenuItem(text = { Text(d.bookmarkAction(entry.path)) },
                onClick = { close(); d.toggleBookmark(entry.path) })
            action(FileAction.DUPLICATE)
            DropdownMenuItem(text = { Text(tr("Export as PDF…")) }, onClick = { close(); d.exportPdf(entry.path) })
            DropdownMenuItem(text = { Text(tr("Copy link")) },
                onClick = { copy(linkTo(entry.path)) })
        }
        DropdownMenuItem(text = { Text(tr("Copy path")) }, onClick = { copy(entry.path) })
        HorizontalDivider()
        action(FileAction.RENAME, !d.external)
        action(FileAction.MOVE, !d.external)
        action(FileAction.DELETE, !d.external)
        if (d.external) Text(tr("Rename, move, delete and add folders in the original folder."),
            Modifier.widthIn(max = 260.dp).padding(horizontal = 12.dp, vertical = 8.dp),
            style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
    }
}

@Composable
private fun EntryRow(d: Desk, entry: Entry, searching: Boolean, suggested: Boolean,
                     open: () -> Unit, request: (FileAction) -> Unit) {
    val color = MaterialTheme.colorScheme
    val selected = if (searching) suggested else !entry.folder && d.note.path == entry.path
    val collapsed = entry.path in d.collapsedFolders
    val depth = if (searching) 0 else entry.path.count { it == '/' }.coerceAtMost(5)
    var menu by remember(entry.path) { mutableStateOf(false) }
    val label = tr("Options for {0}", entry.name)
    val state = if (collapsed) tr("Collapsed") else tr("Expanded")
    val click = if (entry.folder) ({ d.toggleFolder(entry.path) }) else open
    Row(Modifier.fillMaxWidth()
        .background(if (selected) color.primary.copy(alpha = .11f) else Color.Transparent, MaterialTheme.shapes.small)
        .heightIn(min = 48.dp).padding(start = (depth * 14).dp), verticalAlignment = Alignment.CenterVertically) {
        Row(Modifier.weight(1f).heightIn(min = 48.dp)
            .opensMenu(entry.path) { menu = true }
            .combinedClickable(onClick = click, onLongClickLabel = label, onLongClick = { menu = true })
            .semantics {
                this.selected = selected
                if (entry.folder) stateDescription = state
            }, verticalAlignment = Alignment.CenterVertically) {
            if (entry.folder) Icon(if (collapsed) Icons.AutoMirrored.Filled.KeyboardArrowRight else Icons.Default.KeyboardArrowDown,
                null, Modifier.size(22.dp), tint = color.primary)
            else Icon(painterResource(R.drawable.note), null, Modifier.size(22.dp).padding(2.dp),
                tint = if (selected) color.primary else color.onSurfaceVariant)
            Column(Modifier.weight(1f).padding(start = 7.dp, top = 8.dp, bottom = 8.dp)) {
                Text(entry.title, maxLines = 2, overflow = TextOverflow.Ellipsis,
                    color = if (selected) color.primary else color.onSurface,
                    fontWeight = if (entry.folder || selected) FontWeight.SemiBold else FontWeight.Normal)
                if (searching && entry.parent.isNotEmpty()) Text(entry.parent, maxLines = 1,
                    overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.labelSmall, color = color.primary)
                if (entry.snippet.isNotBlank()) Text(entry.snippet, maxLines = 2, overflow = TextOverflow.Ellipsis,
                    style = MaterialTheme.typography.bodySmall, color = color.onSurfaceVariant)
            }
        }
        Box {
            IconButton(onClick = { menu = true }) {
                Icon(Icons.Default.MoreVert, label, Modifier.size(20.dp), tint = color.onSurfaceVariant)
            }
            if (menu) FileMenu(d, entry, true, open, { menu = false }, request)
        }
    }
}

@Composable
internal fun ResultField(label: String, value: String, change: (String) -> Unit, focus: FocusRequester,
                         step: (Int) -> Unit, submit: () -> Unit, escape: () -> Unit,
                         trailing: @Composable () -> Unit = {}) {
    var edit by remember { mutableStateOf(TextFieldValue(value, TextRange(0, value.length))) }
    val field = if (edit.text == value) edit else TextFieldValue(value, TextRange(0, value.length))
    OutlinedTextField(field, {
        edit = it
        if (it.text != value) change(it.text)
    }, singleLine = true, modifier = Modifier.fillMaxWidth().focusRequester(focus).onPreviewKeyEvent {
        val event = it.nativeKeyEvent
        if (event.action != KeyEvent.ACTION_DOWN || edit.composition != null) return@onPreviewKeyEvent false
        when (event.keyCode) {
            KeyEvent.KEYCODE_DPAD_DOWN -> step(1)
            KeyEvent.KEYCODE_DPAD_UP -> step(-1)
            KeyEvent.KEYCODE_ENTER, KeyEvent.KEYCODE_NUMPAD_ENTER -> submit()
            KeyEvent.KEYCODE_ESCAPE -> escape()
            else -> return@onPreviewKeyEvent false
        }
        true
    }, shape = MaterialTheme.shapes.medium,
        label = { Text(label) }, leadingIcon = { Icon(Icons.Default.Search, null) }, trailingIcon = trailing,
        keyboardOptions = KeyboardOptions(imeAction = ImeAction.Search),
        keyboardActions = KeyboardActions(onSearch = { if (edit.composition == null) submit() }))
}

@Composable
internal fun Notes(d: Desk, list: LazyListState, sheet: Boolean, open: (String, SearchPosition) -> Unit) {
    val focus = remember { FocusRequester() }
    LaunchedEffect(sheet) {
        if (sheet && d.focusSearch) {
            focus.requestFocus()
            d.focusSearch = false
        }
    }
    var request by remember(d.vaultName) { mutableStateOf<Pair<Entry, FileAction>?>(null) }
    val root = Entry("", folder = true)
    Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
        TextButton(onClick = { d.panel = Panel.VAULT }, modifier = Modifier.weight(1f)) {
            Text(d.title(), maxLines = 1, overflow = TextOverflow.Ellipsis, fontWeight = FontWeight.Bold)
            Icon(Icons.Default.ArrowDropDown, tr("Vaults"))
        }
        Action(tr("New note"), Icons.Default.Edit) { request = root to FileAction.NOTE }
        if (!d.external) IconButton({ request = root to FileAction.FOLDER }) {
            Icon(painterResource(R.drawable.new_folder), tr("New folder"))
        }
        var expanded by remember { mutableStateOf(false) }
        Box {
            Action(tr("File options"), Icons.Default.MoreVert) { expanded = true }
            DropdownMenu(expanded, { expanded = false }) {
                DropdownMenuItem(text = { Text(tr("Open today’s note")) },
                    onClick = { expanded = false; d.openDailyNote() })
                DropdownMenuItem(text = { Text(tr("Bookmarks")) },
                    onClick = { expanded = false; d.panel = Panel.BOOKMARKS })
                DropdownMenuItem(text = { Text(tr("Tags")) },
                    onClick = { expanded = false; d.showIndex(Panel.TAGS) })
                DropdownMenuItem(text = { Text(tr("Graph")) },
                    onClick = { expanded = false; d.showIndex(Panel.GRAPH) })
                HorizontalDivider()
                for (order in SortOrder.entries) DropdownMenuItem(text = { Text(order.title) },
                    onClick = { expanded = false; d.sortBy(order) },
                    trailingIcon = { if (order == d.order) Icon(Icons.Default.Check, tr("Selected")) })
                HorizontalDivider()
                val collapse = d.collapsedFolders.isEmpty()
                DropdownMenuItem(text = { Text(if (collapse) tr("Collapse all") else tr("Expand all")) },
                    onClick = { expanded = false; d.collapseAll(collapse) })
                DropdownMenuItem(text = { Text(tr("Refresh")) }, onClick = { expanded = false; d.refreshLibrary() })
                DropdownMenuItem(text = { Text(tr("HTML apps and sources")) }, onClick = { expanded = false; d.listSources() })
            }
        }
    }
    val query = d.query
    val page = d.searchPage
    val hits = d.hits
    val next = d.nextPage
    val searching = query.isNotBlank()
    var selected by remember(query, page) { mutableIntStateOf(0) }
    var accept by remember(d.vaultName) { mutableStateOf<Pair<String, SearchPage>?>(null) }
    val navigation = rememberCoroutineScope()
    ResultField(tr("Search notes"), query, d::search, focus, step = { direction ->
        if (searching && hits.isNotEmpty()) {
            selected = (selected + direction).mod(hits.size)
            if (list.layoutInfo.visibleItemsInfo.none { it.index == selected }) {
                navigation.launch { list.scrollToItem(selected) }
            }
        }
    }, submit = { if (d.query.isNotBlank()) accept = d.query to d.searchPage },
        escape = { if (sheet) d.closePanel() else d.search("") }) {
            if (query.isNotEmpty()) Action(tr("Clear search"), Icons.Default.Close) { d.search("") }
            else IconButton({ d.refreshLibrary() }, enabled = !d.indexing) { Icon(Icons.Default.Refresh, tr("Refresh")) }
    }
    if (d.indexing || d.searchLoading) LinearProgressIndicator(Modifier.fillMaxWidth())
    if (searching) {
        val error = d.searchError
        if (error != null) {
            Text(error, color = MaterialTheme.colorScheme.error)
            TextButton({ d.search(query) }) { Text(tr("Retry")) }
        } else if (page.previous != null || next != null) {
            Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                TextButton({ page.previous?.let(d::turnPage) }, enabled = page.previous != null) { Text(tr("Previous")) }
                Text(if (d.searchLoading && hits.isEmpty()) tr("Searching…") else page.range(hits.size),
                    Modifier.weight(1f), style = MaterialTheme.typography.labelLarge)
                TextButton({ next?.let(d::turnPage) }, enabled = next != null) { Text(tr("Next")) }
            }
        } else if (!d.searchLoading && !d.indexing && hits.isEmpty()) {
            Text(tr("No matches"), Modifier.padding(vertical = 12.dp), style = MaterialTheme.typography.bodyMedium)
        }
    }
    val folders = d.folderPaths
    val collapsed = d.collapsedFolders
    val rows = if (searching) remember(hits) { hits.map { Entry(it.path, snippet = it.snippet) } }
    else key(d.vaultName) {
        val library by produceState<Library?>(null, hits, folders) {
            value = withContext(Dispatchers.Default) { Library(hits, folders) }
        }
        val visible by produceState<List<Entry>>(emptyList(), library, collapsed) {
            val current = library ?: return@produceState
            value = withContext(Dispatchers.Default) { current.visible(collapsed) }
        }
        visible
    }
    var previous by remember { mutableStateOf(query to page) }
    LaunchedEffect(query, page, d.restoreList, rows) {
        if (rows.isEmpty()) return@LaunchedEffect
        val restore = d.restoreList
        if (restore?.sheet == sheet && query == restore.query && page === restore.page) {
            val anchor = rows.indexOfFirst { it.path == restore.anchor }
            list.scrollToItem(if (anchor >= 0) anchor else restore.top.coerceIn(rows.indices), restore.offset)
            if (d.restoreList === restore) d.restoreList = null
        } else if (previous.first != query || previous.second !== page) list.scrollToItem(0)
        previous = query to page
    }
    fun choose(row: Entry) {
        val top = list.firstVisibleItemIndex
        if (d.query == query && d.searchPage === page) {
            open(row.path, SearchPosition(query, page, top, list.firstVisibleItemScrollOffset, sheet,
                rows.getOrNull(top)?.path))
        }
    }
    // Enter may arrive before a short query finishes. Wait only for this query and page.
    LaunchedEffect(accept, d.searchLoading, d.indexing, rows, page, query) {
        val requested = accept ?: return@LaunchedEffect
        if (d.searchLoading || d.indexing) return@LaunchedEffect
        accept = null
        if (d.searchError == null && requested.first == query && requested.second === page) {
            rows.getOrNull(selected)?.let(::choose)
        }
    }
    if (!searching && d.emptyVault) EmptyVault(d)
    LazyColumn(Modifier.fillMaxSize().padding(top = 8.dp), state = list) {
        items(rows, key = { it.path }) { row ->
            EntryRow(d, row, searching, suggested = searching && rows.getOrNull(selected) == row,
                open = { choose(row) }, request = { request = row to it })
        }
    }
    request?.let { (entry, action) -> FileDialog(d, entry, action) { request = null } }
}

/** Goes to a note by its name. A name that no note has makes one. */
@Composable
internal fun ColumnScope.OpenNote(d: Desk) {
    var query by rememberSaveable { mutableStateOf("") }
    val focus = remember { FocusRequester() }
    val aliases by produceState(emptyMap<String, List<String>>(), d.vaultName) { value = d.aliases() }
    val recent = remember { d.recentPaths }
    val notes = d.notePaths
    val found = remember(query, notes, aliases) { openChoices(query, recent, notes, aliases) }
    val name = if (found.isEmpty() && d.listed) newNoteName(query) else null
    var selected by remember(query) { mutableIntStateOf(0) }
    val rows = if (name != null) 1 else found.size
    fun choose(at: Int) {
        if (d.busy) return
        if (name != null) d.createNote(name) else found.getOrNull(at)?.let { d.go(it) }
    }
    PanelTitle(tr("Open note"), d::closePanel)
    LaunchedEffect(Unit) { focus.requestFocus() }
    val list = rememberLazyListState()
    LaunchedEffect(selected, query) {
        if (rows > 0 && list.layoutInfo.visibleItemsInfo.none { it.index == selected }) list.scrollToItem(selected)
    }
    ResultField(tr("Note name or alias"), query, { query = it }, focus,
        step = { if (rows > 0) selected = (selected + it).mod(rows) }, submit = { choose(selected) }, escape = d::closePanel) {
        if (query.isNotEmpty()) Action(tr("Clear search"), Icons.Default.Close) { query = "" }
    }
    if (d.busy || !d.listed) LinearProgressIndicator(Modifier.fillMaxWidth())
    @Composable fun row(title: String, subtitle: String, at: Int) = Column(Modifier.fillMaxWidth()
        .background(if (at == selected) MaterialTheme.colorScheme.primaryContainer else Color.Transparent, MaterialTheme.shapes.small)
        .clickable { choose(at) }.semantics { this.selected = at == selected }
        .heightIn(min = 48.dp).padding(horizontal = 8.dp, vertical = 8.dp), verticalArrangement = Arrangement.Center) {
        Text(title, fontWeight = FontWeight.Medium, maxLines = 2, overflow = TextOverflow.Ellipsis,
            color = if (at == selected) MaterialTheme.colorScheme.onPrimaryContainer else LocalContentColor.current)
        if (subtitle.isNotEmpty()) Text(subtitle, style = MaterialTheme.typography.bodySmall, maxLines = 1,
            overflow = TextOverflow.Ellipsis, color = MaterialTheme.colorScheme.onSurfaceVariant)
    }
    LazyColumn(Modifier.weight(1f).padding(top = 8.dp), state = list) {
        itemsIndexed(found, key = { _, path -> path }) { at, path -> row(Entry(path).title, Entry(path).parent, at) }
        if (name != null) item { row(tr("Create “{0}”", name), "", 0) }
        else if (found.isEmpty() && d.listed) item { Hint(if (d.emptyVault) tr("No notes yet. Start writing: the first line becomes the name of the note.") else tr("No matches")) }
    }
}

@Composable
internal fun ColumnScope.NotePicker(d: Desk, editor: NativeEditor) {
    val template = d.panel == Panel.TEMPLATES
    val paths = if (template) d.templates else d.bookmarks
    var query by rememberSaveable(d.panel) { mutableStateOf("") }
    Row(verticalAlignment = Alignment.CenterVertically) {
        Text(if (template) tr("Insert template") else tr("Bookmarks"), Modifier.weight(1f),
            style = MaterialTheme.typography.titleLarge)
        Action(tr("Close"), Icons.Default.Close, d::closePanel)
    }
    if (paths.size > 1) OutlinedTextField(query, { query = it }, Modifier.fillMaxWidth(), singleLine = true,
        label = { Text(tr("Search notes")) }, leadingIcon = { Icon(Icons.Default.Search, null) })
    val rows = remember(paths, query) {
        if (paths.size <= 1 || query.isBlank()) paths else paths.filter { it.contains(query.trim(), ignoreCase = true) }
    }
    if (d.busy || !template && d.indexing) LinearProgressIndicator(Modifier.fillMaxWidth())
    else if (rows.isEmpty()) Text(when {
        paths.isNotEmpty() -> tr("No matches")
        template -> tr("No templates yet. Notes in the folder “Templates” appear here.")
        else -> tr("No bookmarks yet. Choose “Add bookmark” in the menu of a note.")
    })
    LazyColumn(Modifier.weight(1f)) {
        items(rows, key = { it }) { path ->
            val entry = Entry(path)
            Item(entry.title, entry.parent) {
                if (!template) d.go(path)
                else d.insertTemplate(path) { text ->
                    if (!editor.isAttachedToWindow) false
                    else { editor.replace(text); true }
                }
            }
        }
    }
}

@Composable
private fun TabMenu(d: Desk, path: String, close: () -> Unit) {
    val context = LocalContext.current
    @Composable fun item(label: String, enabled: Boolean = true, run: () -> Unit) =
        DropdownMenuItem(text = { Text(label) }, onClick = { close(); run() }, enabled = enabled)
    DropdownMenu(true, onDismissRequest = close) {
        item(tr("Close tab")) { d.closeTab(path) }
        item(tr("Close other tabs"), d.tabs.any { it != path && it !in d.pinned }) { d.closeOtherTabs(path) }
        item(tr("Reopen closed tab"), d.canReopen) { d.reopenTab() }
        HorizontalDivider()
        item(if (path in d.pinned) tr("Unpin tab") else tr("Pin tab")) { d.pinTab(path) }
        item(tr("Copy link")) { context.copy(path, linkTo(path)) }
        item(tr("Rename…"), !d.external) { d.asking = Entry(path) to FileAction.RENAME }
    }
}

/** A mouse drags a tab to another place in its row. A finger scrolls the row and a long press opens the menu. */
private fun Modifier.followsMouse(d: Desk, path: String, row: LazyListState) = pointerInput(path) {
    awaitEachGesture {
        val down = awaitFirstDown(requireUnconsumed = false, pass = PointerEventPass.Initial)
        if (down.type != PointerType.Mouse || !currentEvent.buttons.isPrimaryPressed) return@awaitEachGesture
        var moving = false
        while (true) {
            val change = awaitPointerEvent(PointerEventPass.Initial).changes.firstOrNull { it.id == down.id } ?: break
            if (!moving && abs(change.position.x - down.position.x) > viewConfiguration.touchSlop) moving = true
            // Whoever would take this for a click or a long press learns that it is neither.
            if (moving) change.consume()
            if (!change.pressed) break
            val shown = row.layoutInfo.visibleItemsInfo
            val own = shown.firstOrNull { it.key == path }
            if (!moving || own == null) continue
            // The place changes past the middle of a neighbour, so that a wide one does not jump back.
            val x = own.offset + change.position.x
            val next = shown.firstOrNull { it.index == own.index + 1 }
            val last = shown.firstOrNull { it.index == own.index - 1 }
            if (next != null && x > next.offset + next.size / 2) d.moveTab(path, next.index)
            else if (last != null && x < last.offset + last.size / 2) d.moveTab(path, last.index)
        }
    }
}

@Composable
internal fun Tabs(d: Desk, vertical: Boolean) {
    val tabs = d.tabs.toList()
    val state = rememberLazyListState()
    LaunchedEffect(tabs, d.note.path) {
        val at = tabs.indexOf(d.note.path)
        if (at >= 0 && state.layoutInfo.visibleItemsInfo.none { it.index == at }) state.scrollToItem(at)
    }
    val content: LazyListScope.() -> Unit = {
        items(tabs, key = { it }) { path ->
            val active = d.note.path == path
            val color = MaterialTheme.colorScheme
            var menu by remember { mutableStateOf(false) }
            val pinned = path in d.pinned
            Row((if (vertical) Modifier.fillMaxWidth() else Modifier.widthIn(max = 200.dp).followsMouse(d, path, state))
                .background(if (active) color.primary.copy(alpha = .12f) else Color.Transparent, MaterialTheme.shapes.small),
                verticalAlignment = Alignment.CenterVertically) {
                if (pinned) Icon(painterResource(R.drawable.pin), tr("Pinned"),
                    Modifier.padding(start = 8.dp).size(16.dp), tint = color.primary)
                Column(Modifier.weight(1f, fill = vertical).opensMenu(path) { menu = true }.combinedClickable(
                    onLongClickLabel = tr("Options for {0}", path), onLongClick = { menu = true }, onClick = {
                    if (active) d.closePanel() else d.go(path)
                }).semantics { selected = active }
                    .heightIn(min = 48.dp).padding(start = 12.dp, top = 6.dp, bottom = 6.dp),
                    verticalArrangement = Arrangement.Center) {
                    Text(path.substringAfterLast('/').dropLast(3), maxLines = 1, overflow = TextOverflow.Ellipsis,
                        color = if (active) color.primary else color.onSurface, fontWeight = FontWeight.Medium)
                    if (vertical && '/' in path) Text(path.substringBeforeLast('/'),
                        style = MaterialTheme.typography.bodySmall, color = color.onSurfaceVariant)
                }
                Box {
                    if (vertical) Action(tr("Options for {0}", path), Icons.Default.MoreVert) { menu = true }
                    if (menu) TabMenu(d, path) { menu = false }
                }
                IconButton(onClick = { d.closeTab(path) }) {
                    Icon(Icons.Default.Close, tr("Close {0}", path), Modifier.size(18.dp))
                }
            }
        }
    }
    if (vertical) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Text(tr("Tabs"), Modifier.weight(1f), style = MaterialTheme.typography.titleLarge)
            Action(tr("New note"), Icons.Default.Add) { d.go() }
        }
        LazyColumn(state = state, content = content)
    } else LazyRow(state = state, content = content)
}
