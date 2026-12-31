package app.sanukite

import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import java.io.IOException

private const val PAGES = "https://github.com/hckaye/sanukite/blob/main/"
private const val NOTICES = "THIRD-PARTY-NOTICES.txt"

internal fun Desk.openManual() = openWeb(PAGES + "docs/mobile-build.md#android")

@Composable
internal fun ColumnScope.Shortcuts(d: Desk) {
    var query by rememberSaveable { mutableStateOf("") }
    PanelTitle(tr("Keyboard shortcuts"), d::closePanel)
    SearchBox(tr("Search shortcuts"), query) { query = it }
    val words = query.trim().lowercase().split(' ').filter { it.isNotEmpty() }
    val lines = shortcutLines().filter { (label, keys) -> words.all { it in "$label $keys".lowercase() } }
    if (lines.isEmpty()) Hint(tr("No matches"))
    LazyColumn(Modifier.weight(1f)) {
        items(lines) { (label, keys) ->
            // A screen reader says the name and its keys together.
            Row(Modifier.fillMaxWidth().padding(vertical = 10.dp).semantics(mergeDescendants = true) {},
                horizontalArrangement = Arrangement.spacedBy(12.dp), verticalAlignment = Alignment.CenterVertically) {
                Text(label, Modifier.weight(1f))
                Text(keys, Modifier.weight(1f), color = MaterialTheme.colorScheme.onSurfaceVariant)
            }
            HorizontalDivider()
        }
    }
}

@Composable
internal fun About(d: Desk) {
    PanelTitle(tr("About Sanukite"), d::closePanel)
    Text(tr("Version {0}", BuildConfig.VERSION_NAME))
    Text(tr("Notes stay on your devices as Markdown files. Sync is used only when you set it up."))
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
