package app.sanukite

import android.content.Context
import android.content.Intent
import android.net.Uri
import android.os.SystemClock
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.unit.dp
import org.json.JSONObject

internal const val OAuthScheme = BuildConfig.APPLICATION_ID + ".oauth"
internal const val OAuthRedirect = "$OAuthScheme://callback"

val providerLabels = mapOf("dropbox" to "Dropbox", "github" to "GitHub", "onedrive" to "OneDrive",
    "google" to "Google Drive", "box" to "Box")

class Authorization private constructor(val pending: String, val provider: String, val folder: String, val url: String,
    val userCode: String, val earliestMillis: Long) {
    companion object {
        fun settings(context: Context) = runCatching {
            context.assets.open("providers.json").bufferedReader().use { JSONObject(it.readText()) }
        }.getOrElse { JSONObject() }

        fun begin(context: Context, db: Bridge, source: String, folder: String): Authorization {
            val config = settings(context).getJSONObject(source)
                .put("provider", source).put("root", folder.trim())
                .put("redirect_uri", OAuthRedirect)
            val result = db.obj("oauthBegin", "settings" to config)
            val url = result.getString("url")
            check(Uri.parse(url).scheme == "https")
            return Authorization(result.getString("pending"), source, folder.trim(), url, result.optString("user_code"),
                SystemClock.elapsedRealtime() + result.optLong("interval") * 1000)
        }
    }
}

@Composable
fun Providers(d: Desk) {
    val context = LocalContext.current
    val config = remember { Authorization.settings(context) }
    var source by remember { mutableStateOf("dropbox") }
    var folder by remember { mutableStateOf(d.vaultName) }
    fun open(url: String) {
        runCatching { context.startActivity(Intent(Intent.ACTION_VIEW, Uri.parse(url))) }
            .onFailure { d.problem = "ブラウザを利用できません" }
    }
    Text("外部サービス", style = MaterialTheme.typography.titleMedium)
    if (d.visit.isNotBlank()) {
        if (d.deviceCode.isNotBlank()) {
            SelectionContainer { Text("GitHub の確認コード　" + d.deviceCode) }
            Button({ open(d.visit) }) { Text("GitHub を開く") }
            Button({ d.completeOAuth("") }) { Text("許可を確認") }
        } else Button({ open(d.visit) }) { Text("認証画面を開き直す") }
        TextButton({ d.cancelOAuth() }, enabled = !d.busy) { Text("キャンセル") }
        return
    }
    Row(Modifier.horizontalScroll(rememberScrollState()), horizontalArrangement = Arrangement.spacedBy(6.dp)) {
        providerLabels.forEach { (id, title) ->
            FilterChip(source == id, {
                source = id
                folder = if (id in listOf("dropbox", "onedrive")) d.vaultName else ""
            }, { Text(title) })
        }
    }
    if (config.optJSONObject(source)?.optString("client_id").isNullOrBlank()) {
        Text("このビルドではアプリ登録が未設定です。Sanukite Server またはフォルダの取り込みを利用できます。")
    } else {
        val hint = when (source) {
            "github" -> "非公開リポジトリ owner/repo"
            "google", "box" -> "許可したフォルダの ID"
            else -> "アプリ内のフォルダ名"
        }
        OutlinedTextField(folder, { folder = it }, label = { Text(hint) })
        Text("接続後に同期する内容を確認できます。同期すると本文と添付が提供元に送られ、GitHub では変更履歴にも残ります。")
        Button({ d.beginOAuth(source, folder, ::open) }, enabled = folder.isNotBlank() && !d.busy) {
            Text(providerLabels[source] + " に接続")
        }
    }
}
