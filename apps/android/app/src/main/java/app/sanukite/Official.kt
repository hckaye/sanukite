package app.sanukite

import android.content.Context
import android.content.Intent
import android.net.Uri
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.*
import org.json.JSONObject
import java.util.UUID

data class Account(val uuid: String, val active: Boolean, val used: Long, val expires: Long, val source: String,
                   val storageNotice: String)

/** No cloud endpoint is enabled without the operator's bundled deployment configuration. */
class Official(private val context: Context) {
    private val accountKey = PairKey(context, "official/account")
    private fun vaultKey(name: String) = PairKey(context, "official/vault/$name")
    private val config by lazy {
        runCatching {
            context.assets.open("official.json").bufferedReader().use { JSONObject(it.readText()) }
                .also { check(it.getString("endpoint").matches(Regex("https://[a-zA-Z0-9.-]+"))) }
        }.getOrNull()
    }
    val enabled get() = config != null
    val deviceEnabled get() = !config?.optJSONObject("oidc")?.optString("device_url").isNullOrBlank()
    val products get() = listOfNotNull(config?.optString("monthly"), config?.optString("annual")).filter { it.isNotBlank() }
    val seller get() = config?.optString("seller").orEmpty()
    val canShowSponsor get() = !accountKey.has() || account?.active == false
    var account by mutableStateOf<Account?>(null)
        private set
    private var login: String? = null
    var message by mutableStateOf("")
    private val endpoint get() = checkNotNull(config).getString("endpoint")
    val awaitingCallback get() = login != null
    fun hasSession() = enabled && accountKey.has()
    internal fun matchesSession(name: String): Boolean {
        if (!hasSession() || !vaultKey(name).has()) return false
        val owner = JSONObject(vaultKey(name).read()).getString("account")
        return owner.isNotBlank() && owner == JSONObject(accountKey.read()).getString("account")
    }

    private fun settings() = JSONObject(checkNotNull(config).getJSONObject("oidc").toString())
        .put("redirect_uri", OAuthRedirect)
    suspend fun begin(core: Bridge): Uri {
        val settings = settings()
        val data = withContext(Dispatchers.IO) { core.obj("oidcBegin", "settings" to settings) }
        login = data.getString("pending")
        val uri = Uri.parse(data.getString("url"))
        require(uri.scheme == "https")
        return uri
    }
    fun cancel() { login = null }
    suspend fun complete(core: Bridge, callback: String) {
        val pending = login ?: return
        login = null
        accept(core, withContext(Dispatchers.IO) {
            core.obj("oidcComplete", "pending" to pending, "callback" to callback)
        })
    }
    suspend fun device(core: Bridge, show: (JSONObject) -> Unit) {
        val settings = settings()
        var step = withContext(Dispatchers.IO) { core.obj("oidcDeviceBegin", "settings" to settings) }
        show(step)
        while (step.has("pending")) {
            delay(step.getLong("interval") * 1000L)
            step = withContext(Dispatchers.IO) { core.obj("oidcDevicePoll", "pending" to step.getString("pending")) }
        }
        accept(core, step)
    }
    private suspend fun accept(core: Bridge, credentials: JSONObject) {
        val result = withContext(Dispatchers.IO) {
            val verified = checkNotNull(request(core, credentials.getString("token"), null))
            ensureActive()
            credentials.put("account", verified.uuid)
            accountKey.write(credentials.toString())
            verified
        }
        account = result
    }
    private fun request(core: Bridge, token: String, reference: String?): Account? {
        val data = try {
            val auth = arrayOf("endpoint" to endpoint, "token" to token)
            if (reference == null) core.obj("officialAccount", *auth)
            else core.obj("officialSubscription", *auth, "source" to "play", "reference" to reference)
        } catch (_: Unauthorized) { return null }
        return Account(UUID.fromString(data.getString("account")).toString(), data.getBoolean("active"),
            data.getLong("used"), data.optLong("expires"), data.optString("source"), data.optString("storageNotice"))
    }
    private val lock = kotlinx.coroutines.sync.Mutex()
    suspend fun verify(core: Bridge, reference: String? = null): Account {
        lock.lock()
        try {
            account = null
            val info = withContext(Dispatchers.IO) {
                val cached = JSONObject(accountKey.read())
                val fresh = request(core, cached.getString("token"), reference) ?: run {
                    check(cached.optString("refresh").isNotEmpty()) { tr("Sign in again.") }
                    val session = core.obj("oidcRefresh", "refresh" to cached.getString("refresh"))
                    val current = checkNotNull(request(core, session.getString("token"), reference))
                    check(current.uuid == cached.getString("account"))
                    accountKey.write(session.put("account", current.uuid).toString())
                    current
                }
                check(fresh.uuid == cached.getString("account"))
                fresh
            }
            account = info
            return info
        } finally { lock.unlock() }
    }
    private fun credential(core: Bridge, slot: String, key: String, account: String, initial: Boolean = false): String {
        val session = JSONObject(accountKey.read())
        check(session.getString("account") == account) { tr("Different account.") }
        val fields = mutableListOf<Pair<String, Any>>("endpoint" to endpoint, "token" to session.getString("token"),
            "vault" to slot, "key" to key)
        if (initial) fields += "review" to true
        return core.obj("officialConnect", *fields.toTypedArray()).getString("credentials")
    }
    suspend fun connect(core: Bridge, slot: String, key: String, store: PairKey) {
        val verified = verify(core)
        check(verified.active)
        withContext(Dispatchers.IO) {
            val secret = credential(core, slot, key, verified.uuid, initial = true)
            val vault = JSONObject().put("vault", slot).put("key", key).put("account", verified.uuid)
            vaultKey(core.name).write(vault.toString())
            store.write(secret)
        }
    }
    suspend fun renew(core: Bridge, store: PairKey) {
        verify(core)
        withContext(Dispatchers.IO) {
            val cached = JSONObject(vaultKey(core.name).read())
            val refreshed = credential(core, cached.getString("vault"), cached.getString("key"), cached.getString("account"))
            currentCoroutineContext().ensureActive()
            store.write(refreshed)
        }
    }
    suspend fun reservePurchase(core: Bridge, expected: String) {
        val owner = verify(core)
        check(!owner.active && owner.uuid == expected) { tr("Subscription changed. Check again.") }
        withContext(Dispatchers.IO) {
            val session = JSONObject(accountKey.read())
            check(session.getString("account") == expected) { tr("Sign in again.") }
            val reservation = core.obj("officialPreflight", "endpoint" to endpoint,
                "token" to session.getString("token"), "source" to "play")
            check(reservation.getString("account") == expected && reservation.getString("source") == "play" &&
                reservation.getLong("reservedUntil") > System.currentTimeMillis()) { tr("Can’t verify purchase eligibility. Try again.") }
        }
    }
    fun clearVault(name: String) = vaultKey(name).clear()
    suspend fun delete(core: Bridge, uuid: String) {
        check(verify(core).uuid == uuid)
        withContext(Dispatchers.IO) {
            val session = JSONObject(accountKey.read())
            check(session.getString("account") == uuid)
            check(core.obj("officialDelete", "endpoint" to endpoint, "token" to session.getString("token"),
                "account" to uuid).getBoolean("deleting"))
            accountKey.clear()
        }
        account = null
    }
    fun signOut() {
        accountKey.clear()
        account = null
    }
}

@Composable private fun DeviceLogin(d: Desk, close: () -> Unit) {
    var image by remember { mutableStateOf<androidx.compose.ui.graphics.ImageBitmap?>(null) }
    var instructions by remember { mutableStateOf("") }
    var failed by remember { mutableStateOf(false) }
    var request by remember { mutableStateOf<Job?>(null) }
    val cancel = {
        request?.cancel()
        close()
    }
    LaunchedEffect(d) {
        request = currentCoroutineContext().job
        try {
            d.deviceSignIn { step ->
                val bytes = android.util.Base64.decode(step.getString("qr"), android.util.Base64.DEFAULT)
                image = checkNotNull(android.graphics.BitmapFactory.decodeByteArray(bytes, 0, bytes.size)).asImageBitmap()
                val expires = java.text.DateFormat.getTimeInstance(java.text.DateFormat.MEDIUM, Messages.locale)
                    .format(java.util.Date(step.getLong("expires") * 1000L))
                instructions = tr("Scan with another device. Check the URL and code before approving.") + "\n" +
                    step.getString("url") + "\n" + step.getString("user_code") + "\n" + tr("Expires at {0}", expires)
            }
            close()
        } catch (error: CancellationException) { throw error }
        catch (_: Exception) {
            failed = true
            image = null
            instructions = tr("Sign-in failed. Try again.")
        }
    }
    AlertDialog(onDismissRequest = cancel, title = { Text(tr("Sign in with QR code")) }, text = {
        Column(Modifier.verticalScroll(rememberScrollState())) {
            val bitmap = image
            if (bitmap != null) androidx.compose.foundation.Image(bitmap, tr("Sign-in QR code"), Modifier.fillMaxWidth().aspectRatio(1f))
            else if (!failed) LinearProgressIndicator()
            SelectionContainer { Text(instructions) }
        }
    }, confirmButton = { TextButton(onClick = cancel) { Text(if (failed) tr("Close") else tr("Cancel")) } })
}

@Composable fun OfficialPlan(d: Desk, store: PlayStore) {
    val cloud = d.official
    if (!cloud.enabled) return
    val context = LocalContext.current
    val account = cloud.account
    var key by remember { mutableStateOf("") }
    var confirmed by remember { mutableStateOf(false) }
    var reveal by remember { mutableStateOf(false) }
    var delete by remember { mutableStateOf(false) }
    var deviceLogin by remember { mutableStateOf(false) }
    var slot by remember { mutableStateOf("1") }
    val scope = rememberCoroutineScope()
    Text("Sanukite Sync", style = MaterialTheme.typography.titleMedium)
    if (store.preparing) LinearProgressIndicator(Modifier.fillMaxWidth())
    if (account == null && !store.preparing) {
        Button({ d.signIn { context.startActivity(Intent(Intent.ACTION_VIEW, it)) } }) { Text(tr("Sign in to Sanukite")) }
        if (cloud.deviceEnabled) {
            OutlinedButton({ deviceLogin = true }) { Text(tr("Sign in on another device")) }
            if (deviceLogin) DeviceLogin(d) { deviceLogin = false }
        }
        if (cloud.hasSession()) TextButton({ d.checkOfficial() }) { Text(tr("Check subscription")) }
    } else if (account?.active == true) {
        Text(tr("Active · {0} MB / 5 GB", account.used / 1_000_000))
        if (account.storageNotice.isNotBlank()) Text(account.storageNotice)
        val date = java.text.DateFormat.getDateInstance(java.text.DateFormat.MEDIUM, Messages.locale)
        Text(tr("Subscription ends {0}", date.format(java.util.Date(account.expires))))
        if (account.source == "play") {
            TextButton({ context.startActivity(Intent(Intent.ACTION_VIEW, Uri.parse("https://play.google.com/store/account/subscriptions"))) }) {
                Text(tr("Manage on Google Play"))
            }
        }
        if (!d.linked) {
            Row { for (n in listOf("1", "2", "3")) {
                FilterChip(slot == n, { slot = n }, { Text(tr("Vault {0}", n)) })
            } }
            Text(tr("Use the same recovery key for an existing vault. If you lose the key and your device, we can’t recover the data."))
            OutlinedTextField(key, { key = it.trim(); confirmed = false },
                label = { Text(tr("Recovery key")) }, visualTransformation = PasswordVisualTransformation())
            TextButton({ scope.launch {
                runCatching { d.newKey() }.onSuccess { key = it; reveal = true; confirmed = false }
                    .onFailure { d.problem = tr("Couldn’t create the key.") }
            } }) { Text(tr("Create key for a new vault")) }
            if (reveal) SelectionContainer { Text(key) }
            Row(Modifier.heightIn(min = 48.dp).toggleable(confirmed, role = Role.Checkbox) { confirmed = it },
                verticalAlignment = Alignment.CenterVertically) {
                Checkbox(confirmed, null, Modifier.padding(end = 12.dp))
                Text(tr("I saved the recovery key in a separate, secure location"))
            }
            Button({ d.linkOfficial(slot, key); key = ""; reveal = false }, enabled = key.isNotEmpty() && confirmed && !d.busy) {
                Text(tr("Encrypt and review sync"))
            }
        }
    } else if (account != null) {
        Text(tr("{0} · 5 GB across 3 vaults, up to 30 days of history, no ads.", cloud.seller))
        Text(tr("Renews automatically. Cancel on Google Play. Live data is deleted 30 days after expiry. Backups expire within the following 30 days."))
        store.plans.forEach { plan ->
            Button({ scope.launch { store.subscribe(plan) } }, enabled = !store.preparing) { Text(plan.label) }
        }
    }
    if (cloud.hasSession()) TextButton({ store.restorePlans() }) { Text(tr("Restore subscription")) }
    if (account != null && !store.preparing) {
        if (!d.linked) TextButton({ cloud.signOut() }) { Text(tr("Sign out")) }
        TextButton({ delete = true }) { Text(tr("Delete Sanukite account"), color = MaterialTheme.colorScheme.error) }
        if (delete) AlertDialog(onDismissRequest = { delete = false },
            title = { Text(tr("Delete your account and cloud data for all vaults?")) },
            text = { Text(tr("This can’t be undone. Local notes will remain. Cancel auto-renewal separately in the store.")) },
            confirmButton = { TextButton({ delete = false; d.deleteAccount(account.uuid) }) { Text(tr("Delete permanently")) } },
            dismissButton = { TextButton({ delete = false }) { Text(tr("Cancel")) } })
    }
    Text(cloud.message)
}
