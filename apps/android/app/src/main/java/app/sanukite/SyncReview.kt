package app.sanukite

import android.text.format.Formatter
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
        else -> providerLabels[provider] ?: "外部サービス"
    }
    return if (target.isBlank()) service else "$service　$target"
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
        "create" -> "空の保存先に、この端末の内容を送ります。"
        "open" -> "保存先の内容をこの端末に取り込みます。"
        "merge" -> "端末と保存先のファイルを照合し、双方の内容を統合します。"
        else -> error("同期方法を確認できません。")
    }
}

class SyncDetails(data: JSONObject) {
    val gate = SyncGate.from(data)
    val pending = data.getInt("pending")
    val conflicts = data.getInt("conflicts")
    val total = data.getInt("total")
    val items = data.getJSONArray("items").objects().map { Item(it) }
    class Item(data: JSONObject) {
        val path = data.getString("path")
        val bytes = data.getLong("bytes")
        val operation = when (data.getString("operation")) {
            "create" -> "追加"
            "update" -> "更新"
            "delete" -> "削除"
            "download" -> "受信"
            else -> "変更"
        }
        val reason = when (data.getString("reason")) {
            "pending" -> "送信待ち"
            "conflict" -> "競合"
            "draft" -> "下書きの確認待ち"
            else -> "要確認"
        }
    }
}

@Composable private fun Volume(label: String, count: Int, bytes: Long) {
    Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        Text(label, Modifier.weight(1f), style = MaterialTheme.typography.bodyMedium)
        Text("$count 件　" + Formatter.formatShortFileSize(LocalContext.current, bytes),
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
        Text("同期する内容を確認", style = MaterialTheme.typography.titleLarge)
        val result = preview
        Column(Modifier.weight(1f).verticalScroll(rememberScrollState()),
            verticalArrangement = Arrangement.spacedBy(12.dp)) {
            Text(d.syncTarget, style = MaterialTheme.typography.titleMedium, color = MaterialTheme.colorScheme.primary)
            if (result != null) {
                Text(result.action)
                Surface(shape = MaterialTheme.shapes.medium, color = MaterialTheme.colorScheme.surfaceContainer) {
                    Column(Modifier.padding(16.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
                        Volume("端末　" + d.vaultName, result.localCount, result.localBytes)
                        Volume("保存先", result.remoteCount, result.remoteBytes)
                        if (d.provider == "official") Text("保存先は暗号化後の容量で、削除記録を含みます。",
                            style = MaterialTheme.typography.bodySmall)
                    }
                }
                Text("同名のファイル　" + result.overlap + " 件", style = MaterialTheme.typography.titleSmall)
                Text("同じパスで内容が異なるものは上書きせず、競合として保留します。")
                result.samples.forEach { Text(it, style = MaterialTheme.typography.bodyMedium) }
                if (result.overlap > result.samples.size) Text("ほか " + (result.overlap - result.samples.size) + " 件")
            } else if (failed) {
                Text("一覧を取得できません。接続と認証を確認してから再試行してください。", color = MaterialTheme.colorScheme.error)
            } else {
                LinearProgressIndicator(Modifier.fillMaxWidth())
                Text("件数と容量を確認中…")
            }
            Text("開始するまで変更は反映されません。閉じても同期画面から再開できます。",
                style = MaterialTheme.typography.bodySmall)
            if (d.problem.isNotEmpty()) Text(d.problem, color = MaterialTheme.colorScheme.error)
            if (failed || result != null) TextButton({
                d.problem = ""
                preview = null
                attempt++
            }, enabled = !d.busy) { Text("内容を再取得") }
        }
        Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.SpaceBetween) {
            TextButton({ d.panel = Panel.SYNC }, enabled = !d.busy) { Text("後で確認") }
            Button({ result?.let(d::approveSync) }, enabled = result != null && !d.busy) { Text("同期を開始") }
        }
    }
}

@Composable fun SyncSummary(d: Desk) {
    var details by remember(d.vaultName) { mutableStateOf<SyncDetails?>(null) }
    var refresh by remember { mutableIntStateOf(0) }
    var failed by remember { mutableStateOf(false) }
    var disconnect by remember { mutableStateOf(false) }
    var expanded by remember { mutableStateOf(false) }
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
        Text("初回同期の承認待ちです。開始するまで送受信しません。")
        Button({ d.openSyncReview() }, enabled = available) { Text("同期する内容を確認") }
    } else {
        Button({ d.problem = ""; d.sync() }, enabled = available) {
            Text(if (d.syncGate == SyncGate.READY) "今すぐ同期" else "接続状態を確認")
        }
    }
    if (d.syncRunning || (state == null && !failed)) LinearProgressIndicator(Modifier.fillMaxWidth())
    if (failed) Text("同期状態を確認できません。", color = MaterialTheme.colorScheme.error)
    if (state != null) {
        Text("未送信 " + state.pending + " 件　競合 " + state.conflicts + " 件")
        if (state.total > 0) {
            TextButton({ expanded = !expanded }) {
                Text(if (expanded) "内訳を閉じる" else "同期を待っているファイル　" + state.total + " 件")
            }
            if (expanded) {
                val context = LocalContext.current
                if (state.total > state.items.size) Text("先頭 " + state.items.size + " 件を表示")
                LazyColumn(Modifier.fillMaxWidth().heightIn(max = 300.dp)) {
                    items(state.items) { item ->
                        Column(Modifier.padding(vertical = 8.dp)) {
                            Text(item.path, style = MaterialTheme.typography.bodyMedium)
                            Text(item.operation + "　" + item.reason + "　" + Formatter.formatShortFileSize(context, item.bytes),
                                style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                        }
                        HorizontalDivider()
                    }
                }
            }
        }
        if (state.conflicts > 0) Button({ d.conflicts() }, enabled = available) { Text("競合を確認") }
    }
    TextButton({ refresh++ }, enabled = available) { Text("一覧を更新") }
    if (d.provider.isNotEmpty()) TextButton({ d.refreshOAuth() }, enabled = available) { Text("認証を更新") }
    TextButton({ disconnect = true }, enabled = available && state != null) { Text("接続を解除") }
    if (disconnect && state != null) AlertDialog(onDismissRequest = { disconnect = false },
        title = { Text("同期の接続を解除しますか？") },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                Text(d.syncTarget)
                Text("未送信 " + state.pending + " 件。端末と保存先のファイルは残ります。")
                Text(when (d.provider) {
                    "official" -> "契約は継続します。自動更新は購入元で別途停止してください。満了後 30 日で本番データを削除します。"
                    "" -> "端末の登録を失効させるには、サーバー側でも操作が必要です。"
                    else -> "サービス側のアクセス許可は提供元の設定で取り消せます。"
                })
            }
        },
        confirmButton = { TextButton({ disconnect = false; d.unlink(state.pending) }, enabled = available) { Text("接続解除") } },
        dismissButton = { TextButton({ disconnect = false }) { Text("キャンセル") } })
    HorizontalDivider()
}
