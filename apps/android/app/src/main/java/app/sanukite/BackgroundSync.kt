package app.sanukite

import android.app.job.JobInfo
import android.app.job.JobParameters
import android.app.job.JobScheduler
import android.app.job.JobService
import android.content.ComponentName
import android.content.Context
import kotlinx.coroutines.*
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import org.json.JSONObject
import java.util.UUID
import java.util.WeakHashMap
import java.util.concurrent.TimeUnit

/** One persistent job for all opted-in vaults. No names, credentials or paths in JobScheduler. */
internal object BackgroundSync {
    private const val JOB_ID = 7416
    private val settings = Mutex()
    private val transfer = Mutex()
    private val io = CoroutineScope(SupervisorJob() + Dispatchers.IO)
    private fun prefs(context: Context) = context.getSharedPreferences("backgroundSync", Context.MODE_PRIVATE)
    private fun names(context: Context) = prefs(context).getStringSet("vaults", emptySet()).orEmpty()
    fun enabled(context: Context, name: String) = name in names(context)

    private fun schedule(context: Context, needed: Boolean) {
        val scheduler = checkNotNull(context.getSystemService(JobScheduler::class.java))
        if (!needed) {
            scheduler.cancel(JOB_ID)
            return
        }
        if (scheduler.getPendingJob(JOB_ID) != null) return
        val info = JobInfo.Builder(JOB_ID, ComponentName(context, VaultSyncService::class.java))
            .setPeriodic(TimeUnit.MINUTES.toMillis(30))
            .setRequiredNetworkType(JobInfo.NETWORK_TYPE_ANY)
            .setRequiresBatteryNotLow(true)
            .setRequiresStorageNotLow(true)
            .setPersisted(true)
            .build()
        check(scheduler.schedule(info) == JobScheduler.RESULT_SUCCESS) { tr("Couldn’t schedule background sync.") }
    }

    suspend fun set(context: Context, vault: Bridge, enable: Boolean) {
        if (!enable && current?.db?.name == vault.name) interrupt()
        withContext(Dispatchers.IO) {
            settings.withLock {
                val old = names(context)
                if (enable) {
                    check(!Folders(context).linked(vault.name) && PairKey(context, vault.name).has() &&
                        SyncGate.from(vault.obj("status")) == SyncGate.READY) { tr("Check the connection details.") }
                    schedule(context, true)
                } else if (vault.name !in old) return@withLock
                val updated = if (enable) old + vault.name else old - vault.name
                check(prefs(context).edit().putStringSet("vaults", updated).remove("blocked/" + vault.name).commit())
                if (updated.isEmpty()) schedule(context, false)
            }
        }
    }

    // The service and activities share a process. Consult paused editors too: a pending IME
    // composition may not have reached the core's draft table when the app leaves the screen.
    private val editors = WeakHashMap<Desk, Unit>()
    private val changed = mutableSetOf<String>()
    private var visible = 0
    private class Request(val db: Bridge, val owner: Job, val id: String = UUID.randomUUID().toString()) {
        @Volatile var stopped = false
        @Volatile var finished = false
    }
    @Volatile private var current: Request? = null
    fun register(desk: Desk) { editors[desk] = Unit }
    fun unregister(desk: Desk) { editors.remove(desk) }
    fun enter(context: Context) {
        visible++
        interrupt()
        io.launch {
            runCatching { settings.withLock { if (names(context).isNotEmpty()) schedule(context, true) } }
        }
    }
    fun leave() { visible-- }
    fun interrupt(owner: Job? = null) {
        val active = current ?: return
        if (active.stopped || owner != null && owner !== active.owner) return
        active.stopped = true
        // A stop can arrive between dispatch to JNI and registration of the sync ID.
        io.launch {
            while (!active.finished) {
                val accepted = runCatching { active.db.run("cancelSync", "syncId" to active.id) }.getOrNull()
                if (accepted == true) break
                delay(100)
            }
        }
    }
    suspend fun awaitIdle(name: String) = transfer.withLock { changed.remove(name) }
    fun authenticated(context: Context, name: String) {
        if (prefs(context).contains("blocked/$name")) prefs(context).edit().remove("blocked/$name").apply()
    }

    // Returned only to the caller. No exception messages, file paths or credentials in diagnostics.
    internal enum class Outcome {
        COMPLETED, DISABLED, FOREGROUND, EDITING, STOPPED, EXPIRED, UNLINKED, UNAUTHORIZED,
        EXTERNAL, VAULT_UNAVAILABLE, CREDENTIALS, INVALID_STATUS, REVIEW, PENDING_DELETES,
        CONFLICTS, DRAFTS, DEFERRED, TRANSFER_FAILED
    }
    internal data class Pass(val outcome: Outcome, val received: Int = 0, val sent: Int = 0)

    private fun blocked(status: JSONObject): Outcome? {
        when (SyncGate.from(status)) {
            SyncGate.CHECKING -> return Outcome.UNLINKED
            SyncGate.REVIEW -> return Outcome.REVIEW
            SyncGate.READY -> Unit
        }
        for ((field, reason) in listOf("pendingDeletes" to Outcome.PENDING_DELETES,
            "conflicts" to Outcome.CONFLICTS, "drafts" to Outcome.DRAFTS)) {
            when (val count = status.opt(field)) {
                0, 0L -> continue
                is Int, is Long -> return if ((count as Number).toLong() > 0) reason else Outcome.INVALID_STATUS
                else -> return Outcome.INVALID_STATUS
            }
        }
        return null
    }

    internal fun ready(status: JSONObject) = blocked(status) == null

    private fun paused(name: String, deadline: Long) = when {
        visible != 0 -> Outcome.FOREGROUND
        System.currentTimeMillis() >= deadline -> Outcome.EXPIRED
        editors.keys.any { it.vaultName == name && !it.allowsBackgroundSync } -> Outcome.EDITING
        else -> null
    }

    private suspend fun syncOne(context: Context, name: String, deadline: Long, owner: Job): Pass {
        paused(name, deadline)?.let { return Pass(it) }
        var failure = Outcome.VAULT_UNAVAILABLE
        try {
            return transfer.withLock {
                if (!enabled(context, name)) return@withLock Pass(Outcome.DISABLED)
                if (Folders(context).linked(name)) return@withLock Pass(Outcome.EXTERNAL)
                if (prefs(context).getBoolean("blocked/$name", false)) return@withLock Pass(Outcome.UNAUTHORIZED)
                val db = withContext(Dispatchers.IO) { Bridge(context, name, create = false) }
                failure = Outcome.INVALID_STATUS
                val status = withContext(Dispatchers.IO) { db.obj("status") }
                blocked(status)?.let { return@withLock Pass(it) }
                failure = Outcome.CREDENTIALS
                val credentials = withContext(Dispatchers.IO) {
                    val provider = context.getSharedPreferences("desk", Context.MODE_PRIVATE).getString("provider.$name", "")
                    if (provider == "official" && !Official(context).matchesSession(name)) return@withContext null
                    PairKey(context, name).read()
                } ?: return@withLock Pass(Outcome.UNAUTHORIZED)
                paused(name, deadline)?.let { return@withLock Pass(it) }
                val request = Request(db, owner)
                current = request
                failure = Outcome.TRANSFER_FAILED
                try {
                    withContext(Dispatchers.IO) {
                        ensureActive()
                        if (request.stopped || !enabled(context, name)) return@withContext Pass(Outcome.STOPPED)
                        val result = db.obj("sync", "credentials" to credentials, "background" to true,
                            "syncId" to request.id, "deadlineMs" to deadline)
                        val state = if (result.optBoolean("deferred")) Outcome.DEFERRED else Outcome.COMPLETED
                        Pass(state, result.getInt("received"), result.getInt("sent"))
                    }
                } finally {
                    // A cancelled pass may still have received changes before the last HTTP request.
                    request.finished = true
                    if (request.stopped) failure = Outcome.STOPPED
                    changed.add(name)
                    current = null
                }
            }
        } catch (cancel: CancellationException) { throw cancel }
        catch (_: Unauthorized) {
            // Only a successful foreground sign-in or sync may resume background requests.
            prefs(context).edit().putBoolean("blocked/$name", true).apply()
            return Pass(Outcome.UNAUTHORIZED)
        } catch (_: Exception) {
            return Pass(if (System.currentTimeMillis() >= deadline) Outcome.EXPIRED else failure)
        }
    }

    suspend fun run(context: Context): Map<String, Pass> {
        val owner = currentCoroutineContext().job
        val deadline = System.currentTimeMillis() + TimeUnit.MINUTES.toMillis(3)
        val selected = withContext(Dispatchers.IO) { names(context).toList() }
        return withContext(Dispatchers.Main.immediate) {
            selected.associateWith { name ->
                ensureActive()
                syncOne(context, name, deadline, owner)
            }
        }
    }
}

class VaultSyncService : JobService() {
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main)
    private var work: Job? = null
    override fun onStartJob(params: JobParameters): Boolean {
        work = scope.launch {
            try { BackgroundSync.run(applicationContext) }
            finally { if (isActive) jobFinished(params, false) }
        }
        return true
    }
    override fun onStopJob(params: JobParameters): Boolean {
        work?.let { BackgroundSync.interrupt(it); it.cancel() }
        return false
    }
    override fun onDestroy() {
        work?.takeIf { it.isActive }?.let { BackgroundSync.interrupt(it) }
        scope.cancel()
        super.onDestroy()
    }
}
