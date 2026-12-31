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
import androidx.compose.runtime.saveable.rememberSaveable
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
    DisposableEffect(editor) {
        onDispose {
            editor.clearMatch()
            // The field leaves with the focus. The text takes it back.
            if (d.panel == Panel.CLOSED) editor.requestFocus()
        }
    }
    LaunchedEffect(wanted, from, d.findRevision, d.display) {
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
        if (hit != null) editor.showMatch(revision, hit.start, hit.end)
    }
    var taken by remember(wanted) { mutableIntStateOf(d.findSteps) }
    LaunchedEffect(d.findSteps, match) {
        val found = match ?: return@LaunchedEffect
        val step = d.findSteps.compareTo(taken)
        if (step == 0) return@LaunchedEffect
        taken += step
        from = if (step > 0) found.next else found.previous
    }
    val selected = match
    val count = known?.count ?: 0
    Column(Modifier.padding(start = 10.dp, end = 6.dp, bottom = 6.dp)) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            OutlinedTextField(query, { query = it; from = 0 },
                Modifier.weight(1f).focusRequester(focus), singleLine = true,
                label = { Text(tr("Find in note")) },
                keyboardOptions = KeyboardOptions(imeAction = ImeAction.Search),
                keyboardActions = KeyboardActions(onSearch = { selected?.let { from = it.next } }))
            if (query.isNotEmpty()) Text((known?.number ?: 0).toString() + "/" + count,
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
        if (failure.isNotEmpty()) Text(failure, Modifier.semantics { liveRegion = LiveRegionMode.Polite },
            color = MaterialTheme.colorScheme.error, style = MaterialTheme.typography.bodySmall)
        Row(Modifier.horizontalScroll(rememberScrollState()), verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            Chip(matchCase, { matchCase = !matchCase; from = 0 }, "Aa",
                Modifier.semantics { contentDescription = tr("Match case") })
            Chip(words, { words = !words; from = 0 }, tr("Whole words"))
            Chip(regex, { regex = !regex; from = 0 }, ".*",
                Modifier.semantics { contentDescription = tr("Regular expression") })
            if (d.mode != Mode.READ) TextButton({ d.replaceOpen = !d.replaceOpen }) {
                Text(if (replacing) tr("Find only") else tr("Replace…"))
            }
            if (replacing) {
                TextButton({
                    val at = selected ?: return@TextButton
                    val source = d.source
                    val value = replacement
                    scope.launch {
                        val inserted = searchText { replacementAt(source, wanted, at.start, value) }.value ?: return@launch
                        if (editor.replaceMatch(revision, at.start, at.end, inserted)) {
                            replaced = true
                            from = at.start + inserted.length
                        }
                    }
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
                    val inserted = replacement
                    scope.launch {
                        val all = searchText {
                            replaceEvery(source, wanted, inserted, MAX_FOLDER_FILE.toInt())
                                ?.takeIf { it.toByteArray().size <= MAX_FOLDER_FILE }
                        }
                        val updated = all.value
                        if (all.problem.isNotEmpty()) d.problem = all.problem
                        else if (updated == null) d.problem = tr("The updated note exceeds 50 MiB.")
                        else if (editor.replaceMatch(revision, 0, source.length, updated)) {
                            from = 0
                            editor.requestFocus()
                        }
                    }
                }) { Text(tr("Replace all")) }
            })
    }
}
