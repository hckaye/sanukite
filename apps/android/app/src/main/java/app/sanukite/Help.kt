package app.sanukite

import android.view.KeyEvent
import androidx.compose.foundation.focusable
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Close
import androidx.compose.material.icons.filled.Refresh
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.input.key.onPreviewKeyEvent
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import java.io.IOException

private const val PAGES = "https://github.com/hckaye/sanukite/blob/main/"
private const val NOTICES = "THIRD-PARTY-NOTICES.txt"

internal fun Desk.openManual() = openWeb(PAGES + "docs/android.md")

/** The keys of every command. Each line changes them, and tells when another command has them. */
@Composable
internal fun ColumnScope.Shortcuts(d: Desk) {
    val prefs = d.preferences
    var query by rememberSaveable { mutableStateOf("") }
    var recording by remember { mutableStateOf<Shortcut?>(null) }
    var problem by remember { mutableStateOf("") }
    fun set(shortcut: Shortcut, keys: List<Chord>, change: (KeyTable) -> KeyTable) {
        recording = null
        val holder = prefs.keys.holder(keys, shortcut)
        problem = when {
            holder != null -> tr("Already assigned to “{0}”", tr(holder.label))
            keys.any { !it.assignable } -> tr("Choose a different shortcut.")
            else -> { prefs.keys(change(prefs.keys)); "" }
        }
    }
    PanelTitle(tr("Keyboard shortcuts"), d::closePanel)
    SearchBox(tr("Search shortcuts"), query) { query = it }
    Text(tr("Press a shortcut, or Backspace to clear"), Modifier.padding(vertical = 4.dp),
        color = MaterialTheme.colorScheme.onSurfaceVariant, style = MaterialTheme.typography.bodySmall)
    if (problem.isNotEmpty()) Text(problem, Modifier.semantics { liveRegion = LiveRegionMode.Assertive },
        color = MaterialTheme.colorScheme.error)
    val words = query.trim().lowercase().split(' ').filter { it.isNotEmpty() }
    val lines = shortcutLines(prefs.keys, d.wide).filter { line -> words.all { it in "${line.label} ${line.keys}".lowercase() } }
    if (lines.isEmpty()) EmptyPlace(tr("No results"), Modifier.weight(1f).fillMaxWidth())
    else LazyColumn(Modifier.weight(1f)) {
        items(lines, key = { it.label }) { line ->
            val shortcut = line.shortcut
            // A screen reader says the name and its keys together.
            Row(Modifier.fillMaxWidth().heightIn(min = 48.dp).semantics(mergeDescendants = true) {},
                horizontalArrangement = Arrangement.spacedBy(12.dp), verticalAlignment = Alignment.CenterVertically) {
                Text(line.label, Modifier.weight(1f))
                if (shortcut == null) Text(line.keys, Modifier.weight(1f), color = MaterialTheme.colorScheme.onSurfaceVariant)
                else if (recording == shortcut) {
                    KeyRecorder({ recording = null }) { keys -> set(shortcut, listOfNotNull(keys)) { it.with(shortcut, keys) } }
                    Action(tr("Cancel"), Icons.Default.Close) { recording = null }
                } else {
                    val keys = line.keys.ifEmpty { tr("Not assigned") }
                    TextButton({ recording = shortcut; problem = "" },
                        Modifier.semantics { contentDescription = tr("{0}: {1}", line.label, keys) }) { Text(keys) }
                    if (prefs.keys.changed(shortcut)) Action(tr("Reset {0}", line.label), Icons.Default.Refresh) {
                        set(shortcut, shortcut.usual) { it.without(shortcut) }
                    }
                }
            }
            HorizontalDivider()
        }
    }
}

/** Takes the next keys instead of doing what they do. Esc leaves the keys as they are. */
@Composable
private fun KeyRecorder(stop: () -> Unit, take: (Chord?) -> Unit) {
    val focus = remember { FocusRequester() }
    LaunchedEffect(Unit) { focus.requestFocus() }
    Text(tr("Press a shortcut"), Modifier.focusRequester(focus).onPreviewKeyEvent {
        val event = it.nativeKeyEvent
        if (event.keyCode == KeyEvent.KEYCODE_BACK) return@onPreviewKeyEvent false
        if (event.action == KeyEvent.ACTION_DOWN && !KeyEvent.isModifierKey(event.keyCode)) when (event.keyCode) {
            KeyEvent.KEYCODE_ESCAPE -> stop()
            KeyEvent.KEYCODE_DEL, KeyEvent.KEYCODE_FORWARD_DEL -> take(null)
            else -> take(Chord.of(event).plain)
        }
        true
    }.focusable(), color = MaterialTheme.colorScheme.primary)
}

@Composable
internal fun About(d: Desk) {
    PanelTitle(tr("About Sanukite"), d::closePanel)
    Text(tr("Version {0}", BuildConfig.VERSION_NAME))
    Text(tr("Notes stay on your devices as Markdown files. Sync and AI are used only when you set them up."))
    Text(tr("The shared core is licensed under the Apache License 2.0. The code of the Android app has terms of its own."))
    Item(tr("Terms of the source code")) { d.openWeb(PAGES + "LICENSE") }
    Item(tr("Licences of the parts")) { d.panel = Panel.LICENCES }
    Item(tr("Manual")) { d.openManual() }
    Item(tr("Keyboard shortcuts")) { d.panel = Panel.SHORTCUTS }
}

/** The list is long, so only the lines in view are laid out. */
@Composable
internal fun ColumnScope.Licences(d: Desk) {
    val context = LocalContext.current
    PanelTitle(tr("Licences of the parts"), d::closePanel)
    val lines by produceState<List<String>?>(null) {
        value = withContext(Dispatchers.IO) {
            try { context.assets.open(NOTICES).bufferedReader().use { it.readLines() } }
            catch (_: IOException) { emptyList() }
        }
    }
    val shown = lines
    if (shown == null) LinearProgressIndicator(Modifier.fillMaxWidth())
    else if (shown.isEmpty()) Hint(tr("This build has no list. Packages of Sanukite contain it."))
    else SelectionContainer(Modifier.weight(1f)) {
        LazyColumn(Modifier.fillMaxSize()) {
            items(shown) { Text(it, style = MaterialTheme.typography.bodySmall) }
        }
    }
}
