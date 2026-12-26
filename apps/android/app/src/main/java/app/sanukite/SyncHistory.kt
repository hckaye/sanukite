package app.sanukite

import android.text.format.Formatter
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.*
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.CancellationException
import java.text.DateFormat
import java.util.Date

data class SyncVersion(val seq: Long, val created: Long, val size: Long)
private data class Request(val before: Long = 0, val version: SyncVersion? = null)

@Composable
fun ColumnScope.MissingNotes(d: Desk) {
    val vault = remember { d.vaultName }
    if (vault != d.vaultName) return
    var names by remember { mutableStateOf(emptyList<String>()) }
    var path by remember { mutableStateOf<String?>(null) }
    var preview by remember { mutableStateOf<Note?>(null) }
    var loading by remember { mutableStateOf(true) }
    LaunchedEffect(path) {
        loading = true
        preview = null
        d.problem = ""
        try {
            val target = path
            if (target == null) names = d.missingNotes() else preview = d.missingNote(target)
        } catch (cancel: CancellationException) { throw cancel }
        catch (e: Exception) { d.problem = e.message ?: "読み込めませんでした。" }
        finally { loading = false }
    }
    Text("削除・移動前のノート", style = MaterialTheme.typography.titleLarge)
    Text("この端末に残る版から復元できます。移動先のファイルは残ります。")
    if (d.problem.isNotEmpty()) Text(d.problem, color = MaterialTheme.colorScheme.error)
    val note = preview
    if (loading || d.busy) LinearProgressIndicator(Modifier.fillMaxWidth())
    else if (path == null) {
        if (names.isEmpty() && d.problem.isEmpty()) Text("復元できるノートはありません。")
        LazyColumn(Modifier.weight(1f)) {
            items(names, key = { it }) { name ->
                TextButton({ path = name }, Modifier.fillMaxWidth()) { Text(name) }
            }
        }
    } else {
        if (note != null) {
            Text(note.path, style = MaterialTheme.typography.titleMedium)
            if (!d.external) Button({ d.restoreMissing(note) }) { Text("元の場所に復元") }
            TextButton({ d.copyRecovery(note.text) }) { Text("新規メモとして復元") }
        }
        TextButton({ path = null }) { Text("一覧に戻る") }
        if (note != null) LazyColumn(Modifier.weight(1f)) {
            item { SelectionContainer { Text(note.text.take(4096).ifEmpty { "（空のノート）" }) } }
            if (note.text.length > 4096) item { Text("プレビューは冒頭のみです。") }
        }
    }
}

@Composable
fun SyncHistory(d: Desk) {
    val vault = remember { d.vaultName }
    val path = remember { d.note.path }
    val generation = remember { d.display }
    fun selected() = d.panel == Panel.SYNC_HISTORY && d.hasSyncHistory &&
        d.vaultName == vault && d.note.path == path && d.display == generation
    if (!selected()) return

    val dates = remember { DateFormat.getDateTimeInstance(DateFormat.MEDIUM, DateFormat.MEDIUM) }
    val list = rememberLazyListState()
    var entries by remember { mutableStateOf(emptyList<SyncVersion>()) }
    var more by remember { mutableStateOf(true) }
    var preview by remember { mutableStateOf<SyncVersion?>(null) }
    var body by remember { mutableStateOf<String?>(null) }
    var request by remember { mutableStateOf<Request?>(Request()) }
    var failed by remember { mutableStateOf<Request?>(null) }
    // Only the selected revision is decrypted. No account keys or text in saved state.
    LaunchedEffect(request) {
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

    Text("Sanukite Sync の履歴", style = MaterialTheme.typography.titleLarge)
    Text(path, style = MaterialTheme.typography.bodyMedium, modifier = Modifier.padding(vertical = 8.dp))
    val version = preview
    val retry = failed
    when {
        request != null -> {
            LinearProgressIndicator(Modifier.fillMaxWidth())
            TextButton({ d.panel = Panel.CLOSED }) { Text("キャンセル") }
        }
        retry != null -> {
            Text("履歴を取得できません。接続とログイン状態を確認してください。")
            Row {
                Button({ request = retry }) { Text("再試行") }
                TextButton({ failed = null }) { Text("一覧に戻る") }
            }
        }
        version != null -> {
            val text = body
            Text(dates.format(Date(version.created)), style = MaterialTheme.typography.titleMedium)
            if (text == null) Text("この版でノートが削除されました。以前の版を選んでください。")
            else {
                Text("元のノートを残して、この版の全文を保存します。")
                Button({ if (selected()) d.copyRecovery(text) }, enabled = !d.busy) { Text("新規メモとして復元") }
            }
            TextButton({ preview = null; body = null }) { Text("一覧に戻る") }
            if (text != null) LazyColumn {
                item { SelectionContainer { Text(text.take(4096).ifEmpty { "（空のノート）" }) } }
                if (text.length > 4096) item { Text("プレビューは冒頭のみです。") }
            }
        }
        else -> {
            if (entries.isEmpty() && !more) Text("同期された版はありません。")
            LazyColumn(state = list) {
                items(entries, key = { it.seq }) { row ->
                    val size = Formatter.formatShortFileSize(LocalContext.current, row.size)
                    TextButton({ request = Request(version = row) }, Modifier.fillMaxWidth()) {
                        Column(Modifier.fillMaxWidth()) {
                            Text(dates.format(Date(row.created)))
                            Text("版 ${row.seq}　暗号化後 $size", style = MaterialTheme.typography.bodySmall)
                        }
                    }
                }
                if (more) item {
                    TextButton({ request = Request(before = entries.lastOrNull()?.seq ?: 0) }) { Text("以前の版を読み込む") }
                }
            }
        }
    }
}
