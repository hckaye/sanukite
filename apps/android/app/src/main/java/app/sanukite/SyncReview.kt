package app.sanukite

import android.text.format.Formatter
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.CancellationException
import org.json.JSONObject

// A saved credential alone does not establish that the first transfer was approved.
enum class SyncGate {
    CHECKING, REVIEW, READY;

    companion object {
        fun from(data: JSONObject): SyncGate {
            if (data.opt("linked") != true) return CHECKING
            return when (data.opt("review")) {
                true -> REVIEW
                false -> READY
                else -> CHECKING
            }
        }
    }
}

fun destinationLabel(provider: String, target: String): String {
    val service = when (provider) {
        "" -> "Sanukite Server"
        "official" -> "Sanukite Sync"
        else -> providerLabels[provider] ?: tr("External services")
    }
    if (target.isBlank()) return service
    val label = if (provider == "official") tr("Vault {0}", target.removePrefix("Vault ")) else target
    return "$service · $label"
}

// The one-use token only lives in the active review sheet. Never put it in saved state.
class SyncPreview(data: JSONObject, val generation: Int) {
    val token = requireNotNull(data.opt("token") as? String).also { require(it.isNotBlank()) }
    val localCount = data.getInt("localCount")
    val localBytes = data.getLong("localBytes")
    val remoteCount = data.getInt("remoteCount")
    val remoteBytes = data.getLong("remoteBytes")
    val overlap = data.getInt("overlap")
    val samples = data.getJSONArray("samples").strings()
    val action = when (data.getString("action")) {
        "create" -> tr("Upload this device’s files to the empty destination.")
        "open" -> tr("Download files from the destination to this device.")
        "merge" -> tr("Merge files on this device and the destination.")
        else -> error(tr("Couldn’t determine how to sync."))
    }
}

class SyncDetails(data: JSONObject) {
    val gate = SyncGate.from(data)
    val pending = data.getInt("pending")
    val conflicts = data.getInt("conflicts")
    val missing = data.optInt("missing")
    val total = data.getInt("total")
    val items = data.getJSONArray("items").objects().map { Item(it) }
    val outside = data.optJSONObject("outside")?.takeIf { it.getInt("total") > 0 }?.let { Outside(it) }
    /** Files that never sync. The core words all of it. */
    class Outside(data: JSONObject) {
        val total = data.getInt("total")
        val title = data.getString("title")
        val summary = data.getString("summary")
        val about = data.getString("about")
        val items = data.getJSONArray("items").objects().map { it.getString("path") to it.getString("note") }
    }
    class Item(data: JSONObject) {
        val path = data.getString("path")
        val bytes = data.getLong("bytes")
        val operation = when (data.getString("operation")) {
            "create" -> tr("Add")
            "update" -> tr("Update")
            "delete" -> tr("Delete")
            "download" -> tr("Download")
            else -> tr("Change")
        }
        val reason = when (data.getString("reason")) {
            "pending" -> tr("Pending upload")
            "conflict" -> tr("Conflict")
            "draft" -> tr("Draft pending review")
            else -> tr("Needs review")
        }
        private val note = data.optString("note")
        // A file that sync leaves out has an explanation from the core in place of an operation.
        val summary = note.ifEmpty { "$operation　$reason" }
    }
}

@Composable private fun Volume(label: String, count: Int, bytes: Long) {
    Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        Text(label, Modifier.weight(1f), style = MaterialTheme.typography.bodyMedium)
        Text(tr("{0} · {1}", count, Formatter.formatShortFileSize(LocalContext.current, bytes)),
            style = MaterialTheme.typography.titleSmall)
    }
}

@Composable fun SyncReview(d: Desk) {
    var attempt by remember { mutableIntStateOf(0) }
    var preview by remember { mutableStateOf<SyncPreview?>(null) }
    var failed by remember { mutableStateOf(false) }
    LaunchedEffect(d.vaultName, attempt) {
        preview = null
        failed = false
        try { preview = d.previewSync() }
        catch (cancel: CancellationException) { throw cancel }
        catch (_: Exception) { failed = true }
    }
    Column(Modifier.fillMaxSize().padding(vertical = 12.dp), verticalArrangement = Arrangement.spacedBy(12.dp)) {
        Text(tr("Review sync"), style = MaterialTheme.typography.titleLarge)
        val result = preview
        Column(Modifier.weight(1f).verticalScroll(rememberScrollState()),
            verticalArrangement = Arrangement.spacedBy(12.dp)) {
            Text(d.syncTarget, style = MaterialTheme.typography.titleMedium, color = MaterialTheme.colorScheme.primary)
            if (result != null) {
                Text(result.action)
                Surface(shape = MaterialTheme.shapes.medium, color = MaterialTheme.colorScheme.surfaceContainer) {
                    Column(Modifier.padding(16.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
                        Volume(tr("Device · {0}", d.vaultName), result.localCount, result.localBytes)
                        Volume(tr("Destination"), result.remoteCount, result.remoteBytes)
                        if (d.provider == "official") Text(tr("Includes encrypted data and deletion records."),
                            style = MaterialTheme.typography.bodySmall)
                    }
                }
                if (result.overlap > 0) {
                    Text(tr("Matching names ({0})", result.overlap), style = MaterialTheme.typography.titleSmall)
                    Text(tr("Files with the same path but different contents will be kept as conflicts."))
                }
                result.samples.forEach { Text(it, style = MaterialTheme.typography.bodyMedium) }
                if (result.overlap > result.samples.size) Text(tr("{0} more", result.overlap - result.samples.size))
            } else if (failed) {
                Text(tr("Couldn’t load files. Check your connection and sign-in."), color = MaterialTheme.colorScheme.error)
            } else {
                LinearProgressIndicator(Modifier.fillMaxWidth())
                Text(tr("Checking files…"))
            }
            if (d.problem.isNotEmpty()) Text(d.problem, color = MaterialTheme.colorScheme.error)
            if (failed || result != null) TextButton({
                d.problem = ""
                preview = null
                attempt++
            }, enabled = !d.busy) { Text(tr("Refresh")) }
        }
        Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.SpaceBetween) {
            TextButton({ d.panel = Panel.SYNC }, enabled = !d.busy) { Text(tr("Later")) }
            Button({ result?.let(d::approveSync) }, enabled = result != null && !d.busy) { Text(tr("Start sync")) }
        }
    }
}

@Composable fun SyncSummary(d: Desk) {
    var details by remember(d.vaultName) { mutableStateOf<SyncDetails?>(null) }
    var refresh by remember { mutableIntStateOf(0) }
    var failed by remember { mutableStateOf(false) }
    var disconnect by remember { mutableStateOf(false) }
    var deletion by remember { mutableStateOf(false) }
    var expanded by remember { mutableStateOf(false) }
    var left by remember { mutableStateOf(false) }
    LaunchedEffect(d.vaultName, d.syncRevision, refresh) {
        failed = false
        try { details = d.syncDetails() }
        catch (cancel: CancellationException) { throw cancel }
        catch (_: Exception) { details = null; failed = true }
    }
    Text(d.syncTarget, style = MaterialTheme.typography.titleMedium)
    val state = details
    val available = !d.busy && !d.syncRunning
    if (d.syncGate == SyncGate.REVIEW || state?.gate == SyncGate.REVIEW) {
        Text(tr("No files will be transferred until you approve."))
        Button({ d.openSyncReview() }, enabled = available) { Text(tr("Review sync")) }
    } else {
        Button({ d.problem = ""; d.sync() }, enabled = available) {
            Text(if (d.syncGate == SyncGate.READY) tr("Sync now") else tr("Check connection"))
        }
    }
    if (d.syncRunning || (state == null && !failed)) LinearProgressIndicator(Modifier.fillMaxWidth())
    if (d.backgroundSync || d.canTransfer && state?.gate == SyncGate.READY) {
        Row(Modifier.fillMaxWidth().heightIn(min = 48.dp)
            .toggleable(d.backgroundSync, role = Role.Switch) { d.changeBackgroundSync(it) },
            verticalAlignment = Alignment.CenterVertically) {
            Text(tr("Background sync"), Modifier.weight(1f))
            Switch(d.backgroundSync, onCheckedChange = null)
        }
    }
    if (failed) Text(tr("Can’t check sync status."), color = MaterialTheme.colorScheme.error)
    if (state != null) {
        Text(tr("Pending: {0} · Conflicts: {1}", state.pending, state.conflicts))
        if (state.total > 0) {
            TextButton({ expanded = !expanded }) {
                Text(if (expanded) tr("Hide details") else tr("Files awaiting sync ({0})", state.total))
            }
            if (expanded) {
                val context = LocalContext.current
                if (state.total > state.items.size) Text(tr("Showing the first {0}", state.items.size))
                LazyColumn(Modifier.fillMaxWidth().heightIn(max = 300.dp)) {
                    items(state.items) { item ->
                        Column(Modifier.padding(vertical = 8.dp)) {
                            Text(item.path, style = MaterialTheme.typography.bodyMedium)
                            Text(item.summary + "　" + Formatter.formatShortFileSize(context, item.bytes),
                                style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                        }
                        HorizontalDivider()
                    }
                }
            }
        }
        state.outside?.let { outside ->
            TextButton({ left = !left }) { Text(outside.title) }
            if (left) {
                Text(outside.about, style = MaterialTheme.typography.bodySmall)
                Text(outside.summary)
                if (outside.total > outside.items.size) Text(tr("Showing the first {0}", outside.items.size))
                LazyColumn(Modifier.fillMaxWidth().heightIn(max = 300.dp)) {
                    items(outside.items) { (path, note) ->
                        Column(Modifier.padding(vertical = 8.dp)) {
                            Text(path, style = MaterialTheme.typography.bodyMedium)
                            Text(note, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                        }
                        HorizontalDivider()
                    }
                }
            }
        }
        if (state.conflicts > 0) Button({ d.conflicts() }, enabled = available) { Text(tr("Review conflicts")) }
        if (state.missing > 0) TextButton({ deletion = true }, enabled = available) {
            Text(tr("Delete missing files ({0})…", state.missing))
        }
        if (deletion) AlertDialog(onDismissRequest = { deletion = false },
            title = { Text(tr("Delete missing files ({0})…", state.missing)) },
            text = { Text(tr("These files are no longer in this folder. Delete them from the sync destination and your other devices as well? This device keeps the last versions in its history.")) },
            confirmButton = { TextButton({ deletion = false; d.deleteMissing(state.missing) }, enabled = available) { Text(tr("Delete")) } },
            dismissButton = { TextButton({ deletion = false }) { Text(tr("Cancel")) } })
    }
    TextButton({ refresh++ }, enabled = available) { Text(tr("Refresh")) }
    if (d.provider.isNotEmpty()) TextButton({ d.refreshOAuth() }, enabled = available) { Text(tr("Refresh sign-in")) }
    if (d.provider == "official" && d.canTransfer && state?.gate == SyncGate.READY) ClearSyncHistory(d, available)
    TextButton({ disconnect = true }, enabled = available && state != null) { Text(tr("Disconnect")) }
    if (disconnect && state != null) AlertDialog(onDismissRequest = { disconnect = false },
        title = { Text(tr("Disconnect sync?")) },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                Text(d.syncTarget)
                Text(tr("Pending uploads: {0}. Files will remain on this device and at the destination.", state.pending))
                Text(when (d.provider) {
                    "official" -> tr("Your subscription continues. Cancel auto-renewal with the store. Cloud data is deleted 30 days after expiry.")
                    "" -> tr("To revoke device access, remove this device on the server too.")
                    else -> tr("You can revoke access in the provider’s settings.")
                })
            }
        },
        confirmButton = { TextButton({ disconnect = false; d.unlink(state.pending) }, enabled = available) { Text(tr("Disconnect")) } },
        dismissButton = { TextButton({ disconnect = false }) { Text(tr("Cancel")) } })
    HorizontalDivider()
}
