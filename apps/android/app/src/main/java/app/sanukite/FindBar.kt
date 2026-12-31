package app.sanukite

import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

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
    var matchCase by remember { mutableStateOf(false) }
    var confirmAll by remember { mutableStateOf(false) }
    val replacing = d.replaceOpen && d.mode != Mode.READ
    val revision = d.revision
    var match by remember(query, from, matchCase, revision) { mutableStateOf<TextMatch?>(null) }
    LaunchedEffect(Unit) { focus.requestFocus() }
    DisposableEffect(editor) { onDispose { editor.clearMatch() } }
    LaunchedEffect(query, matchCase, from, d.findRevision, d.display) {
        editor.clearMatch()
        if (query.isEmpty() || editor.composing || !d.textReady) return@LaunchedEffect
        val source = d.source
        val term = query
        val start = from
        val exact = matchCase
        val hit = withContext(Dispatchers.Default) { findText(source, term, start, exact) }
        if (revision != d.revision || !d.textReady) return@LaunchedEffect
        match = hit
        if (hit != null) editor.showMatch(revision, hit.start, hit.start + term.length)
    }
    var taken by remember(query) { mutableIntStateOf(d.findSteps) }
    LaunchedEffect(d.findSteps, match) {
        val found = match ?: return@LaunchedEffect
        val step = d.findSteps.compareTo(taken)
        if (step == 0) return@LaunchedEffect
        taken += step
        from = if (step > 0) found.next else found.previous
    }
    val selected = match
    val count = selected?.count ?: 0
    Column(Modifier.padding(start = 10.dp, end = 6.dp, bottom = 6.dp)) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            OutlinedTextField(query, { query = it; from = 0 },
                Modifier.weight(1f).focusRequester(focus), singleLine = true,
                label = { Text(tr("Find in note")) },
                keyboardOptions = KeyboardOptions(imeAction = ImeAction.Search),
                keyboardActions = KeyboardActions(onSearch = { selected?.let { from = it.next } }))
            if (query.isNotEmpty()) Text((selected?.number ?: 0).toString() + "/" + count,
                Modifier.padding(start = 4.dp).semantics { liveRegion = LiveRegionMode.Polite }, style = MaterialTheme.typography.labelSmall)
            IconButton({ selected?.let { from = it.previous } }, enabled = count > 0) {
                Icon(Icons.Default.KeyboardArrowUp, tr("Previous match"))
            }
            IconButton({ selected?.let { from = it.next } }, enabled = count > 0) {
                Icon(Icons.Default.KeyboardArrowDown, tr("Next match"))
            }
            Action(tr("Close"), Icons.Default.Close) { d.findOpen = false }
        }
        if (replacing) {
            OutlinedTextField(replacement, { replacement = it }, Modifier.fillMaxWidth().padding(end = 6.dp),
                label = { Text(tr("Replace with")) }, singleLine = true)
        }
        Row(Modifier.horizontalScroll(rememberScrollState()), verticalAlignment = Alignment.CenterVertically) {
            FilterChip(matchCase, { matchCase = !matchCase }, label = { Text("Aa") },
                modifier = Modifier.semantics { contentDescription = tr("Match case") })
            if (d.mode != Mode.READ) TextButton({ d.replaceOpen = !d.replaceOpen }) {
                Text(if (replacing) tr("Find only") else tr("Replace…"))
            }
            if (replacing) {
                TextButton({
                    if (selected != null && editor.replaceMatch(revision, selected.start, selected.start + query.length, replacement))
                        from = selected.start + replacement.length
                }, enabled = count > 0) { Text(tr("Replace")) }
                TextButton({ confirmAll = true }, enabled = count > 0) { Text(tr("Replace all")) }
            }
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
                    val term = query
                    val inserted = replacement
                    val sensitive = matchCase
                    scope.launch {
                        val updated = withContext(Dispatchers.Default) {
                            val length = source.length + (inserted.length - term.length).toLong() * count
                            if (length > MAX_FOLDER_FILE) null
                            else source.replace(term, inserted, ignoreCase = !sensitive)
                                .takeIf { it.toByteArray().size <= MAX_FOLDER_FILE }
                        }
                        if (updated == null) d.problem = tr("The updated note exceeds 50 MiB.")
                        else if (editor.replaceMatch(revision, 0, source.length, updated)) from = 0
                    }
                }) { Text(tr("Replace all")) }
            })
    }
}
