package app.sanukite

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import org.json.JSONObject

/** A longer comparison starts folded here, so that the buttons below it can be seen. */
private const val FEW_LINES = 12

/** The beginning of a text that has more [lines] or [letters], or null when it is short. */
internal fun beginning(text: String, lines: Int = FEW_LINES, letters: Int = 2000): String? {
    var at = -1
    for (line in 1..lines) {
        at = text.indexOf('\n', at + 1)
        if (at < 0) break
    }
    var end = minOf(if (at < 0) text.length else at, letters)
    if (text.substring(end).isBlank()) return null
    if (end > 0 && text[end - 1].isHighSurrogate()) end--
    return text.substring(0, end)
}

/** The files that changed on two devices at once. Only those on the screen are laid out. */
@Composable
internal fun ColumnScope.Conflicts(d: Desk) {
    PanelTitle(tr("Sync conflicts"), d::closePanel)
    if (d.busy) LinearProgressIndicator(Modifier.fillMaxWidth())
    LazyColumn(Modifier.fillMaxWidth().weight(1f), contentPadding = PaddingValues(bottom = 40.dp),
        verticalArrangement = Arrangement.spacedBy(8.dp)) {
        if (d.records.isEmpty()) item { Hint(tr("No conflicts. A file that changed on two devices at once waits here.")) }
        if (d.records.size > 1) item { KeepAll(d) }
        items(d.records, key = { it.getString("id") }) { record ->
            Column(Modifier.fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                Conflict(d, record)
                HorizontalDivider()
            }
        }
    }
}
@Composable
private fun KeepAll(d: Desk) {
    var asking by remember { mutableStateOf(false) }
    val title = tr("Keep both for all ({0})", d.records.size)
    TextButton({ asking = true }, enabled = !d.busy) { Text(title) }
    if (asking) AlertDialog(onDismissRequest = { asking = false }, title = { Text(title) },
        text = { Text(tr("This keeps both versions of every file in the list. This device’s version gets a new name next to the other one.")) },
        dismissButton = { TextButton({ asking = false }) { Text(tr("Cancel")) } },
        confirmButton = { TextButton({ asking = false; d.keepAllConflicts() }) { Text(tr("Keep both")) } })
}

/** What differs, and right below it the buttons that decide. The texts as a whole and the field for merging follow when
 *  someone asks for them. */
@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun Conflict(d: Desk, record: JSONObject) {
    val id = record.getString("id")
    Text(noteName(record.getString("path")), fontWeight = FontWeight.Medium)
    fun version(key: String) = if (record.isNull(key)) tr("(deleted)") else record.getString(key)
    val compare = remember(record) { record.optJSONObject("compare")?.let { Comparison(it) } }
    var full by rememberSaveable(id) { mutableStateOf(false) }
    if (compare != null) Differences(compare, FEW_LINES) else Versions(::version)
    val choices = record.getJSONArray("choices").strings()
    val typed = d.merges[id]
    val merged = typed ?: if (record.isNull("local")) version("remote") else version("local")
    // What was typed the last time is there again.
    var byHand by rememberSaveable(id) { mutableStateOf(typed != null) }
    var saving by remember(id) { mutableStateOf<String?>(null) }
    // Those that the screen has no room for go below, where they can be seen.
    FlowRow {
        for (choice in choices) TextButton({
            when (choice) {
                "both" -> d.resolveConflict(id, choice, merged)
                "manual" -> byHand = !byHand
                else -> saving = choice
            }
        }, enabled = !d.busy) {
            Text(when (choice) {
                "both" -> tr("Keep both")
                "local" -> tr("Use this device’s")
                "remote" -> tr("Use the synced one")
                else -> tr("Merge by hand")
            })
        }
    }
    if (byHand && "manual" in choices) {
        // A long text scrolls inside the field, so that the button below it stays near.
        OutlinedTextField(merged, { d.merges.put(id, record.getString("path"), it) }, Modifier.fillMaxWidth(),
            label = { Text(tr("Merge by hand")) }, maxLines = 12)
        Button({ saving = "manual" }, enabled = !d.busy) { Text(tr("Save")) }
    }
    if (compare != null) {
        TextButton({ full = !full }) { Text(tr("Full text")) }
        if (full) Versions(::version)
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
@Composable
private fun Versions(version: (String) -> String) {
    Version(tr("This device"), version("local"))
    Version(tr("Sync destination"), version("remote"))
}
@Composable
private fun Version(title: String, text: String) {
    val shown = remember(text) { withoutFiles(text) }
    val short = remember(shown) { beginning(shown) }
    var whole by rememberSaveable(title) { mutableStateOf(false) }
    Text(title, fontWeight = FontWeight.Bold)
    SelectionContainer {
        Text(if (whole || short == null) shown else short, Modifier.fillMaxWidth()
            .background(MaterialTheme.colorScheme.surfaceContainer).padding(10.dp))
    }
    if (short != null) FoldLines(whole, remember(shown) { shown.trimEnd().count { it == '\n' } + 1 }) { whole = it }
}
