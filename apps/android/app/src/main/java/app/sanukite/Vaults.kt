package app.sanukite

import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Check
import androidx.compose.material.icons.filled.Close
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.DialogProperties

/** Where an opened folder lies. Only the storage of the device tells this in the identifier of a folder. */
internal fun folderPlace(authority: String?, id: String): String? {
    if (authority != "com.android.externalstorage.documents") return null
    val (volume, path) = id.substringBefore(':') to id.substringAfter(':', "")
    return listOf(if (volume == "primary") "" else volume, path).filter { it.isNotEmpty() }.joinToString("/").ifEmpty { null }
}

/** Says what opening a folder means, then lets the person choose one. */
@Composable
internal fun folderOpener(d: Desk): () -> Unit {
    var asking by remember { mutableStateOf(false) }
    val choose = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocumentTree()) {
        if (it != null) d.copyIn(it, live = true)
    }
    if (asking) AlertDialog(onDismissRequest = { asking = false },
        title = { Text(tr("Open folder")) },
        text = { Text(tr("Your storage provider may also sync settings and other files in this folder.")) },
        confirmButton = { TextButton({ asking = false; choose.launch(null) }) { Text(tr("Choose folder")) } },
        dismissButton = { TextButton({ asking = false }) { Text(tr("Cancel")) } })
    return { asking = true }
}

/** The first steps in a vault without notes. Nothing here has to be answered before writing. */
@Composable
internal fun EmptyVault(d: Desk, modifier: Modifier = Modifier) {
    val openFolder = folderOpener(d)
    Column(modifier) {
        Hint(tr("No notes yet. Start writing: the first line becomes the name of the note."))
        Row(Modifier.horizontalScroll(rememberScrollState())) {
            TextButton({ d.receive(Inbox.Blank) }, enabled = !d.busy) { Text(tr("New note")) }
            TextButton(openFolder, enabled = !d.busy) { Text(tr("Open folder…")) }
            if (!d.linked && !d.external) TextButton({ d.panel = Panel.SYNC }) { Text(tr("Set up sync")) }
        }
    }
}

@Composable
internal fun Vault(d: Desk, store: PlayStore) {
    val openFolder = folderOpener(d)
    val choose = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocumentTree()) { if (it != null) d.copyIn(it) }
    val export = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocumentTree()) {
        if (it != null) { d.closePanel(); d.export(it) }
    }
    var creating by remember { mutableStateOf(false) }
    var removed by remember { mutableStateOf(false) }
    PanelTitle(tr("Vaults"), d::closePanel)
    d.vaults.forEach { VaultRow(d, it) }
    if (d.vaults.any { !d.opensFolder(it) })
        Hint(tr("Vaults in this app are deleted together with it. Export a vault to keep a copy."))
    HorizontalDivider()
    Item(tr("Open folder…"), run = openFolder)
    Item(tr("New vault…")) { creating = true }
    if (creating) NewVault(d) { creating = false }
    Item(tr("Import a copy")) { choose.launch(null) }
    if (d.hasTree) Item(tr("Import last folder again")) { d.copyIn() }
    if (d.exported == null) Item(tr("Export vault…")) { export.launch(null) }
    if (d.hiddenVaults.isNotEmpty()) Item(tr("Vaults removed from the list ({0})", d.hiddenVaults.size)) { removed = !removed }
    if (removed) d.hiddenVaults.sorted().forEach { name ->
        Row(Modifier.fillMaxWidth().heightIn(min = 48.dp), verticalAlignment = Alignment.CenterVertically) {
            VaultWords(d, name)
            TextButton({ d.showVault(name) }) { Text(tr("Put back")) }
        }
    }
    HorizontalDivider()
    Item(tr("HTML apps and source")) { d.listSources() }
    Item(tr("Sync and conflicts"), tr(d.connection)) { d.panel = Panel.SYNC }
    Item(tr("Settings")) { d.panel = Panel.SETTINGS }
    if (store.confirmed && !store.removed && d.official.canShowSponsor) Sponsor()
}

@Composable
private fun VaultRow(d: Desk, name: String) {
    val current = name == d.vaultName
    Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
        Row(Modifier.weight(1f).clickable(enabled = !d.busy) { if (current) d.closePanel() else d.openVault(name) }
            .heightIn(min = 56.dp), verticalAlignment = Alignment.CenterVertically) {
            VaultWords(d, name)
            if (current) Icon(Icons.Default.Check, tr("Current vault"), Modifier.padding(horizontal = 12.dp),
                tint = MaterialTheme.colorScheme.primary)
        }
        if (!current) Action(tr("Remove {0} from the list", d.title(name)), Icons.Default.Close) { d.hideVault(name) }
    }
}

@Composable
private fun RowScope.VaultWords(d: Desk, name: String) {
    Column(Modifier.weight(1f)) {
        Text(d.title(name), maxLines = 2, overflow = TextOverflow.Ellipsis)
        Text(d.place(name), style = MaterialTheme.typography.bodySmall, maxLines = 2, overflow = TextOverflow.Ellipsis,
            color = MaterialTheme.colorScheme.onSurfaceVariant)
    }
}

@Composable
internal fun NewVault(d: Desk, close: () -> Unit) {
    var name by rememberSaveable { mutableStateOf("") }
    val wrong = if (name.isBlank()) null else d.vaultNameProblem(name.trim())
    AlertDialog(onDismissRequest = close, properties = DialogProperties(dismissOnClickOutside = false),
        title = { Text(tr("New vault")) },
        text = {
            OutlinedTextField(name, { name = it }, singleLine = true, label = { Text(tr("Name")) }, isError = wrong != null,
                supportingText = { if (wrong != null) Text(wrong) })
        },
        confirmButton = { TextButton({ d.openVault(name.trim(), true); close() },
            enabled = name.isNotBlank() && wrong == null && !d.busy) { Text(tr("Create")) } },
        dismissButton = { TextButton(close) { Text(tr("Cancel")) } })
}
