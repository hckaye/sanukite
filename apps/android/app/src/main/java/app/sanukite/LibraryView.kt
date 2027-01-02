package app.sanukite

import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.view.KeyEvent
import androidx.compose.foundation.*
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.scrollBy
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
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.input.key.onPreviewKeyEvent
import androidx.compose.ui.input.pointer.*
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.layout.positionInWindow
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.*
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.TextFieldValue
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.DialogProperties
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import kotlin.math.abs

/** Three dots in [menu] say that a dialog asks for more first. */
internal enum class FileAction(val label: String, val menu: String = label) {
    NOTE("New note"), FOLDER("New folder"), RENAME("Rename", "Rename…"), MOVE("Move to…"), DELETE("Delete", "Delete…")
}

/** The names that fit a typed text. A vault can have thousands, so they are looked through beside the main thread, and the
 *  rows of the text before stay until then. */
@Composable
private fun namesFor(paths: List<String>, typed: String, name: (String) -> String): List<String> {
    val found by produceState(paths, paths, typed) {
        value = if (typed.isBlank()) paths else withContext(Dispatchers.Default) { paths.namedLike(typed, name) }
    }
    return if (typed.isBlank()) paths else found
}

/** Shows that something takes its time, once it has taken some. Its place stays, so that nothing below it jumps. */
@Composable
private fun Waiting(working: Boolean) {
    var long by remember { mutableStateOf(false) }
    LaunchedEffect(working) {
        if (working) delay(300)
        long = working
    }
    Box(Modifier.fillMaxWidth().height(4.dp)) { if (long) LinearProgressIndicator(Modifier.fillMaxWidth()) }
}

@Composable
internal fun PathPicker(title: String, paths: List<String>, default: String, close: () -> Unit,
                        notes: Boolean = false, create: Boolean = false, choose: (String) -> Unit) {
    var query by remember { mutableStateOf("") }
    val choices = namesFor(paths, query) { noteName(it).ifEmpty { default } }
    AlertDialog(onDismissRequest = close, title = { Text(title) }, text = {
        Column {
            SearchBox(if (notes) tr("Search notes") else tr("Search folders"), query) { query = it }
            if (choices.isEmpty()) EmptyPlace(if (notes || paths.size > 1) tr("No results") else tr("No folders"))
            LazyColumn(Modifier.heightIn(max = 300.dp)) {
                val typed = query.trim().trim('/')
                if (create && folderName(typed) && typed !in paths) item {
                    Item(typed, tr("New folder")) { choose(typed); close() }
                }
                items(choices, key = { it }) { path ->
                    Item(noteName(path).ifEmpty { default }) { choose(path); close() }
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
        DeleteDialog(d, entry, close)
        return
    }
    if (action == FileAction.MOVE) {
        val choices = remember(d.folderPaths, entry) {
            (listOf("") + d.folderPaths).filter { movable(entry, it) }
        }
        PathPicker(tr("Move “{0}”", entry.title), choices, tr("Vault root"), close) { folder ->
            d.rename(childPath(folder, entry.name), entry.path, entry.folder)
        }
        return
    }
    var input by rememberSaveable(entry.path, action, stateSaver = TextFieldValue.Saver) {
        val initial = when {
            creating || entry.path == d.note.path && d.note.version.isEmpty() -> ""
            else -> entry.title
        }
        // The ending of a file stays, so it is not among what the first letter replaces.
        val chosen = if (creating || !entry.attachment) initial else initial.substringBeforeLast('.')
        mutableStateOf(TextFieldValue(initial, TextRange(0, chosen.length)))
    }
    val field = remember { FocusRequester() }
    LaunchedEffect(Unit) { field.requestFocus() }
    val name = input.text.trim()
    val folder = if (creating) action == FileAction.FOLDER else entry.folder
    val path = childPath(parent, name).let { if (folder) it else if (creating) notePath(it) else filePath(it, entry.path) }
    // The answer of the core belongs to the path that it was asked for.
    var answer by remember { mutableStateOf<Pair<String, String?>?>(null) }
    LaunchedEffect(path) {
        if (name.isEmpty()) return@LaunchedEffect
        answer = path to try { d.nameProblem(path, if (creating) null else entry.path) }
            catch (cancel: CancellationException) { throw cancel }
            catch (_: Exception) { null }
    }
    val now = answer
    var failure by remember(path) { mutableStateOf("") }
    var sent by remember { mutableStateOf(false) }
    val problem = if (name.isEmpty()) "" else now?.second ?: failure
    val valid = name.isNotEmpty() && now != null && now.first == path && now.second == null && !d.busy && !sent &&
        (creating || path != entry.path)
    // Enter can come before the answer.
    var waiting by remember { mutableStateOf<String?>(null) }
    fun submit() {
        if (!valid) { waiting = path; return }
        waiting = null
        failure = ""
        sent = true
        when (action) {
            FileAction.NOTE -> d.createNote(path, close)
            FileAction.FOLDER -> d.createFolder(path, close)
            else -> d.rename(path, entry.path, entry.folder, done = close)
        }
    }
    LaunchedEffect(valid, waiting) { if (valid && waiting == path) submit() }
    // The dialog closes once it is done. Until then the name that was typed stays.
    LaunchedEffect(sent, d.busy) {
        if (!sent || d.busy) return@LaunchedEffect
        sent = false
        failure = d.problem
    }
    AlertDialog(onDismissRequest = close, properties = DialogProperties(dismissOnClickOutside = false),
        title = { Text(tr(action.label)) }, text = {
            Column {
                if (parent.isNotEmpty()) Text(parent, color = MaterialTheme.colorScheme.onSurfaceVariant,
                    style = MaterialTheme.typography.bodySmall)
                OutlinedTextField(input, { input = it }, Modifier.fillMaxWidth().focusRequester(field),
                    label = { Text(tr("Name")) }, singleLine = true, isError = problem.isNotEmpty(),
                    supportingText = {
                        if (problem.isNotEmpty()) Text(problem, Modifier.semantics { liveRegion = LiveRegionMode.Polite })
                    },
                    keyboardOptions = KeyboardOptions(imeAction = ImeAction.Done),
                    keyboardActions = KeyboardActions(onDone = { submit() }))
            }
        }, confirmButton = { TextButton(onClick = ::submit, enabled = valid) {
            Text(if (creating) tr("Create") else tr(action.label))
        } }, dismissButton = { TextButton(onClick = close) { Text(tr("Cancel")) } })
}

/** Says what else a deletion touches and how the note comes back. */
@Composable
private fun DeleteDialog(d: Desk, entry: Entry, close: () -> Unit) {
    var links by remember(entry.path) { mutableIntStateOf(0) }
    var contents by remember(entry.path) { mutableStateOf<FolderContents?>(null) }
    var failure by remember(entry.path) { mutableStateOf("") }
    LaunchedEffect(entry.path) {
        if (!entry.folder) { links = d.linkingNotes(entry.path); return@LaunchedEffect }
        try { contents = d.folderContents(entry.path) }
        catch (cancel: CancellationException) { throw cancel }
        catch (e: Exception) { failure = e.forDisplay() }
    }
    AlertDialog(onDismissRequest = close, title = {
        Text(if (entry.attachment) tr("Delete attachment?") else tr("Delete “{0}”?", entry.title))
    }, text = {
        Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
            if (entry.attachment) Text(entry.title, fontWeight = FontWeight.Medium)
            if (entry.parent.isNotEmpty()) Text(entry.parent, color = MaterialTheme.colorScheme.onSurfaceVariant,
                style = MaterialTheme.typography.bodySmall)
            if (entry.folder) {
                if (failure.isNotEmpty()) Text(failure, color = MaterialTheme.colorScheme.error)
                contents?.takeIf { !it.empty }?.let {
                    Text(it.warning())
                }
                if (d.external && contents != null) Text(tr("The files in the opened folder are deleted as well."))
            } else {
                if (links == 1) Text(tr("1 note links to it."))
                else if (links > 1) Text(tr("{0} notes link to it.", links))
                if (d.linked) Text(if (entry.attachment) tr("This file will also be deleted on synced devices.")
                    else tr("This note will also be deleted on synced devices."))
                if (d.external) Text(tr("The file in the opened folder is deleted as well."))
                Text(tr("“Restore deleted notes” brings it back."))
            }
        }
    }, confirmButton = {
        TextButton({
            if (entry.folder) d.deleteFolder(entry.path) else d.trash(entry.path)
            close()
        }, Modifier.takesEnter(), enabled = !d.busy && (!entry.folder || contents != null)) {
            Text(tr("Delete"), color = MaterialTheme.colorScheme.error)
        }
    }, dismissButton = { TextButton(onClick = close) { Text(tr("Cancel")) } })
}

/** What the page waits for, how many files are done and of how many, and what comes after them. Nobody knows how many there
 *  are until all folders were read. */
internal data class FolderWork(val title: String, val then: String, val done: Int, val all: Int)

/** While the files of a folder are compared before it moves, or copied before they open. */
@Composable
internal fun FolderProgress(d: Desk) {
    val running = d.working != null
    var long by remember { mutableStateOf(false) }
    LaunchedEffect(running) {
        // Most folders are done before anyone could read this.
        if (running) delay(500)
        long = running
    }
    val (title, then, done, all) = d.working ?: return
    if (long) AlertDialog(onDismissRequest = d::stopWork, properties = DialogProperties(dismissOnClickOutside = false),
        title = { Text(title) }, text = {
            Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
                if (all == 0) LinearProgressIndicator(Modifier.fillMaxWidth())
                else {
                    Text(tr("{0} of {1} files", done, all))
                    LinearProgressIndicator(progress = { done.toFloat() / all }, modifier = Modifier.fillMaxWidth())
                }
                Text(then, color = MaterialTheme.colorScheme.onSurfaceVariant,
                    style = MaterialTheme.typography.bodySmall)
            }
        }, confirmButton = { TextButton(d::stopWork) { Text(tr("Stop")) } })
}

/** The button of a question that Enter presses on a keyboard. */
@Composable
internal fun Modifier.takesEnter(): Modifier {
    val focus = remember { FocusRequester() }
    LaunchedEffect(Unit) { focus.requestFocus() }
    return focusRequester(focus)
}

internal fun Context.copyText(label: String, value: String) {
    getSystemService(ClipboardManager::class.java)?.setPrimaryClip(ClipData.newPlainText(label, value))
}
internal fun linkTo(path: String) = if (isAttachment(path)) "![[$path]]" else "[[./" + path.dropLast(3) + "]]"

/** A right click, the menu key and Shift+F10 open what a long press opens. */
internal fun Modifier.opensMenu(key: Any, open: () -> Unit) = onPreviewKeyEvent {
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
private fun FileMenu(d: Desk, entry: Entry, expanded: Boolean, open: (newTab: Boolean) -> Unit, close: () -> Unit,
                     request: (FileAction) -> Unit) {
    val context = LocalContext.current
    fun copy(value: String) { close(); context.copyText(entry.title, value) }
    @Composable fun action(which: FileAction) {
        DropdownMenuItem(text = {
            val color = if (which == FileAction.DELETE) MaterialTheme.colorScheme.error else LocalContentColor.current
            Text(tr(which.menu), color = color)
        }, onClick = { close(); request(which) })
    }
    DropdownMenu(expanded, onDismissRequest = close) {
        if (entry.folder) {
            action(FileAction.NOTE)
            action(FileAction.FOLDER)
        } else {
            DropdownMenuItem(text = { Text(tr("Open")) }, onClick = { close(); open(false) })
            if (!entry.attachment) {
                DropdownMenuItem(text = { Text(tr("Open in new tab")) }, onClick = { close(); open(true) })
                DropdownMenuItem(text = { Text(d.bookmarkAction(entry.path)) },
                    onClick = { close(); d.toggleBookmark(entry.path) })
                DropdownMenuItem(text = { Text(tr("Duplicate")) }, onClick = { close(); d.duplicate(entry.path) })
                DropdownMenuItem(text = { Text(tr("Export as PDF…")) }, onClick = { close(); d.exportPdf(entry.path) })
                DropdownMenuItem(text = { Text(tr("Share text…")) }, onClick = { close(); d.shareText(entry.path) })
                DropdownMenuItem(text = { Text(tr("Share file…")) }, onClick = { close(); d.shareFile(entry.path) })
            }
            DropdownMenuItem(text = { Text(tr("Copy link")) },
                onClick = { copy(linkTo(entry.path)) })
        }
        DropdownMenuItem(text = { Text(tr("Copy path")) }, onClick = { copy(entry.path) })
        HorizontalDivider()
        action(FileAction.RENAME)
        action(FileAction.MOVE)
        action(FileAction.DELETE)
    }
}

@Composable
private fun EntryRow(d: Desk, entry: Entry, searching: Boolean, suggested: Boolean, moving: Boolean, target: Boolean,
                     open: (newTab: Boolean) -> Unit, request: (FileAction) -> Unit) {
    val color = MaterialTheme.colorScheme
    if (entry.hidden > 0) {
        // Says that a folder is not as empty as it looks.
        Row(Modifier.reach(6.dp).fillMaxWidth()
            .background(if (suggested) color.primaryContainer else Color.Transparent, MaterialTheme.shapes.small)
            .clickable(onClickLabel = tr("Show attachments")) { open(false) }
            .heightIn(min = 48.dp).padding(start = (6 + entry.path.count { it == '/' }.coerceAtMost(5) * 14).dp, end = 6.dp),
            verticalAlignment = Alignment.CenterVertically) {
            Icon(painterResource(R.drawable.attach), null, Modifier.size(22.dp).padding(2.dp), tint = color.onSurfaceVariant)
            Text(entry.title, Modifier.padding(start = 7.dp), color = color.onSurfaceVariant)
        }
        return
    }
    val selected = suggested || !searching && !entry.folder && d.note.path == entry.path
    val collapsed = entry.path in d.collapsedFolders
    val depth = if (searching) 0 else entry.path.count { it == '/' }.coerceAtMost(5)
    var menu by remember(entry.path) { mutableStateOf(false) }
    // The finger that opened the menu went on to move something.
    LaunchedEffect(moving) { if (moving) menu = false }
    val label = tr("Options for {0}", entry.title)
    val state = if (collapsed) tr("Collapsed") else tr("Expanded")
    val click = { if (entry.folder) d.toggleFolder(entry.path) else open(false) }
    Row(Modifier.reach(6.dp).fillMaxWidth()
        .background(if (selected || target) color.primaryContainer else Color.Transparent, MaterialTheme.shapes.small)
        .then(if (target) Modifier.border(2.dp, color.primary, MaterialTheme.shapes.small) else Modifier)
        .heightIn(min = 48.dp).padding(start = (6 + depth * 14).dp, end = 6.dp), verticalAlignment = Alignment.CenterVertically) {
        Row(Modifier.weight(1f).heightIn(min = 48.dp)
            .opensMenu(entry.path) { menu = true }
            .combinedClickable(onClick = click, onLongClickLabel = label, onLongClick = { menu = true })
            .semantics {
                this.selected = selected
                if (entry.folder) stateDescription = state
            }, verticalAlignment = Alignment.CenterVertically) {
            if (entry.folder) Icon(if (collapsed) Icons.AutoMirrored.Filled.KeyboardArrowRight else Icons.Default.KeyboardArrowDown,
                null, Modifier.size(22.dp), tint = color.primary)
            else Icon(painterResource(when {
                !entry.attachment -> R.drawable.note
                mediaType(endingOf(entry.path))?.startsWith("image/") == true -> R.drawable.picture
                else -> R.drawable.attach
            }), null, Modifier.size(22.dp).padding(2.dp),
                tint = if (selected) color.primary else color.onSurfaceVariant)
            Column(Modifier.weight(1f).padding(start = 7.dp, top = 8.dp, bottom = 8.dp)) {
                Text(entry.title, maxLines = 2, overflow = TextOverflow.Ellipsis,
                    color = if (selected) color.primary else color.onSurface,
                    fontWeight = if (entry.folder || selected) FontWeight.SemiBold else FontWeight.Normal)
                if (searching && entry.parent.isNotEmpty()) Text(entry.parent, maxLines = 1,
                    overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.labelSmall, color = color.primary)
                val hit = entry.hit
                if (hit != null && hit.snippet.isNotBlank()) Text(sentence(hit.lead, hit.name, hit.tail), maxLines = 2,
                    overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.bodySmall, color = color.onSurfaceVariant)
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

/** A note or a folder on its way to another folder of the list. */
private class Moving(val entry: Entry) {
    /** The height of the pointer in the list, and how far it is from its left edge. */
    var at by mutableFloatStateOf(0f)
    var across by mutableFloatStateOf(0f)
    /** It is over the text, where it becomes a link. */
    var inText by mutableStateOf(false)
    /** Where it goes when the pointer lets go now. Null leaves it where it is. */
    var folder by mutableStateOf<String?>(null)
}

/** A long press and then a movement, or a mouse alone, takes a row of the list along. A finger that moves at once
 *  scrolls, and one that only presses opens the menu. */
private fun Modifier.movesRows(list: LazyListState, take: (Int) -> Boolean, move: (Offset) -> Unit, drop: (Boolean) -> Unit) = pointerInput(list) {
    awaitEachGesture {
        val down = awaitFirstDown(requireUnconsumed = false, pass = PointerEventPass.Initial)
        val row = list.rowAt(down.position.y) ?: return@awaitEachGesture
        suspend fun AwaitPointerEventScope.next() = awaitPointerEvent(PointerEventPass.Initial).changes.firstOrNull { it.id == down.id }
        fun away(change: PointerInputChange) = (change.position - down.position).getDistance() > viewConfiguration.touchSlop
        if (down.type == PointerType.Mouse) {
            if (!currentEvent.buttons.isPrimaryPressed) return@awaitEachGesture
        } else {
            val ended = withTimeoutOrNull(viewConfiguration.longPressTimeoutMillis) {
                do { val change = next() } while (change != null && change.pressed && !away(change))
                true
            }
            if (ended != null) return@awaitEachGesture
        }
        var moving = false
        var dropped = false
        try {
            while (true) {
                val change = next() ?: break
                if (!moving && away(change)) {
                    if (!take(row)) break
                    moving = true
                }
                // Neither the list nor the row takes this for a gesture of its own.
                if (moving) { change.consume(); move(change.position) }
                if (!change.pressed) { dropped = moving; break }
            }
        } finally { if (moving) drop(dropped) }
    }
}
/** Brings the whole of a row into view, and moves the list no further than that. */
internal suspend fun LazyListState.show(at: Int) {
    if (layoutInfo.visibleItemsInfo.none { it.index == at }) scrollToItem(at)
    val row = layoutInfo.visibleItemsInfo.firstOrNull { it.index == at } ?: return
    val before = row.offset - layoutInfo.viewportStartOffset
    val after = row.offset + row.size - layoutInfo.viewportEndOffset
    if (before < 0) scrollBy(before.toFloat()) else if (after > 0) scrollBy(after.toFloat())
}
private fun LazyListState.rowAt(y: Float) =
    layoutInfo.visibleItemsInfo.firstOrNull { y >= it.offset && y < it.offset + it.size }?.index

/** The field above a list whose rows the arrows choose. A screen reader stays in the field, so the field tells it the
 *  row that is [chosen]. */
@Composable
internal fun ResultField(label: String, value: String, change: (String) -> Unit, focus: FocusRequester,
                         step: (Int) -> Unit, submit: () -> Unit, escape: () -> Unit, chosen: String = "",
                         trailing: @Composable () -> Unit = {}) {
    var edit by remember { mutableStateOf(TextFieldValue(value, TextRange(0, value.length))) }
    val field = if (edit.text == value) edit else TextFieldValue(value, TextRange(0, value.length))
    OutlinedTextField(field, {
        edit = it
        if (it.text != value) change(it.text)
    }, singleLine = true, modifier = Modifier.fillMaxWidth().padding(vertical = 4.dp).semantics {
        if (chosen.isNotEmpty()) stateDescription = chosen
    }.field().focusRequester(focus).onPreviewKeyEvent {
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
        placeholder = { FieldName(label) }, leadingIcon = { Icon(Icons.Default.Search, label) }, trailingIcon = trailing,
        keyboardOptions = KeyboardOptions(imeAction = ImeAction.Search),
        keyboardActions = KeyboardActions(onSearch = { if (edit.composition == null) submit() }))
}

@Composable
internal fun Notes(d: Desk, list: LazyListState, sheet: Boolean, editor: NativeEditor, open: (path: String, from: SearchPosition, newTab: Boolean) -> Unit) {
    val focus = remember { FocusRequester() }
    LaunchedEffect(sheet, d.focusSearch, d.panel) {
        if (d.focusSearch && sheet == (d.panel == Panel.NOTES)) {
            focus.requestFocus()
            d.focusSearch = false
        }
    }
    val root = Entry("", folder = true)
    Row(Modifier.reach(12.dp).fillMaxWidth().then(if (sheet) Modifier.afterContent() else Modifier),
        verticalAlignment = Alignment.CenterVertically) {
        TextButton(onClick = { d.panel = Panel.VAULT }, modifier = Modifier.weight(1f)) {
            Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                Text(d.title(), Modifier.weight(1f, fill = false), maxLines = 1, overflow = TextOverflow.Ellipsis, fontWeight = FontWeight.Bold)
                Icon(Icons.Default.ArrowDropDown, tr("Switch vault…"))
            }
        }
        Action(tr("New note"), Icons.Default.Edit) { d.asking = root to FileAction.NOTE }
        IconButton({ d.asking = root to FileAction.FOLDER }) {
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
                DropdownMenuItem(text = { Text(tr("Show attachments")) },
                    onClick = { expanded = false; d.showAttachments(!d.attachmentsShown) },
                    trailingIcon = { if (d.attachmentsShown) Icon(Icons.Default.Check, tr("Selected")) })
                val collapse = d.collapsedFolders.isEmpty()
                DropdownMenuItem(text = { Text(if (collapse) tr("Collapse all") else tr("Expand all")) },
                    onClick = { expanded = false; d.collapseAll(collapse) })
                DropdownMenuItem(text = { Text(tr("Refresh")) }, onClick = { expanded = false; d.refreshFiles() })
                DropdownMenuItem(text = { Text(tr("HTML apps and source")) }, onClick = { expanded = false; d.listSources() })
            }
        }
        if (sheet) Action(tr("Close"), Icons.Default.Close, d::closePanel)
    }
    // What the rows answer to. The field can be ahead of it.
    val (query, page) = d.found
    val hits = d.hits
    val next = d.nextPage
    val searching = query.isNotBlank()
    val folders = d.folderPaths
    val collapsed = d.collapsedFolders
    // The whole list stays ready behind a search.
    val whole = key(d.vaultName) {
        val files = d.entries
        val attachments = d.attachmentsShown
        val library by produceState<Library?>(null, files, folders, attachments) {
            value = withContext(Dispatchers.Default) { Library(files, folders, attachments) }
        }
        val visible by produceState<List<Entry>>(emptyList(), library, collapsed) {
            val current = library ?: return@produceState
            value = withContext(Dispatchers.Default) { current.visible(collapsed) }
        }
        visible
    }
    val rows = if (searching) remember(hits) { hits.map { Entry(it.path, hit = it) } } else whole
    // The first result is chosen at once. In the whole list the arrows choose, beginning at the open note.
    var selected by remember(d.vaultName, query, page) { mutableIntStateOf(if (searching) 0 else -1) }
    var accept by remember(d.vaultName) { mutableStateOf<Pair<String, SearchPage>?>(null) }
    val navigation = rememberCoroutineScope()
    ResultField(tr("Search notes"), d.query, d::search, focus, step = { direction ->
        if (rows.isNotEmpty()) {
            val from = if (selected in rows.indices) selected else rows.indexOfFirst { it.path == d.note.path }
            selected = if (from < 0) (if (direction > 0) 0 else rows.lastIndex) else (from + direction).mod(rows.size)
            navigation.launch { list.show(selected) }
        }
    }, submit = { if (d.query.isNotBlank() || selected >= 0) accept = d.query to d.searchPage },
        escape = d::closePanel, chosen = rows.getOrNull(selected)?.let { it.title + "\n" + it.parent }.orEmpty().trim()) {
            if (d.query.isNotEmpty()) Action(tr("Clear search"), Icons.Default.Close) { d.search("") }
            else IconButton({ d.refreshFiles() }, enabled = !d.indexing) { Icon(Icons.Default.Refresh, tr("Refresh")) }
    }
    Waiting(d.indexing || d.searchLoading)
    if (searching) {
        val error = d.searchError
        if (error != null) {
            Text(error, color = MaterialTheme.colorScheme.error)
            TextButton({ d.search(query) }) { Text(tr("Retry")) }
        } else if (hits.isNotEmpty()) Text(page.found(hits.size, next != null),
            Modifier.padding(top = 10.dp).semantics { heading(); liveRegion = LiveRegionMode.Polite },
            style = MaterialTheme.typography.labelLarge, color = MaterialTheme.colorScheme.onSurfaceVariant)
        if (error == null && (page.previous != null || next != null)) {
            Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                TextButton({ page.previous?.let(d::turnPage) }, enabled = page.previous != null) { Text(tr("Previous")) }
                Text(page.range(hits.size),
                    Modifier.weight(1f), style = MaterialTheme.typography.labelLarge)
                TextButton({ next?.let(d::turnPage) }, enabled = next != null) { Text(tr("Next")) }
            }
        }
    }
    var previous by remember { mutableStateOf(query to page) }
    var revealed by remember(d.vaultName) { mutableStateOf("") }
    LaunchedEffect(query, page, d.restoreList, rows, d.note.path) {
        if (rows.isEmpty()) return@LaunchedEffect
        val restore = d.restoreList
        val path = d.note.path
        if (restore?.sheet == sheet && query == restore.query && page === restore.page) {
            val anchor = rows.indexOfFirst { it.path == restore.anchor }
            list.scrollToItem(if (anchor >= 0) anchor else restore.top.coerceIn(rows.indices), restore.offset)
            revealed = path
            if (d.restoreList === restore) d.restoreList = null
        } else {
            if (previous.first != query || previous.second !== page) {
                revealed = ""
                list.scrollToItem(0)
            }
            // The whole list shows the row of the note that is open. One in a closed folder has none.
            if (!searching && restore == null && revealed != path) {
                val at = rows.indexOfFirst { it.path == path }
                if (at >= 0 || d.collapsedFolders.any { path.startsWith("$it/") }) revealed = path
                withFrameNanos { }
                if (at >= 0) {
                    if (list.layoutInfo.visibleItemsInfo.none { it.index == at }) list.scrollToItem((at - 3).coerceAtLeast(0))
                    list.show(at)
                }
            }
        }
        previous = query to page
    }
    fun choose(row: Entry, newTab: Boolean = false) {
        if (!searching) selected = -1
        if (row.folder) { d.toggleFolder(row.path); return }
        if (row.hidden > 0) { d.showAttachments(true); return }
        if (row.attachment) { d.openAttachment(row.path); return }
        val top = list.firstVisibleItemIndex
        open(row.path, SearchPosition(query, page, top, list.firstVisibleItemScrollOffset, sheet,
            rows.getOrNull(top)?.path), newTab)
    }
    // Enter may arrive before a short query finishes. Wait only for this query and page.
    LaunchedEffect(accept, d.searchLoading, d.indexing, rows, page, query) {
        val requested = accept ?: return@LaunchedEffect
        if (d.searchLoading || d.indexing) return@LaunchedEffect
        accept = null
        if (d.searchError == null && requested.first == query && requested.second === page) {
            val row = rows.getOrNull(selected) ?: return@LaunchedEffect
            choose(row)
            // The keys go on in the text.
            if (!row.folder && row.hidden == 0 && !row.attachment) d.focusText()
        }
    }
    if (!searching && d.emptyVault) EmptyVault(d)
    val nothing = searching && d.searchError == null && !d.indexing && hits.isEmpty()
    // The gesture below keeps its first look at this, so it stays the same one for every vault.
    var moving by remember { mutableStateOf<Moving?>(null) }
    val shown by rememberUpdatedState(rows)
    val still by rememberUpdatedState(searching)
    // The list beside the text lies in the same window. Dragged into the text, a file becomes a link there.
    var corner by remember { mutableStateOf(Offset.Zero) }
    fun overText(load: Moving): Offset? {
        if (sheet || load.entry.folder || d.mode == Mode.READ || !editor.isAttachedToWindow || !editor.isEnabled) return null
        val place = IntArray(2)
        editor.getLocationInWindow(place)
        val at = Offset(corner.x + load.across - place[0], corner.y + load.at - place[1])
        return at.takeIf { it.x >= 0 && it.y >= 0 && it.x < editor.width && it.y < editor.height }
    }
    /** The folder under the pointer, or the one that the note under it is in. Below the list it is the vault itself. */
    fun aim(load: Moving) {
        load.inText = overText(load) != null
        if (load.inText) { load.folder = null; return }
        val under = list.rowAt(load.at)?.let { shown.getOrNull(it) }
        val folder = if (under == null) "" else if (under.folder) under.path else under.parent
        load.folder = folder.takeIf { movable(load.entry, it) }
    }
    val edge = with(LocalDensity.current) { 48.dp.toPx() }
    LaunchedEffect(moving) {
        val load = moving ?: return@LaunchedEffect
        // Near an edge the list goes on by itself.
        while (true) {
            withFrameNanos { }
            val step = if (load.inText) 0f else if (load.at < edge) -edge / 6 else if (load.at > list.layoutInfo.viewportSize.height - edge) edge / 6 else 0f
            if (step != 0f && list.scrollBy(step) != 0f) aim(load)
        }
    }
    Box(Modifier.fillMaxSize().padding(top = 8.dp).onGloballyPositioned { corner = it.positionInWindow() }) {
        LazyColumn(Modifier.fillMaxSize().movesRows(list, take = { index ->
            val entry = shown.getOrNull(index)
            if (still || d.busy || entry == null || entry.hidden > 0) false else { moving = Moving(entry); true }
        }, move = { at -> moving?.let { it.at = at.y; it.across = at.x; aim(it) } }, drop = { dropped ->
            val load = moving
            moving = null
            val place = if (dropped && load != null) overText(load) else null
            val folder = load?.folder
            if (place != null && load != null) editor.drop(linkTo(load.entry.path), place.x, place.y)
            else if (dropped && folder != null) d.rename(childPath(folder, load.entry.name), load.entry.path, load.entry.folder)
        }), state = list) {
            items(rows, key = { it.path }) { row ->
                EntryRow(d, row, searching, suggested = rows.getOrNull(selected) == row,
                    moving = moving != null, target = row.folder && moving?.folder == row.path,
                    open = { choose(row, it) }, request = { d.asking = row to it })
            }
        }
        if (nothing) EmptyPlace(tr("No results"), Modifier.fillMaxSize())
        moving?.let { load ->
            val folder = load.folder
            Surface(Modifier.align(Alignment.BottomCenter).padding(8.dp), shape = MaterialTheme.shapes.medium,
                color = MaterialTheme.colorScheme.primary) {
                Text(if (load.inText) tr("Insert link") else if (folder == null) load.entry.title else tr("Move to {0}", folder.ifEmpty { tr("Vault root") }),
                    Modifier.padding(horizontal = 14.dp, vertical = 8.dp), maxLines = 1, overflow = TextOverflow.Ellipsis)
            }
        }
    }
}

/** What "Open note" offers for a typed text, and the name of the note that can be made of it. */
private class Choices(val typed: String, val listed: Boolean, val paths: List<String>, val name: String?)

/** Goes to a note by its name. A name that no note has makes one. */
@Composable
internal fun ColumnScope.OpenNote(d: Desk) {
    var query by rememberSaveable { mutableStateOf("") }
    val focus = remember { FocusRequester() }
    val aliases by produceState(emptyMap<String, List<String>>(), d.vaultName) { value = d.aliases() }
    val recent = remember { d.recentPaths }
    val notes = d.notePaths
    val listed = d.listed
    val offer by produceState<Choices?>(null, query, notes, aliases, listed) {
        value = withContext(Dispatchers.Default) {
            Choices(query, listed, openChoices(query, recent, notes, aliases), if (listed) nameToCreate(query, notes, aliases) else null)
        }
    }
    val found = offer?.paths.orEmpty()
    val name = offer?.name
    var selected by remember(offer?.typed) { mutableIntStateOf(0) }
    val rows = found.size + if (name != null) 1 else 0
    fun choose(at: Int) {
        if (d.busy) return
        val path = found.getOrNull(at)
        if (path != null) d.visit(path) else if (name != null) d.createNote(name)
    }
    // Enter can come before the answer to the last letter.
    var accept by remember { mutableStateOf<String?>(null) }
    LaunchedEffect(accept, offer) {
        val typed = accept ?: return@LaunchedEffect
        val now = offer
        if (now == null || now.typed != typed || !now.listed) return@LaunchedEffect
        accept = null
        choose(selected)
        d.focusText()
    }
    PanelTitle(tr("Open note"), d::closePanel)
    LaunchedEffect(Unit) { focus.requestFocus() }
    val list = rememberLazyListState()
    LaunchedEffect(selected, offer) {
        if (rows > 0) list.show(selected)
    }
    ResultField(tr("Note name or alias"), query, { query = it }, focus,
        step = { if (rows > 0) selected = (selected + it).mod(rows) }, submit = { accept = query }, escape = d::leavePanel,
        chosen = found.getOrNull(selected)?.let { Entry(it).title + "\n" + Entry(it).parent }?.trim()
            ?: name?.let { tr("Create “{0}”", it) }.orEmpty()) {
        if (query.isNotEmpty()) Action(tr("Clear search"), Icons.Default.Close) { query = "" }
    }
    Waiting(d.busy || !d.listed)
    @Composable fun row(title: String, subtitle: String, at: Int) = Column(Modifier.reach(8.dp).fillMaxWidth()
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
        if (name != null) item { row(tr("Create “{0}”", name), "", found.size) }
        else if (found.isEmpty() && offer?.listed == true) item {
            EmptyPlace(if (d.emptyVault) tr("No notes yet. Start writing: the first line becomes the name of the note.") else tr("No results"),
                Modifier.fillParentMaxSize())
        }
    }
}

@Composable
internal fun ColumnScope.NotePicker(d: Desk, editor: NativeEditor) {
    val template = d.panel == Panel.TEMPLATES
    val paths = if (template) d.templates else d.bookmarks
    var query by rememberSaveable(d.panel) { mutableStateOf("") }
    PanelTitle(if (template) tr("Insert template") else tr("Bookmarks"), d::closePanel)
    if (paths.size > 1) SearchBox(tr("Search notes"), query) { query = it }
    val rows = namesFor(paths, if (paths.size > 1) query else "", ::noteName)
    if (d.busy || !template && d.indexing) LinearProgressIndicator(Modifier.fillMaxWidth())
    else if (template && d.templatesNowhere) {
        Column(Modifier.weight(1f).fillMaxWidth().padding(24.dp), horizontalAlignment = Alignment.CenterHorizontally,
            verticalArrangement = Arrangement.spacedBy(12.dp, Alignment.CenterVertically)) {
            Text(tr("No template folder is set."), color = MaterialTheme.colorScheme.onSurfaceVariant)
            Button({ d.showSetting("Templates folder") }) { Text(tr("Choose a folder…")) }
        }
        return
    } else if (rows.isEmpty()) {
        EmptyPlace(when {
            paths.isNotEmpty() -> tr("No results")
            template -> tr("No templates.")
            else -> tr("No bookmarks yet. Choose “Add bookmark” in the menu of a note.")
        }, Modifier.weight(1f).fillMaxWidth())
        return
    }
    LazyColumn(Modifier.weight(1f)) {
        items(rows, key = { it }) { path ->
            val entry = Entry(path)
            Item(entry.title, entry.parent, newTab = if (template) null else ({ d.go(path) })) {
                if (!template) d.visit(path)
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
        item(tr("Copy link")) { context.copyText(noteName(path), linkTo(path)) }
        item(tr("Rename…")) { d.asking = Entry(path) to FileAction.RENAME }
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
    val unnamed = d.unnamedTab
    LaunchedEffect(tabs, d.note.path, unnamed) {
        val at = if (unnamed) tabs.size else tabs.indexOf(d.note.path)
        // The row knows its tabs only after it was laid out with them.
        withFrameNanos { }
        if (at >= 0) state.show(at)
    }
    val content: LazyListScope.() -> Unit = {
        items(tabs, key = { it }) { path ->
            val active = d.note.path == path
            val color = MaterialTheme.colorScheme
            var menu by remember { mutableStateOf(false) }
            val pinned = path in d.pinned
            Row((if (vertical) Modifier.reach(12.dp).fillMaxWidth() else Modifier.widthIn(max = 200.dp).followsMouse(d, path, state))
                .background(if (active) color.primaryContainer else Color.Transparent, MaterialTheme.shapes.small),
                verticalAlignment = Alignment.CenterVertically) {
                if (pinned) Icon(painterResource(R.drawable.pin), tr("Pinned"),
                    Modifier.padding(start = 8.dp).size(16.dp), tint = color.primary)
                Column(Modifier.weight(1f, fill = vertical).opensMenu(path) { menu = true }.combinedClickable(
                    onLongClickLabel = tr("Options for {0}", noteName(path)), onLongClick = { menu = true }, onClick = {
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
                    if (vertical) Action(tr("Options for {0}", noteName(path)), Icons.Default.MoreVert) { menu = true }
                    if (menu) TabMenu(d, path) { menu = false }
                }
                IconButton(onClick = { d.closeTab(path) }) {
                    Icon(Icons.Default.Close, tr("Close {0}", noteName(path)), Modifier.size(18.dp))
                }
            }
        }
        if (unnamed) item {
            val color = MaterialTheme.colorScheme
            val title = tr("New note")
            Row((if (vertical) Modifier.reach(12.dp).fillMaxWidth() else Modifier.widthIn(max = 200.dp))
                .background(color.primaryContainer, MaterialTheme.shapes.small),
                verticalAlignment = Alignment.CenterVertically) {
                Box(Modifier.weight(1f, fill = vertical).clickable { d.closePanel() }.semantics { selected = true }
                    .heightIn(min = 48.dp).padding(start = 12.dp), contentAlignment = Alignment.CenterStart) {
                    Text(title, maxLines = 1, overflow = TextOverflow.Ellipsis, color = color.primary, fontWeight = FontWeight.Medium)
                }
                IconButton(onClick = { d.closeTab() }) {
                    Icon(Icons.Default.Close, tr("Close {0}", title), Modifier.size(18.dp))
                }
            }
        }
    }
    if (vertical) {
        PanelTitle(tr("Tabs"), d::closePanel) { Action(tr("New tab"), Icons.Default.Add) { d.go() } }
        LazyColumn(state = state, content = content)
    } else Row(verticalAlignment = Alignment.CenterVertically) {
        LazyRow(Modifier.weight(1f, fill = false), state = state, contentPadding = PaddingValues(horizontal = 8.dp), content = content)
        Action(tr("New tab"), Icons.Default.Add) { d.go() }
    }
}
