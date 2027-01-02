package app.sanukite

import android.text.format.Formatter
import androidx.activity.compose.BackHandler
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.*
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.launch
import org.json.JSONObject
import java.text.DateFormat
import java.text.NumberFormat
import java.util.Date

data class SyncVersion(val seq: Long, val created: Long, val size: Long)
internal class HistoryCleanup(val name: String, private val generation: Int, summary: JSONObject) {
    val count = summary.getLong("count")
    val bytes = summary.getLong("bytes")
    val through = summary.getLong("through")
    init { check(count >= 0 && bytes >= 0 && through >= 0) }
    fun appliesTo(vault: String, current: Int) = count > 0 && name == vault && generation == current
}
private data class Request(val before: Long = 0, val version: SyncVersion? = null)

@Composable
internal fun ClearSyncHistory(d: Desk, available: Boolean) {
    val scope = rememberCoroutineScope()
    var loading by remember(d.vaultName) { mutableStateOf(false) }
    var preview by remember(d.vaultName) { mutableStateOf<HistoryCleanup?>(null) }
    TextButton({
        loading = true
        d.problem = ""
        scope.launch {
            try { preview = d.previewHistoryCleanup() }
            catch (cancel: CancellationException) { throw cancel }
            catch (error: Exception) { d.problem = error.forDisplay() }
            finally { loading = false }
        }
    }, enabled = available && !loading) { Text(tr("Delete old versions…")) }
    if (loading) LinearProgressIndicator(Modifier.fillMaxWidth())
    val old = preview ?: return
    val number = NumberFormat.getIntegerInstance(Messages.locale)
    AlertDialog(onDismissRequest = { preview = null },
        title = { Text(if (old.count == 0L) tr("No old versions") else tr("Delete old versions?")) },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
                Text(old.name, style = MaterialTheme.typography.titleMedium)
                if (old.count > 0) {
                    Text(if (old.count == 1L) tr("1 version ({0} bytes)", number.format(old.bytes))
                    else tr("Versions: {0} ({1} bytes)", number.format(old.count), number.format(old.bytes)))
                    Text(tr("Only older versions stored on the sync server for this vault will be deleted. Current files and local history will remain. This can’t be undone."))
                }
            }
        }, confirmButton = {
            if (old.count == 0L) TextButton({ preview = null }) { Text(tr("Close")) }
            else TextButton({ preview = null; d.deleteOldHistory(old) }, enabled = available) {
                Text(tr("Delete permanently"), color = MaterialTheme.colorScheme.error)
            }
        }, dismissButton = {
            if (old.count > 0) TextButton({ preview = null }, Modifier.takesEnter()) { Text(tr("Cancel")) }
        })
}

@Composable
fun ColumnScope.MissingNotes(d: Desk) {
    val vault = remember { d.vaultName }
    if (vault != d.vaultName) return
    var names by remember { mutableStateOf(emptyList<String>()) }
    var path by remember { mutableStateOf<String?>(null) }
    var preview by remember { mutableStateOf<Note?>(null) }
    // What is no note has no text to look at, but a size.
    var size by remember { mutableStateOf<Long?>(null) }
    // A folder comes back in one step. Its files stand on a page of their own.
    var folders by remember { mutableStateOf(emptyList<DeletedFolder>()) }
    var folder by remember { mutableStateOf<String?>(null) }
    var loading by remember { mutableStateOf(true) }
    var warning by remember(path) { mutableStateOf<String?>(null) }
    var erased by remember { mutableStateOf<String?>(null) }
    val scope = rememberCoroutineScope()
    LaunchedEffect(path) {
        loading = true
        preview = null
        d.problem = ""
        try {
            val target = path
            if (target == null) {
                folders = d.deletedFolders()
                names = d.missingNotes()
            } else {
                val (found, length) = d.missingNote(target)
                size = length
                preview = found
            }
        } catch (cancel: CancellationException) { throw cancel }
        catch (e: Exception) { d.problem = e.forDisplay("Couldn’t load.") }
        finally { loading = false }
    }
    val inside = folders.firstOrNull { it.id == folder }
    val back = { if (path != null) path = null else folder = null }
    val deeper = path != null || inside != null
    BackHandler(deeper, back)
    PanelTitle(tr("Restore deleted notes"), d::closePanel, if (deeper) back else LocalStepBack.current)
    if (path == null) erased?.let { Text(it) }
    val note = preview
    if (loading || d.busy) LinearProgressIndicator(Modifier.fillMaxWidth())
    else if (path == null) {
        val dates = remember(Messages.language) {
            DateFormat.getDateTimeInstance(DateFormat.MEDIUM, DateFormat.SHORT, Messages.locale)
        }
        val files = remember(names, folders) { names.byFolder(folders) }
        if (names.isEmpty() && folders.isEmpty() && d.problem.isEmpty())
            EmptyPlace(tr("No deleted notes. The notes that you delete can be restored here."), Modifier.weight(1f).fillMaxWidth())
        else LazyColumn(Modifier.weight(1f)) {
            items(if (inside == null) folders else listOf(inside), key = { "folder " + it.id }) { gone ->
                val entry = Entry(gone.path, folder = true)
                val count = if (gone.files == 1) tr("1 file") else tr("{0} files", gone.files)
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Box(Modifier.weight(1f)) {
                        Item(entry.title, count + " · " + dates.format(Date(gone.deleted * 1000)) +
                            if (entry.parent.isEmpty()) "" else "\n" + entry.parent) { folder = gone.id }
                    }
                    TextButton({ d.restoreFolder(gone.id, list = true) }, enabled = !d.busy,
                        modifier = Modifier.semantics { contentDescription = tr("{0}: {1}", entry.title, tr("Restore")) }) { Text(tr("Restore")) }
                }
            }
            items(files[inside].orEmpty(), key = { it }) { name -> Item(Entry(name).title, Entry(name).parent) { path = name } }
        }
    } else {
        if (note != null) {
            val bytes = size
            val file = bytes != null
            Text(noteName(note.path), style = MaterialTheme.typography.titleMedium)
            if (bytes != null) Text(Formatter.formatShortFileSize(LocalContext.current, bytes), style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant)
            Button({ d.restoreMissing(note) }) { Text(tr("Restore to original location")) }
            if (!file) TextButton({ d.copyRecovery(note.text) }) { Text(tr("Restore as a new note")) }
            fun work(action: suspend () -> Unit) {
                loading = true
                d.problem = ""
                scope.launch {
                    try { action() }
                    catch (cancel: CancellationException) { throw cancel }
                    catch (e: Exception) { d.problem = e.forDisplay() }
                    finally { loading = false }
                }
            }
            TextButton({ work { warning = d.eraseWarning(note.path) } }) {
                Text(tr("Erase for good…"), color = MaterialTheme.colorScheme.error)
            }
            warning?.let { text ->
                AlertDialog(onDismissRequest = { warning = null }, title = { Text(tr("Erase for good?")) },
                    text = { Text(text) },
                    // This is final, so Enter does not do it.
                    dismissButton = { TextButton({ warning = null }, Modifier.takesEnter()) { Text(tr("Cancel")) } },
                    confirmButton = { TextButton({
                        warning = null
                        work { erased = d.eraseMissing(note) ?: tr("Erased from this device."); path = null }
                    }) { Text(tr("Erase"), color = MaterialTheme.colorScheme.error) } })
            }
        }
        if (note != null && size == null) LazyColumn(Modifier.weight(1f)) {
            item { SelectionContainer { Text(note.text.take(4096).ifEmpty { tr("(empty note)") }) } }
            if (note.text.length > 4096) item { Text(tr("Partial preview")) }
        }
    }
}

@Composable
fun SyncHistory(d: Desk) {
    val vault = remember { d.vaultName }
    val path = d.note.path
    // A sync can bring a new version of the open note. The list is read again then, and the version that is open stays.
    val loaded = d.display
    fun selected() = d.panel == Panel.SYNC_HISTORY && d.hasSyncHistory && d.vaultName == vault && d.note.path == path
    if (!selected()) return

    val dates = remember(Messages.language) {
        DateFormat.getDateTimeInstance(DateFormat.MEDIUM, DateFormat.MEDIUM, Messages.locale)
    }
    val list = rememberLazyListState()
    var entries by remember(path, loaded) { mutableStateOf(emptyList<SyncVersion>()) }
    var more by remember(path, loaded) { mutableStateOf(true) }
    var preview by remember(path) { mutableStateOf<SyncVersion?>(null) }
    var body by remember(path) { mutableStateOf<String?>(null) }
    var request by remember(path, loaded) { mutableStateOf<Request?>(Request()) }
    var failed by remember(path, loaded) { mutableStateOf<Request?>(null) }
    // Only the selected revision is decrypted. No account keys or text in saved state.
    LaunchedEffect(path, loaded, request) {
        val job = request ?: return@LaunchedEffect
        failed = null
        try {
            if (job.version == null) {
                val page = d.syncHistory(job.before)
                entries = entries + page
                more = page.size == 64
            } else {
                body = d.syncRevision(job.version.seq)
                preview = job.version
            }
        } catch (cancel: CancellationException) {
            throw cancel
        } catch (_: Exception) {
            failed = job
        }
        request = null
    }

    val version = preview
    val retry = failed
    val inside = version != null || retry != null
    val back = { preview = null; body = null; failed = null }
    BackHandler(inside, back)
    PanelTitle(tr("Sanukite Sync history"), d::closePanel, if (inside) back else LocalStepBack.current)
    Text(noteName(path), style = MaterialTheme.typography.bodyMedium, modifier = Modifier.padding(vertical = 8.dp))
    when {
        request != null -> {
            LinearProgressIndicator(Modifier.fillMaxWidth())
            TextButton({ d.panel = Panel.CLOSED }) { Text(tr("Cancel")) }
        }
        retry != null -> {
            Text(tr("Can’t load history. Check your connection and sign-in."))
            Button({ request = retry }) { Text(tr("Retry")) }
        }
        version != null -> {
            val text = body
            Text(dates.format(Date(version.created)), style = MaterialTheme.typography.titleMedium)
            if (text == null) Text(tr("Note deleted. Choose an earlier version."))
            else {
                Button({ if (selected()) d.copyRecovery(text) }, enabled = !d.busy) { Text(tr("Restore as a new note")) }
            }
            if (text != null) LazyColumn {
                item { SelectionContainer { Text(text.take(4096).ifEmpty { tr("(empty note)") }) } }
                if (text.length > 4096) item { Text(tr("Partial preview")) }
            }
        }
        else -> {
            if (entries.isEmpty() && !more) EmptyPlace(tr("No synced versions"))
            LazyColumn(state = list) {
                items(entries, key = { it.seq }) { row ->
                    val size = Formatter.formatShortFileSize(LocalContext.current, row.size)
                    TextButton({ request = Request(version = row) }, Modifier.fillMaxWidth()) {
                        Column(Modifier.fillMaxWidth()) {
                            Text(dates.format(Date(row.created)))
                            Text(tr("Version {0} · {1} encrypted", row.seq, size), style = MaterialTheme.typography.bodySmall)
                        }
                    }
                }
                if (more) item {
                    TextButton({ request = Request(before = entries.lastOrNull()?.seq ?: 0) }) { Text(tr("Load earlier versions")) }
                }
            }
        }
    }
}
