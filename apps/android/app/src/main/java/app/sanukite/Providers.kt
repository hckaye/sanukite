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
    val services = remember {
        val config = Authorization.settings(context)
        providerLabels.filterKeys { !config.optJSONObject(it)?.optString("client_id").isNullOrBlank() }
    }
    if (services.isEmpty() && d.visit.isBlank()) return
    var source by remember { mutableStateOf(services.keys.firstOrNull().orEmpty()) }
    var folder by remember(source) { mutableStateOf(if (source == "dropbox" || source == "onedrive") d.vaultName else "") }
    fun open(url: String) {
        runCatching { context.startActivity(Intent(Intent.ACTION_VIEW, Uri.parse(url))) }
            .onFailure { d.problem = tr("Browser unavailable.") }
    }
    Text(tr("External services"), style = MaterialTheme.typography.titleMedium)
    if (d.visit.isNotBlank()) {
        if (d.deviceCode.isNotBlank()) {
            SelectionContainer { Text(tr("GitHub verification code: {0}", d.deviceCode)) }
            Button({ open(d.visit) }) { Text(tr("Open GitHub")) }
            Button({ d.completeOAuth("") }) { Text(tr("Check authorization")) }
        } else Button({ open(d.visit) }) { Text(tr("Reopen sign-in page")) }
        TextButton({ d.cancelOAuth() }, enabled = !d.busy) { Text(tr("Cancel")) }
        return
    }
    Row(Modifier.horizontalScroll(rememberScrollState()), horizontalArrangement = Arrangement.spacedBy(6.dp)) {
        services.forEach { (id, title) ->
            FilterChip(source == id, { source = id }, { Text(title) })
        }
    }
    val hint = when (source) {
        "github" -> tr("Private repository (owner/repo)")
        "google", "box" -> tr("Authorized folder ID")
        else -> tr("App folder name")
    }
    OutlinedTextField(folder, { folder = it }, label = { Text(hint) })
    Text(tr("Sync sends notes and attachments to the provider. GitHub retains them in version history."))
    Button({ d.beginOAuth(source, folder, ::open) }, enabled = folder.isNotBlank() && !d.busy) {
        Text(tr("Connect to {0}", services[source]))
    }
}
