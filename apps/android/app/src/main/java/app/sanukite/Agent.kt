package app.sanukite

import android.app.Application
import android.content.SharedPreferences
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import java.net.URI
import java.net.URISyntaxException
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import org.json.JSONObject

/** Where the messages of the AI panel go. */
internal data class Connection(val endpoint: String = "", val protocol: String = CHAT, val model: String = "") {
    companion object {
        const val CHAT = "chat"
        const val RESPONSES = "responses"
    }
}

/** What is still missing before anybody can answer, in words. */
internal val Connection.needs: String? get() = when {
    endpoint.isEmpty() -> tr("Enter the endpoint URL.")
    model.isEmpty() -> tr("Enter a model ID.")
    else -> null
}

private fun address(endpoint: String) = try { URI(endpoint.trim()) } catch (_: URISyntaxException) { null }

/** The core refuses the same addresses. Here the person learns it while typing. */
internal fun validEndpoint(endpoint: String): Boolean {
    val url = address(endpoint) ?: return false
    return url.scheme?.lowercase() in setOf("http", "https") && !url.rawAuthority.isNullOrEmpty() &&
        '@' !in url.rawAuthority && url.rawQuery == null && url.rawFragment == null
}
/** A complete address says by its end which protocol it has. */
internal fun protocolOf(endpoint: String): String? = address(endpoint)?.rawPath.orEmpty().trimEnd('/').let {
    if (it.endsWith("/chat/completions")) Connection.CHAT else if (it.endsWith("/responses")) Connection.RESPONSES else null
}
/** True when others on the way could read the key and the messages. */
internal fun readableOnTheWay(endpoint: String): Boolean {
    val url = address(endpoint) ?: return false
    return url.scheme?.lowercase() == "http" && url.host?.lowercase().orEmpty().let {
        it != "localhost" && it != "[::1]" && !it.startsWith("127.")
    }
}

/** A message of the person, or an answer that still grows. */
internal class Turn(val author: String, text: String) {
    var text by mutableStateOf(text)
}

/** The conversation of the AI panel. It goes on while the panel is closed, and ends with the vault or a new chat. */
internal class AgentChat(app: Application, private val prefs: SharedPreferences, private val scope: CoroutineScope,
                         private val vault: () -> Bridge, private val fail: (Exception) -> Unit) {
    // No vault can have this name.
    private val store = PairKey(app, "openai/key")
    private var key = ""
    private var loaded = false
    private val loading = Mutex()
    var connection by mutableStateOf(Connection(prefs.getString("ai.endpoint", "").orEmpty(),
        prefs.getString("ai.protocol", null) ?: Connection.CHAT, prefs.getString("ai.model", "").orEmpty()))
        private set
    var models by mutableStateOf(emptyList<String>())
        private set
    var efforts by mutableStateOf(emptyList<String>())
        private set
    var effort by mutableStateOf("")
        private set

    /** Shown below the text of a wide window. */
    var shown by mutableStateOf(false)
    var expanded by mutableStateOf(false)
    /** The field for the message has the keyboard. */
    var typing by mutableStateOf(false)
    var prompt by mutableStateOf("")
    var wantsApp by mutableStateOf(false)
    val turns = mutableStateListOf<Turn>()
    /** What the panel does, or why it cannot. */
    var activity by mutableStateOf("")
        private set
    /** The person has to say whether the first message may leave the device. */
    var asking by mutableStateOf(false)
    private var starting by mutableStateOf(false)
    private var task by mutableStateOf<String?>(null)
    val running get() = task != null
    val busy get() = starting || running
    /** The last answer, as long as it can be compared or its files can be read. */
    var finished by mutableStateOf<String?>(null)
        private set
    var files by mutableIntStateOf(0)
        private set
    private var session: String? = null
    private var reading: Job? = null

    /** Reads the key and the choices for the model. */
    suspend fun load() = loading.withLock {
        if (!loaded) {
            loaded = true
            val saved = withContext(Dispatchers.IO) {
                if (!store.has()) null else runCatching { JSONObject(store.read()) }.getOrElse { JSONObject() }
            }
            // A key belongs to the address it was saved for.
            if (saved != null && saved.optString("endpoint") == connection.endpoint && saved.optString("protocol") == connection.protocol)
                key = saved.optString("key")
            else if (saved != null) activity = tr("Re-enter the API key.")
        }
        if (activity.isEmpty() && connection.endpoint.isEmpty()) activity = tr("No endpoint configured")
        loadEfforts()
    }
    private suspend fun loadEfforts() {
        val model = connection.model
        val owner = vault()
        val found = try {
            withContext(Dispatchers.IO) { owner.obj("agentOptions", "agent" to "openai", "model" to model).getJSONArray("efforts").strings() }
        } catch (cancel: CancellationException) { throw cancel }
        catch (_: Exception) { emptyList() }
        if (model != connection.model) return
        efforts = found
        effort = prefs.getString("ai.effort.$model", "").orEmpty().takeIf { it in found }.orEmpty()
    }
    fun choose(model: String) {
        connection = connection.copy(model = model)
        prefs.edit().putString("ai.model", model).apply()
        scope.launch { loadEfforts() }
    }
    fun chooseEffort(value: String) {
        effort = value
        prefs.edit().putString("ai.effort." + connection.model, value).apply()
    }

    val savedKey get() = store.has()
    fun currentKey() = key
    suspend fun fetchModels(from: Connection, secret: String): List<String> {
        val owner = vault()
        return withContext(Dispatchers.IO) { owner.list("agentModels", *fields(from, secret)).strings() }
    }
    /** Takes a new address, key or model. Another address or key starts a new chat. */
    suspend fun connect(next: Connection, secret: String, save: Boolean, known: List<String>) {
        check(!busy) { tr("Stop the current request first.") }
        withContext(Dispatchers.IO) {
            if (save && secret.isNotEmpty()) store.write(JSONObject().put("endpoint", next.endpoint)
                .put("protocol", next.protocol).put("key", secret).toString())
            else if (store.has()) store.clear()
        }
        if (next.endpoint != connection.endpoint || next.protocol != connection.protocol || secret != key) clear()
        key = secret
        loaded = true
        connection = next
        models = known
        activity = ""
        prefs.edit().putString("ai.endpoint", next.endpoint).putString("ai.protocol", next.protocol)
            .putString("ai.model", next.model).apply()
        load()
    }
    private fun fields(to: Connection, secret: String) = listOfNotNull<Pair<String, Any>>("endpoint" to to.endpoint,
        "protocol" to to.protocol, if (secret.isEmpty()) null else "apiKey" to secret).toTypedArray()

    val ready get() = connection.needs == null
    /** Sends the message, after a question when it is the first one of a chat. */
    fun send(confirmed: Boolean = false) {
        if (prompt.isBlank() || busy || !ready) return
        if (session == null && !confirmed) { asking = true; return }
        asking = false
        val text = prompt.trim()
        val owner = vault()
        val to = connection
        val thinking = effort
        starting = true
        activity = tr("Starting…")
        scope.launch {
            try {
                load()
                release(owner)
                val input = buildList<Pair<String, Any>> {
                    add("agent" to "openai")
                    add("prompt" to text)
                    add("model" to to.model)
                    add("app" to wantsApp)
                    if (thinking.isNotEmpty()) add("effort" to thinking)
                    session?.let { add("session" to it) }
                    addAll(fields(to, key))
                }
                val started = withContext(Dispatchers.IO) { owner.obj("agentStart", *input.toTypedArray()).getString("id") }
                if (owner !== vault()) {
                    activity = ""
                    quietly(owner) { it.run("agentStop", "id" to started) }
                    return@launch
                }
                task = started
                prompt = ""
                turns += Turn(tr("You"), text)
                val answer = Turn(listOf(to.model, effortLabel(thinking)).filter { it.isNotEmpty() }.joinToString(" · "), "…")
                turns += answer
                activity = tr("Running")
                follow(owner, started, answer)
            } catch (cancel: CancellationException) { throw cancel }
            catch (e: Exception) { activity = tr("Could not start"); fail(e) }
            finally { starting = false }
        }
    }
    private fun follow(owner: Bridge, started: String, answer: Turn) {
        reading = scope.launch {
            try {
                while (true) {
                    delay(280)
                    val read = withContext(Dispatchers.IO) { owner.obj("agentRead", "id" to started) }
                    if (task != started) return@launch
                    val text = read.getString("text")
                    if (text.isNotEmpty() && text != answer.text) answer.text = text
                    if (!read.getBoolean("closed")) continue
                    val success = read.getBoolean("success")
                    if (success) read.optString("session").takeIf { it.isNotBlank() }?.let { session = it }
                    finished = started
                    files = if (success) read.getJSONArray("files").length() else 0
                    compares = success && text.isNotEmpty()
                    task = null
                    activity = if (success) "" else tr("Request failed")
                    return@launch
                }
            } catch (cancel: CancellationException) { throw cancel }
            catch (e: Exception) { stop(); fail(e) }
        }
    }
    var compares by mutableStateOf(false)
        private set
    fun stop() {
        val id = task ?: return
        task = null
        activity = tr("Stopped")
        turns.lastOrNull()?.let { if (it.text == "…") it.text = activity }
        quietly(vault()) { it.run("agentStop", "id" to id) }
        reading?.cancel()
    }
    private suspend fun release(owner: Bridge) {
        val id = finished ?: return
        finished = null
        files = 0
        compares = false
        withContext(Dispatchers.IO) { runCatching { owner.run("agentStop", "id" to id) } }
    }
    fun newChat() {
        if (busy) { activity = tr("Stop the current request first."); return }
        clear()
    }
    private fun clear(owner: Bridge = vault()) {
        val ended = finished
        val before = session
        finished = null
        files = 0
        compares = false
        session = null
        turns.clear()
        activity = ""
        if (ended != null || before != null) quietly(owner) {
            if (ended != null) it.run("agentStop", "id" to ended)
            if (before != null) it.run("agentForget", "session" to before)
        }
    }
    /** Another vault has nothing to do with this conversation. */
    fun leave() {
        stop()
        clear()
        prompt = ""
        asking = false
        shown = false
        expanded = false
    }
    private fun quietly(owner: Bridge, work: (Bridge) -> Unit) {
        // It also has to be done when the app that asked for it goes away.
        CoroutineScope(Dispatchers.IO).launch { runCatching { work(owner) } }
    }
}

internal fun effortLabel(effort: String) = when (effort) {
    "none" -> tr("None")
    "minimal" -> tr("Minimal")
    "low" -> tr("Low")
    "medium" -> tr("Medium")
    "high" -> tr("High")
    "xhigh" -> tr("Extra high")
    else -> effort
}
