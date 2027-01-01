package app.sanukite

import android.view.KeyEvent
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.input.key.onPreviewKeyEvent
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.launch

@Composable
internal fun FindBar(d: Desk, editor: NativeEditor) {
    val focus = remember { FocusRequester() }
    val scope = rememberCoroutineScope()
    var from by remember { mutableIntStateOf(minOf(d.cursor, d.cursorEnd)) }
    var query by remember {
        val end = maxOf(d.cursor, d.cursorEnd)
        mutableStateOf(if (end - from in 1..256 && end <= d.source.length) d.source.substring(from, end) else "")
    }
    var replacement by remember { mutableStateOf("") }
    var matchCase by rememberSaveable { mutableStateOf(false) }
    var words by rememberSaveable { mutableStateOf(false) }
    var regex by rememberSaveable { mutableStateOf(false) }
    val wanted = TextQuery(query, matchCase, words, regex)
    var failure by remember { mutableStateOf("") }
    var confirmAll by remember { mutableStateOf(false) }
    val replacing = d.replaceOpen && d.mode != Mode.READ
    val revision = d.revision
    var match by remember(wanted, from, revision) { mutableStateOf<TextMatch?>(null) }
    // The buttons stay while the next match is looked up. One that goes and comes back has lost the keyboard.
    var known by remember(wanted) { mutableStateOf<TextMatch?>(null) }
    var replaced by remember { mutableStateOf(false) }
    LaunchedEffect(Unit) { focus.requestFocus() }
    // Where the last match left the caret. When it is somewhere else, the person has put it there.
    var left by remember { mutableStateOf<Pair<Int, Int>?>(null) }
    fun caretMoved() = left != d.cursor to d.cursorEnd
    // The same place can be asked for twice.
    var round by remember { mutableIntStateOf(0) }
    /** A changed query goes on from the match that is shown, or from the caret when that was moved since. */
    fun keepPlace() { if (caretMoved()) from = minOf(d.cursor, d.cursorEnd) }
    DisposableEffect(editor) {
        onDispose {
            editor.clearMatch()
            // The field leaves with the focus. The text takes it back, unless it is another one by now that nobody chose.
            if (d.panel == Panel.CLOSED && !d.findLost) editor.requestFocus()
            d.findLost = false
        }
    }
    var written by remember { mutableLongStateOf(d.findRevision) }
    LaunchedEffect(wanted, from, round, d.findRevision, d.display) {
        // Whoever writes in the text keeps the caret there. The next step goes on from it.
        val writes = d.findRevision != written && !replaced && editor.isFocused
        written = d.findRevision
        editor.clearMatch()
        failure = ""
        if (query.isEmpty()) known = null
        if (query.isEmpty() || editor.composing || !d.textReady) return@LaunchedEffect
        val source = d.source
        val start = from
        val found = searchText { findText(source, wanted, start) }
        failure = found.problem
        val hit = found.value
        if (revision != d.revision || !d.textReady) return@LaunchedEffect
        match = hit
        known = hit
        // Nothing is left to replace, so the buttons go. The keys belong to the text again.
        if (hit == null && replaced) editor.requestFocus()
        replaced = false
        if (hit != null && !writes) {
            editor.showMatch(revision, hit.start, hit.end)
            left = d.cursor to d.cursorEnd
        }
    }
    fun step(found: TextMatch, back: Boolean) {
        if (!caretMoved()) { from = if (back) found.previous else found.next; return }
        val source = d.source
        val caret = minOf(d.cursor, d.cursorEnd)
        scope.launch {
            val near = searchText { findText(source, wanted, caret) }.value ?: return@launch
            from = if (back) near.previous else near.start
            round++
        }
    }
    var taken by remember(wanted) { mutableIntStateOf(d.findSteps) }
    LaunchedEffect(d.findSteps, match) {
        val found = match ?: return@LaunchedEffect
        val way = d.findSteps.compareTo(taken)
        if (way == 0) return@LaunchedEffect
        taken += way
        step(found, back = way < 0)
    }
    val selected = match
    fun replace() {
        val at = selected ?: return
        // Nothing is replaced that is not shown.
        if (caretMoved()) { step(at, back = false); return }
        val source = d.source
        val value = replacement
        scope.launch {
            val inserted = searchText { replacementAt(source, wanted, at.start, value) }.value ?: return@launch
            if (editor.replaceMatch(revision, at.start, at.end, inserted)) {
                replaced = true
                from = at.start + inserted.length
            }
        }
    }
    val backwards = Modifier.onPreviewKeyEvent {
        val event = it.nativeKeyEvent
        val enter = event.keyCode == KeyEvent.KEYCODE_ENTER || event.keyCode == KeyEvent.KEYCODE_NUMPAD_ENTER
        if (!enter || !event.isShiftPressed) return@onPreviewKeyEvent false
        if (event.action == KeyEvent.ACTION_DOWN) selected?.let { found -> step(found, back = true) }
        true
    }
    val count = known?.count ?: 0
    // Beside large letters, the field needs the room of these two. They go to the line below.
    val large = largeText()
    @Composable fun steps() {
        IconButton({ selected?.let { step(it, back = true) } }, enabled = count > 0) {
            Icon(Icons.Default.KeyboardArrowUp, tr("Previous match"))
        }
        IconButton({ selected?.let { step(it, back = false) } }, enabled = count > 0) {
            Icon(Icons.Default.KeyboardArrowDown, tr("Next match"))
        }
    }
    Column(Modifier.padding(start = 20.dp, end = 8.dp, top = 8.dp, bottom = 4.dp)) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            OutlinedTextField(query, { query = it; keepPlace() },
                Modifier.weight(1f).field().focusRequester(focus).then(backwards), singleLine = true,
                placeholder = { FieldName(tr("Find in note")) }, leadingIcon = { Icon(Icons.Default.Search, tr("Find in note")) },
                shape = MaterialTheme.shapes.medium,
                keyboardOptions = KeyboardOptions(imeAction = ImeAction.Search),
                keyboardActions = KeyboardActions(onSearch = { selected?.let { step(it, back = false) } }))
            if (query.isNotEmpty()) Text((known?.number ?: 0).toString() + "/" + count,
                Modifier.padding(start = 4.dp).semantics { liveRegion = LiveRegionMode.Polite }, style = MaterialTheme.typography.labelSmall)
            if (!large) steps()
            Action(tr("Close"), Icons.Default.Close) { d.findOpen = false }
        }
        if (replacing) {
            OutlinedTextField(replacement, { replacement = it }, Modifier.fillMaxWidth().padding(top = 8.dp, end = 12.dp).field().then(backwards),
                placeholder = { FieldName(tr("Replace with")) }, leadingIcon = { Icon(Icons.Default.Edit, tr("Replace with")) },
                shape = MaterialTheme.shapes.medium, singleLine = true,
                keyboardOptions = KeyboardOptions(imeAction = ImeAction.Done),
                keyboardActions = KeyboardActions(onDone = { replace() }))
        }
        if (failure.isNotEmpty()) Text(failure, Modifier.semantics { liveRegion = LiveRegionMode.Polite },
            color = MaterialTheme.colorScheme.error, style = MaterialTheme.typography.bodySmall)
        val row = rememberScrollState()
        Row(Modifier.fades(row, MaterialTheme.colorScheme.surface, across = true).horizontalScroll(row),
            verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            Chip(matchCase, { matchCase = !matchCase; keepPlace() }, "Aa",
                Modifier.semantics { contentDescription = tr("Match case") })
            Chip(words, { words = !words; keepPlace() }, tr("Whole words"))
            Chip(regex, { regex = !regex; keepPlace() }, ".*",
                Modifier.semantics { contentDescription = tr("Regular expression") })
            if (d.mode != Mode.READ) TextButton({ d.replaceOpen = !d.replaceOpen }) {
                Text(if (replacing) tr("Find only") else tr("Replace…"))
            }
            if (replacing) {
                TextButton(::replace, enabled = count > 0) { Text(tr("Replace")) }
                TextButton({ confirmAll = true }, enabled = count > 0) { Text(tr("Replace all")) }
            }
            if (large) steps()
        }
    }
    if (confirmAll && selected != null) {
        AlertDialog(onDismissRequest = { confirmAll = false },
            title = { Text(tr("Replace all matches in this note?")) },
            text = { Text(tr("Matches: {0}", count)) },
            dismissButton = { TextButton({ confirmAll = false }) { Text(tr("Cancel")) } },
            confirmButton = {
                TextButton({
                    confirmAll = false
                    val source = d.source
                    val inserted = replacement
                    // The caret and the page stay at their words.
                    val place = editor.spot()
                    val places = listOf(d.cursor, d.cursorEnd, place?.line ?: 0)
                    scope.launch {
                        val all = searchText {
                            replaceEvery(source, wanted, inserted, MAX_FOLDER_FILE.toInt(), places)
                                ?.takeIf { it.first.toByteArray().size <= MAX_FOLDER_FILE }
                        }
                        val updated = all.value
                        if (all.problem.isNotEmpty()) d.problem = all.problem
                        else if (updated == null) d.problem = tr("The updated note exceeds 50 MiB.")
                        else {
                            val (text, moved) = updated
                            if (editor.replaceMatches(revision, text, moved[0], moved[1], place?.copy(line = moved[2]))) {
                                from = minOf(moved[0], moved[1])
                                editor.requestFocus()
                            }
                        }
                    }
                }) { Text(tr("Replace all")) }
            })
    }
}
