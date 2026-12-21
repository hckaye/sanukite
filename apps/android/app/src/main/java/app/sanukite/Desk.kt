package app.sanukite

import android.app.Application
import android.net.Uri
import androidx.compose.runtime.*
import androidx.lifecycle.AndroidViewModel
import androidx.lifecycle.viewModelScope
import kotlinx.coroutines.*
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import org.json.JSONObject
import java.util.UUID
import java.time.LocalDateTime
import java.time.format.DateTimeFormatter

enum class Panel { CLOSED, NOTES, OUTLINE, COMMANDS, COMMAND_LIST, VAULT, SYNC, SYNC_REVIEW, RECOVERY, SYNC_HISTORY, CONFLICT, AD, PREVIEW }
enum class Mode(val title: String) { LIVE("ライブ"), RAW("原文"), READ("閲覧") }
data class Position(val path: String, val offset: Int, val scroll: Int, val end: Int = offset,
                    val search: SearchPosition? = null, val blank: Boolean = false)

class Desk(private val app: Application) : AndroidViewModel(app) {
    val official = Official(app)
    fun checkOfficial() {
        if (official.hasSession()) task { official.verify(vault) }
    }
    fun claim(reference: String) = viewModelScope.async { official.verify(vault, reference) }
    suspend fun reservePurchase(account: String) {
        val current = vault
        official.reservePurchase(current, account)
        check(current === vault && panel == Panel.SYNC && official.account?.uuid == account &&
            official.account?.active == false) { "アカウントと契約状態を確認してください。" }
    }
    fun signIn(open: (Uri) -> Unit) {
        cancelOAuth()
        task { open(official.begin(vault)) }
    }
    suspend fun deviceSignIn(show: (JSONObject) -> Unit) {
        cancelOAuth()
        official.device(vault, show)
    }
    suspend fun newKey() = io { it.obj("officialKey").getString("key") }
    fun linkOfficial(slot: String, secret: String) = transition {
        check(!linked && !external)
        cancelOAuth()
        official.connect(vault, slot, secret, key)
        reviewConnection("official", "Vault $slot")
    }
    fun deleteAccount(uuid: String) = transition {
        check(syncing?.isActive != true) { "同期完了後に操作してください" }
        official.delete(vault, uuid)
        if (provider == "official") disconnect()
    }
    private val prefs = app.getSharedPreferences("desk", 0)
    private val folders = Folders(app)
    private val serial = Mutex()
    private val parser = Mutex()
    private val folderLock = Mutex()
    private val queued = mutableSetOf<String>()
    private val stack = mutableStateListOf<Position>()
    private var idle: Job? = null
    private var captureJob: Job? = null
    private var analysis: Job? = null
    private var searching: Job? = null
    private var activeSearch: Pair<Bridge, String>? = null
    private var listing: Job? = null
    private var relations: Job? = null
    private var files = emptyList<Hit>()
    private var aliases = emptyList<Hit>()
    private var inventoryRevision = 0
    private var syncing: Job? = null
    private var scanning: Job? = null
    private var syncAgain = false
    private val edit = EditBuffer()
    val revision get() = edit.revision
    private var parsedRevision = -1L
    val annotationsReady get() = parsedRevision == revision
    private var vault = Bridge(app, prefs.getString("vault", null) ?: "メモ")
    private var key = PairKey(app, vault.name)

    var vaultName by mutableStateOf(vault.name)
    var vaults by mutableStateOf(listOf(vault.name))
    var panel by mutableStateOf(Panel.CLOSED)
    var mode by mutableStateOf(Mode.LIVE)
    var status by mutableStateOf("準備中")
    var linked by mutableStateOf(key.has())
    var external by mutableStateOf(folders.linked(vault.name))
    var provider by mutableStateOf(prefs.getString("provider." + vault.name, "").orEmpty())
    private var destination by mutableStateOf(prefs.getString("target." + vault.name, "").orEmpty())
    val syncTarget get() = destinationLabel(provider, destination)
    var syncGate by mutableStateOf(SyncGate.CHECKING)
        private set
    val canTransfer get() = linked && !external && syncGate == SyncGate.READY
    var syncRevision by mutableIntStateOf(0)
        private set
    private var linkGeneration = 0
    var syncRunning by mutableStateOf(false)
        private set
    private var waiting: Authorization? = null
    var deviceCode by mutableStateOf("")
    var visit by mutableStateOf("")
    var connection by mutableStateOf(if (external) "OS フォルダ" else if (linked) "接続を確認中" else "端末のみ")
    var problem by mutableStateOf("")
    var note by mutableStateOf(Note("", "", ""), referentialEqualityPolicy())
    var ready by mutableStateOf(false)
    var cursor = 0
    var cursorEnd = 0
    var scroll = 0
    val source get() = edit.text
    var display by mutableIntStateOf(0)
    var dirty by mutableStateOf(false)
    var structure by mutableStateOf(Structure(emptyList(), emptyList(), emptyList()), neverEqualPolicy())
    var query by mutableStateOf("")
        private set
    var hits by mutableStateOf<List<Hit>>(emptyList())
        private set
    var searchPage by mutableStateOf(SearchPage.first)
        private set
    var nextPage by mutableStateOf<SearchPage?>(null)
        private set
    var searchLoading by mutableStateOf(false)
        private set
    var searchError by mutableStateOf<String?>(null)
        private set
    var restoreList by mutableStateOf<SearchPosition?>(null)
    var indexing by mutableStateOf(false)
    var scanningFolder by mutableStateOf(false)
    var folderIssues by mutableStateOf(emptyList<FolderIssue>())
    var choices by mutableStateOf<List<String>>(emptyList())
    private var choiceHeading: String? = null
    var backlinks by mutableStateOf<List<String>>(emptyList())
    var records by mutableStateOf<List<JSONObject>>(emptyList())
    var proposal by mutableStateOf<JSONObject?>(null)
    var commandList by mutableStateOf<CommandList?>(null)
        private set
    var lastApproved by mutableStateOf<String?>(null)
    var matching by mutableStateOf<List<String>>(emptyList())
    var hasTree by mutableStateOf(folders.last() != null)
    var busy by mutableStateOf(false)
    val canGoBack get() = stack.isNotEmpty()
    private val current get() = Position(note.path, cursor, scroll, cursorEnd, blank = note.version.isEmpty())
    private fun available(bridge: Bridge) = bridge.vault.parentFile?.listFiles()?.filter { it.isDirectory && !it.name.startsWith('.') }
        ?.map { it.name }?.sorted().orEmpty()

    init { start() }
    private fun start(first: String? = null) {
        val name = vault.name
        val path = prefs.getString("$name.path", first).orEmpty()
        val cursor = prefs.getInt("$name.cursor", 0)
        val previous = Position(path, cursor, prefs.getInt("$name.scroll", 0), prefs.getInt("$name.end", cursor))
        task {
            val saved = try { if (path.isEmpty()) null else read(path) }
            catch (cancel: CancellationException) { throw cancel }
            catch (_: Exception) { problem = "直前のノートを開けません。端末の新規メモを開きました。"; null }
            show(saved ?: untitled(), if (saved != null) previous else null)
            refreshLibrary()
            vaults = io(::available)
        }
    }

    private fun untitled() = Note(
        LocalDateTime.now().format(DateTimeFormatter.ofPattern("yyyy-MM-dd HHmmss-SSS")) + ".md", "", ""
    )
    private fun task(action: suspend () -> Unit) = viewModelScope.launch {
        try { action() }
        catch (cancel: CancellationException) { throw cancel }
        catch (e: Exception) { problem = e.message ?: "操作を完了できませんでした" }
    }
    private suspend fun <T> io(work: suspend (Bridge) -> T): T {
        val selected = vault
        val result = withContext(Dispatchers.IO) { work(selected) }
        if (vault !== selected) throw CancellationException()
        return result
    }
    private suspend fun read(path: String) = io { it.obj("read", "path" to path).note() }

    private fun show(value: Note, position: Position? = null, heading: String? = null) {
        idle?.cancel()
        captureJob?.cancel()
        edit.load(value.text)
        note = value
        cursor = position?.offset?.coerceIn(0, source.length) ?: 0
        cursorEnd = position?.end?.coerceIn(0, source.length) ?: cursor
        scroll = position?.scroll ?: 0
        dirty = false
        display++
        ready = true
        status = if (note.version.isEmpty()) "新規メモ" else "端末に保存済み"
        closePanel()
        matching = emptyList()
        choices = emptyList()
        structure = Structure(emptyList(), emptyList(), emptyList())
        persist()
        analyze(heading)
        refresh()
        if (external && note.version.isNotEmpty()) reconcile(note.path)
    }
    private fun persist() {
        if (note.version.isEmpty()) return
        prefs.edit().putString("vault", vaultName).putString("$vaultName.path", note.path)
            .putInt("$vaultName.cursor", cursorEnd.coerceAtMost(cursor)).putInt("$vaultName.end", cursorEnd.coerceAtLeast(cursor))
            .putInt("$vaultName.scroll", scroll).apply()
    }
    fun changed(start: Int, removed: Int, inserted: Int, length: Int) {
        edit.changed(start, removed, inserted, length)
        dirty = true
        status = "編集中"
        idle?.cancel()
        captureJob?.cancel()
        analysis?.cancel()
        matching = emptyList()
    }
    fun snapshot(size: Int, composing: Boolean, immediate: Boolean, read: (Int, Int) -> String) {
        if (!dirty || (!edit.pending && edit.composing == composing)) return
        captureJob?.cancel()
        if (!edit.pending || immediate || size <= LONG_NOTE) {
            // Navigation and onPause must leave an immutable snapshot before the view goes away.
            captured(revision, if (edit.pending) read(0, size) else source, composing)
        } else {
            val capture = edit.capture(size, read)
            captureJob = task {
                val text = withContext(Dispatchers.Default) { capture.join() }
                captured(capture.revision, text, composing)
            }
        }
    }
    private fun captured(rev: Long, text: String, composing: Boolean) {
        if (!edit.accept(rev, text, composing)) return
        if (!composing) analyze()
        idle?.cancel()
        idle = task {
            delay(250)
            // Once Rust has started a commit we must observe the returned version.
            // Later keystrokes can replace the timer but must never cancel that commit.
            idle = null
            saveCaptured(rev)
        }
    }
    fun checkpoint(composing: Boolean) {
        persist()
        if (!dirty) return
        idle?.cancel()
        val rev = revision
        task { saveCaptured(rev, composing) }
    }
    private suspend fun saveCaptured(rev: Long, draft: Boolean = false) = serial.withLock {
        // A delayed writer may have waited for another commit while new keys arrived.
        if (!dirty || !edit.captured(rev)) return@withLock
        if (draft || edit.composing) {
            val base = note
            val body = source
            io { it.run("draft", "path" to base.path, "version" to base.version, "text" to body) }
        } else save()
    }
    private suspend fun save() {
        if (!dirty || edit.pending || edit.composing) return
        val base = note
        val text = source
        val rev = revision
        status = "保存中"
        try {
            val saved = io { it.obj("save", "path" to base.path, "version" to base.version, "text" to text).note() }
            if (base.path != note.path) return
            note = saved
            persist()
            if (edit.captured(rev)) {
                dirty = false
                status = "端末に保存済み"
                if (linked) sync()
                if (external) reconcile(saved.path)
            }
            if (base.version.isEmpty()) {
                inventoryRevision++
                if (files.none { it.path == saved.path }) files = listOf(Hit(saved.path)) + files
                search(query)
            }
            refresh(updateAliases = text.startsWith("---") || base.text.startsWith("---"))
        } catch (error: Exception) {
            status = "要確認・下書きを確認"
            throw error
        }
    }
    private fun transition(action: suspend () -> Unit) {
        if (busy) return
        busy = true
        task {
            try {
                serial.withLock {
                    save()
                    check(!dirty) { "入力の確定後に再試行してください" }
                    action()
                }
            } finally { busy = false }
        }
    }
    fun go(path: String? = null, origin: SearchPosition? = null, heading: String? = null) = transition {
        val from = current.copy(search = origin)
        val destination = if (path == null) untitled() else read(path)
        val term = origin?.query?.trim().orEmpty()
        val selected = if (term.isEmpty()) null else withContext(Dispatchers.Default) {
            val offset = destination.text.indexOf(term, ignoreCase = true)
            if (offset < 0) null else Position(destination.path, offset, 0, offset + term.length)
        }
        if (note.version.isNotEmpty() || origin != null) stack.add(from)
        show(destination, selected, heading)
    }
    fun closePanel() {
        commandList = null
        panel = Panel.CLOSED
    }
    fun back() {
        if (panel != Panel.CLOSED) closePanel()
        else if (canGoBack) transition {
            val position = stack.last()
            val previous = if (position.blank) Note(position.path, "", "") else read(position.path)
            stack.removeAt(stack.lastIndex)
            show(previous, position)
            position.search?.let {
                loadPage(it.query, it.page, it)
                if (it.sheet) panel = Panel.NOTES
            }
        }
    }
    fun jump(offset: Int) {
        if (!annotationsReady || edit.composing) return
        cursor = offset.coerceIn(0, source.length)
        cursorEnd = cursor
        scroll = 0
        display++
        panel = Panel.CLOSED
    }

    private fun analyze(heading: String? = null) {
        analysis?.cancel()
        val text = source
        val rev = revision
        val offset = cursor.coerceIn(0, text.length)
        val path = note.path
        analysis = task {
            // A running native parser cannot be interrupted. Keep only one active parse
            // and allow pending work for superseded revisions to be cancelled.
            if (text.length > LONG_NOTE && dirty) delay(90)
            val parsed = parser.withLock { io { it.parse(text, path) } }
            if (revision != rev) return@task
            parsedRevision = rev
            structure = parsed
            if (heading != null) {
                followHeading(heading)
                return@task
            }
            val suffix = text.substring((offset - 96).coerceAtLeast(0), offset)
            if (suffix.contains("[[")) {
                val typed = suffix.substringAfterLast("[[")
                if (typed.none { it == ']' || it == '\n' }) {
                    val paths = files
                    val titles = aliases
                    val matches = withContext(Dispatchers.Default) {
                        val headings = parsed.outline.asSequence().map { "#" + it.first }
                        val names = paths.asSequence().map { it.path.dropLast(3) }
                        val labels = titles.asSequence().map { it.path.dropLast(3) + "|" + it.snippet }
                        (headings + labels + names).filter { it.contains(typed, true) }.distinct().take(5).toList()
                    }
                    if (revision == rev) matching = matches
                }
            }
        }
    }
    private suspend fun loadAliases() {
        aliases = io { db -> db.list("aliases").objects().map { Hit(it.getString("path"), it.getString("title")) } }
    }
    fun refreshLibrary(index: Boolean = true) {
        inventoryRevision++
        if (listing?.isActive == true) return
        indexing = true
        listing = task {
            val owner = vault
            try {
                delay(120)
                var build = index
                do {
                    val generation = inventoryRevision
                    val names = io { db -> db.list("list").strings().map { Hit(it) } }
                    if (generation == inventoryRevision) {
                        files = names
                        search(query)
                    }
                    if (build) io { it.run("index") }
                    build = false
                    loadAliases()
                } while (generation != inventoryRevision)
                refresh()
            } finally { if (owner === vault) indexing = false }
        }
    }
    private fun refresh(updateAliases: Boolean = false) {
        relations?.cancel()
        val file = note.path
        backlinks = emptyList()
        relations = task {
            delay(100)
            if (updateAliases) loadAliases()
            if (query.isNotBlank()) search(query)
            val incoming = io { it.list("backlinks", "path" to file).strings() }
            if (note.path == file) backlinks = incoming
        }
    }
    private fun cancelSearch() {
        searching?.cancel()
        searchLoading = false
        val (db, id) = activeSearch ?: return
        activeSearch = null
        viewModelScope.launch(Dispatchers.IO) { runCatching { db.run("cancelSearch", "searchId" to id) } }
    }
    fun search(term: String) = loadPage(term, if (term == query) searchPage else SearchPage.first)
    fun turnPage(target: SearchPage) {
        if (query.isNotBlank() && (target === searchPage.previous || target === nextPage)) loadPage(query, target)
    }
    private fun loadPage(term: String, page: SearchPage, restore: SearchPosition? = null) {
        val typed = query != term
        cancelSearch()
        searchError = null
        if (typed || page !== searchPage || restore != null) {
            hits = emptyList()
            nextPage = null
            restoreList = restore
        }
        query = term
        searchPage = page
        if (term.isBlank()) { hits = files; return }
        val needle = term.trim()
        searchLoading = true
        searching = task {
            if (typed && restore == null) delay(45)
            val pending = vault to UUID.randomUUID().toString()
            activeSearch = pending
            try {
                // Rust ranks and deduplicates names, aliases and body matches across pages.
                val result = io { it.searchPage(needle, pending.second, page.cursor) }
                currentCoroutineContext().ensureActive()
                if (activeSearch !== pending || query != term || page !== searchPage) return@task
                nextPage = page.following(result)
                hits = result.items
            } catch (error: Exception) {
                currentCoroutineContext().ensureActive()
                if (activeSearch === pending) searchError = error.message ?: "検索に失敗しました。"
            } finally {
                if (activeSearch === pending) {
                    activeSearch = null
                    searchLoading = false
                }
            }
        }
    }
    private fun followHeading(title: String) {
        val heading = structure.outline.firstOrNull { it.first.equals(title, true) }
        if (heading != null && annotationsReady) jump(heading.second) else problem = "見出しが見つかりません"
    }
    fun chooseLink(path: String) = go(path, heading = choiceHeading)
    fun resolve(target: String) = task {
        val heading = target.substringAfter('#', "").takeIf { it.isNotEmpty() }?.let { Uri.decode(it) }
        if (target.startsWith("#")) {
            followHeading(heading.orEmpty())
            return@task
        }
        val generation = display
        val found = io { it.list("resolve", "target" to target).strings() }
        if (generation != display) return@task
        choiceHeading = heading
        choices = found
        when (choices.size) {
            0 -> problem = "該当するノートはありません"
            1 -> chooseLink(choices.first())
            else -> panel = Panel.OUTLINE
        }
    }
    fun rename(path: String) = transition {
        check(!external) { "外部フォルダでは保存元で改名し、新たに取り込んでください。" }
        check(note.version.isNotEmpty()) { "最初の行を入力してから変更してください" }
        val base = note
        val to = if (path.endsWith(".md", true)) path else "$path.md"
        show(io { it.obj("rename", "path" to base.path, "version" to base.version, "to" to to).note() }, current)
        refreshLibrary(index = false)
    }
    fun trash() = transition {
        check(!external) { "外部フォルダの削除は保存元で行ってください。" }
        val base = note
        if (base.version.isNotEmpty()) io { it.run("delete", "path" to base.path, "version" to base.version) }
        stack.clear()
        show(untitled())
        refreshLibrary(index = false)
    }
    fun attach(uri: Uri, insert: (String) -> Unit) = transition {
        val path = io { folders.attach(it, uri) }
        insert("![[${path}]]")
        if (external) reconcile(path)
    }

    fun command(command: BundledCommand, start: Int, end: Int) = transition {
        val base = note
        val generation = display
        val result = io { it.command(base, command, start, end) }
        if (panel != Panel.COMMANDS || display != generation || note.version != base.version || dirty) return@transition
        when (command) {
            BundledCommand.MARKDOWN_LIST -> {
                proposal = result
                panel = Panel.PREVIEW
            }
            BundledCommand.TASK_LIST -> {
                commandList = CommandList(result)
                panel = Panel.COMMAND_LIST
            }
        }
    }
    fun review(accept: Boolean) = transition {
        val id = checkNotNull(proposal).getString("id")
        if (accept) {
            val value = io { it.obj("approve", "id" to id).note() }
            lastApproved = id
            show(value, current)
        } else io { it.run("reject", "id" to id) }
        proposal = null
        panel = Panel.CLOSED
    }
    fun undoCommand() = transition {
        val id = checkNotNull(lastApproved)
        show(io { it.obj("undo", "id" to id).note() })
        lastApproved = null
    }
    fun recoveries() = task {
        val path = note.path
        records = io { db ->
            val drafts = db.list("drafts").objects()
            val history = db.list("history", "path" to path).objects()
            drafts + history
        }
        panel = Panel.RECOVERY
    }
    val hasSyncHistory get() = canTransfer && provider == "official" && note.path.endsWith(".md", true)

    private suspend fun <T> authenticated(work: (Bridge, String) -> T): T {
        val selected = vault
        val generation = linkGeneration
        val store = key
        suspend fun request() = io { work(it, store.read()) }
        return try { request() } catch (_: Unauthorized) {
            currentCoroutineContext().ensureActive()
            if (selected !== vault || !linked || generation != linkGeneration) throw CancellationException()
            renew()
            if (selected !== vault || !linked || generation != linkGeneration) throw CancellationException()
            request()
        }
    }
    private suspend fun <T> historyRead(work: (Bridge, String, String) -> T): T {
        val selected = vault
        val path = note.path
        val generation = revision
        fun checkSelection() {
            if (selected !== vault || revision != generation || note.path != path ||
                panel != Panel.SYNC_HISTORY || !hasSyncHistory) throw CancellationException()
        }
        checkSelection()
        val result = authenticated { db, secret -> work(db, secret, path) }
        checkSelection()
        return result
    }
    suspend fun syncHistory(before: Long) = historyRead { db, secret, path ->
        db.list("officialHistory", "credentials" to secret, "path" to path, "before" to before).objects().map {
            SyncVersion(it.getLong("seq"), it.getLong("created"), it.getLong("size"))
        }
    }
    suspend fun syncRevision(seq: Long): String? = historyRead { db, secret, path ->
        val value = db.obj("officialRevision", "credentials" to secret, "path" to path, "seq" to seq)
        if (value.isNull("text")) null else value.getString("text")
    }
    fun copyRecovery(text: String) = task {
        val selected = vault
        val generation = revision
        serial.withLock {
            if (selected !== vault || !edit.captured(generation) || busy) return@withLock
            if (dirty) {
                val current = note
                val body = source
                io { it.run("draft", "path" to current.path, "text" to body, "version" to current.version) }
            }
            val copy = untitled()
            val saved = io { it.obj("save", "path" to copy.path, "text" to text, "version" to "").note() }
            if (edit.captured(generation)) show(saved) else problem = "別名で保存しました　" + saved.path
            refreshLibrary(index = false)
        }
    }

    fun openVault(name: String, create: Boolean = false) = transition {
        check(name.matches(Regex("[\\p{L}\\p{N}_ -]{1,64}")) && name.isNotBlank())
        if (create) check(name !in vaults) { "同名の Vault があります" }
        switch(Bridge(app, name))
    }
    private fun switch(next: Bridge, first: String? = null) {
        check(!folderLock.isLocked) { "フォルダ保存を待ってください" }
        syncing?.cancel()
        syncAgain = false
        syncing = null
        syncRunning = false
        syncGate = SyncGate.CHECKING
        linkGeneration++
        syncRevision++
        listing?.cancel()
        cancelSearch()
        relations?.cancel()
        idle?.cancel()
        captureJob?.cancel()
        analysis?.cancel()
        files = emptyList()
        aliases = emptyList()
        restoreList = null
        folderIssues = emptyList()
        vault = next
        vaultName = next.name
        key = PairKey(app, next.name)
        cancelOAuth()
        provider = prefs.getString("provider." + next.name, "").orEmpty()
        destination = prefs.getString("target." + next.name, "").orEmpty()
        linked = key.has()
        external = folders.linked(next.name)
        connection = if (external) "OS フォルダ" else if (linked) "接続を確認中" else "端末のみ"
        prefs.edit().putString("vault", vaultName).apply()
        stack.clear()
        query = ""
        hits = emptyList()
        searchPage = SearchPage.first
        nextPage = null
        searchError = null
        ready = false
        note = Note("", "", "")
        edit.load("")
        lastApproved = null
        closePanel()
        start(first)
    }
    fun copyIn(uri: Uri? = folders.last(), live: Boolean = false) = transition {
        val next = io {
            val target = Bridge(app, "取込-" + UUID.randomUUID().toString().take(8))
            target to folders.copyIn(checkNotNull(uri), target, live)
        }
        hasTree = true
        switch(next.first, next.second)
    }
    fun detachTree() = transition {
        check(!folderLock.isLocked) { "フォルダへの保存を待ってください" }
        io { folders.detach(it.name) }
        external = false
        folderIssues = emptyList()
        connection = "端末のみ"
    }
    fun stopScan() { scanning?.cancel() }
    private suspend fun editing(path: String) = withContext(Dispatchers.Main.immediate) { path == note.path && dirty }
    fun scanFolder(uri: Uri? = null) {
        if (!external || scanningFolder) return
        val selected = vault
        scanningFolder = true
        scanning = task {
            try {
                folderLock.withLock {
                    if (selected !== vault || !external) return@withLock
                    problem = ""
                    connection = "照合中"
                    folderIssues = withContext(Dispatchers.IO) {
                        if (uri != null) folders.reconnect(selected.name, uri)
                        folders.scan(selected, ::editing)
                    }
                    connection = if (folderIssues.isEmpty()) "フォルダと照合済み" else "要確認"
                }
            } catch (cancel: CancellationException) { connection = "照合を中断"; throw cancel }
            catch (e: Exception) {
                connection = "要確認"
                problem = if (e is SecurityException) "同じフォルダを選び直してください。" else e.message ?: "保存先を確認してください。"
            } finally {
                if (selected === vault) {
                    scanningFolder = false
                    refreshLibrary(index = false)
                    if (external && !dirty && note.version.isNotEmpty()) refreshCurrent(note.path)
                }
            }
        }
    }
    private fun refreshCurrent(path: String) = task {
        val rev = revision
        val latest = read(path)
        if (!dirty && revision == rev && path == note.path && latest.version != note.version) show(latest, current)
    }
    fun keepBoth(path: String) = transition {
        check(external && !scanningFolder)
        val copy = folderLock.withLock { checkNotNull(io { folders.reconcile(it, path, keepBoth = true) }) }
        folderIssues = folderIssues.filterNot { it.path == path }
        connection = if (folderIssues.isEmpty()) "端末に両版を保存" else "要確認"
        if (path == note.path) show(read(path), current)
        refreshLibrary(index = false)
        problem = "端末の版は $copy に保存しました。別名のコピーを送信するには全体を照合してください。"
    }
    private fun reconcile(path: String) {
        if (!external || path.isBlank()) return
        val root = vault
        val id = root.name + "/" + path
        queued += id
        task {
            folderLock.withLock {
                if (!queued.remove(id) || vault !== root || !external) return@withLock
                connection = "照合中"
                try {
                    io { folders.reconcile(it, path, skip = ::editing) }
                    folderIssues = folderIssues.filterNot { it.path == path }
                    connection = if (folderIssues.isEmpty()) "フォルダに保存済み" else "要確認"
                    if (path == note.path && !dirty) {
                        refreshCurrent(path)
                    }
                } catch (cancel: CancellationException) {
                    throw cancel
                } catch (error: Exception) {
                    connection = "要確認"
                    val reason = if (error is FolderSizeException) error.message else null
                    folderIssues = folderIssues.filterNot { it.path == path } + FolderIssue(path, error is FolderConflict, reason)
                    if (error is SecurityException) error("端末の版を保持しました。同期画面で同じフォルダを選び直してください。")
                    throw error
                }
            }
        }
    }
    fun export(uri: Uri) = transition {
        io { folders.export(uri, it) }
        problem = "フォルダを書き出しました"
    }
    suspend fun inviteOrigin(invite: String) = io {
        try { it.obj("inspectInvite", "invite" to invite).getString("origin") }
        catch (_: IllegalStateException) { "" }
    }
    fun pair(invite: String, pin: String) = transition {
        check(!linked && !external)
        cancelOAuth()
        val store = key
        val origin = io {
            val pair = it.obj("pair", "invite" to invite.trim(), "pin" to pin, "device" to "Android", "review" to true)
            val target = pair.getString("origin")
            store.write(pair.getString("credentials"))
            target
        }
        reviewConnection("", origin)
    }
    fun unlink(expectedPending: Int) = transition {
        check(linked && panel == Panel.SYNC)
        check(syncing?.isActive != true) { "同期完了後に解除できます" }
        val count = io { it.obj("status").getInt("pending") }
        if (count != expectedPending) {
            syncRevision++
            error("未送信の件数が変わりました。もう一度確認してください。")
        }
        disconnect()
    }
    private suspend fun disconnect() {
        val store = key
        val cloud = provider == "official"
        io { it.run("disconnect"); store.clear(); if (cloud) official.clearVault(it.name) }
        rememberProvider("", "")
        linkGeneration++
        syncGate = SyncGate.CHECKING
        linked = false
        connection = "端末のみ"
    }
    private fun rememberProvider(name: String, target: String) {
        provider = name
        destination = target
        prefs.edit().putString("provider." + vaultName, name).putString("target." + vaultName, target).apply()
    }
    private fun reviewConnection(name: String, target: String) {
        rememberProvider(name, target)
        linkGeneration++
        syncGate = SyncGate.REVIEW
        linked = true
        problem = ""
        connection = "同期の承認待ち"
        if (panel == Panel.SYNC) panel = Panel.SYNC_REVIEW
    }
    fun openSyncReview() = transition {
        if (panel == Panel.SYNC && linked && syncGate == SyncGate.REVIEW) {
            problem = ""
            panel = Panel.SYNC_REVIEW
        }
    }
    suspend fun previewSync(): SyncPreview {
        val generation = linkGeneration
        fun checkSelection() {
            if (panel != Panel.SYNC_REVIEW || generation != linkGeneration || !linked ||
                syncGate != SyncGate.REVIEW) throw CancellationException()
        }
        checkSelection()
        val preview = authenticated { db, credentials ->
            SyncPreview(db.obj("syncPreview", "credentials" to credentials), generation)
        }
        checkSelection()
        return preview
    }
    fun approveSync(preview: SyncPreview) = transition {
        check(linked && panel == Panel.SYNC_REVIEW && syncGate == SyncGate.REVIEW &&
            preview.generation == linkGeneration) { "接続先を確認してください。" }
        io { it.run("approveSync", "token" to preview.token) }
        syncGate = SyncGate.READY
        problem = ""
        if (panel == Panel.SYNC_REVIEW) panel = Panel.SYNC
        sync()
    }
    suspend fun syncDetails(): SyncDetails {
        val generation = linkGeneration
        val details = io { SyncDetails(it.obj("syncDetails")) }
        if (generation != linkGeneration || panel != Panel.SYNC || !linked) throw CancellationException()
        if (details.gate == SyncGate.REVIEW) applySyncGate(details.gate)
        return details
    }
    fun beginOAuth(source: String, folder: String, open: (String) -> Unit) = task {
        check(!linked && waiting == null)
        official.cancel()
        val auth = io { db -> Authorization.begin(app, db, source, folder) }
        if (linked || waiting != null) return@task
        waiting = auth
        deviceCode = auth.userCode
        visit = auth.url
        if (deviceCode.isEmpty()) open(visit)
    }
    fun cancelOAuth() {
        waiting = null
        deviceCode = ""
        visit = ""
    }
    fun completeOAuth(callback: String) {
        if (official.awaitingCallback) {
            task { official.complete(vault, callback) }
            return
        }
        val auth = waiting ?: return
        if (linked || busy || callback.isBlank() != auth.userCode.isNotEmpty()) return
        if (auth.earliestMillis > android.os.SystemClock.elapsedRealtime()) {
            problem = "認証を終えてから数秒後に再試行してください"
            return
        }
        transition {
            val store = key
            val credentials = io { it.obj("oauthComplete", "pending" to auth.pending, "callback" to callback, "review" to true)
                .getString("credentials") }
            check(auth === waiting)
            io { store.write(credentials) }
            cancelOAuth()
            reviewConnection(auth.provider, auth.folder)
        }
    }
    private suspend fun renew() {
        check(provider.isNotBlank()) { "端末の登録を確認してください" }
        val store = key
        if (provider == "official") official.renew(vault, store)
        else io {
            val updated = it.obj("refresh", "credentials" to store.read()).getString("credentials")
            currentCoroutineContext().ensureActive()
            store.write(updated)
        }
    }
    fun refreshOAuth() = transition {
        check(syncing?.isActive != true)
        renew()
        if (syncGate == SyncGate.REVIEW && panel == Panel.SYNC) panel = Panel.SYNC_REVIEW else sync()
    }
    suspend fun watch() {
        if (!canTransfer || provider.isNotEmpty()) return
        val selected = vault
        val store = key
        var backoff = 2000L
        while (currentCoroutineContext().isActive && selected === vault && canTransfer && provider.isEmpty()) {
            try {
                io { it.run("watch", "credentials" to store.read()) }
                sync()
                syncing?.join()
                backoff = 2000L
                delay(300)
            } catch (cancel: CancellationException) { throw cancel }
            catch (_: Unauthorized) { if (selected === vault && canTransfer) connection = "要確認・再接続"; return }
            catch (_: Exception) {
                delay(backoff)
                backoff = minOf(60000, backoff * 2)
            }
        }
    }
    private fun applySyncGate(gate: SyncGate): Boolean {
        syncGate = gate
        check(gate != SyncGate.CHECKING) { "接続状態を確認してください。" }
        if (gate == SyncGate.REVIEW) connection = "同期の承認待ち"
        return canTransfer
    }
    fun sync() {
        if (external) {
            if (!dirty && note.version.isNotEmpty()) reconcile(note.path)
            return
        }
        if (!linked) return
        if (syncGate == SyncGate.REVIEW) { syncRevision++; return }
        if (syncing?.isActive == true) { syncAgain = true; return }
        val selected = vault
        syncing = task {
            syncRunning = true
            try {
                if (syncGate == SyncGate.CHECKING) {
                    if (!applySyncGate(io { SyncGate.from(it.obj("status")) })) return@task
                }
                connection = "同期中"
                val state = authenticated { db, secret -> db.obj("sync", "credentials" to secret) }
                if (!applySyncGate(SyncGate.from(state))) return@task
                connection = when {
                    state.getInt("conflicts") > 0 -> "要確認"
                    state.getInt("pending") > 0 -> "送信待ち"
                    else -> "同期済み"
                }
                val base = note
                if (!dirty && base.version.isNotEmpty()) {
                    val rev = revision
                    val fresh = read(base.path)
                    if (note === base && edit.captured(rev) && !dirty && fresh.version != base.version) {
                        val visible = panel
                        show(fresh, current)
                        if (visible == Panel.SYNC) panel = visible
                    }
                }
                if (state.optInt("received") > 0) refreshLibrary(index = false)
            } catch (e: Exception) {
                if (e !is CancellationException && selected === vault) {
                    connection = if (canTransfer) "送信待ち・再試行" else "接続を要確認"
                }
                throw e
            } finally {
                if (selected === vault && currentCoroutineContext().isActive) {
                    syncing = null
                    syncRunning = false
                    syncRevision++
                    if (syncAgain) { syncAgain = false; sync() }
                }
            }
        }
    }
    fun conflicts() = task {
        records = io { it.list("conflicts").objects() }
        panel = Panel.CONFLICT
    }
    fun resolveConflict(id: String, choice: String, text: String) = transition {
        io { it.run("resolveConflict", "id" to id, "choice" to choice, "text" to text) }
        panel = Panel.CLOSED
        refreshLibrary(index = false)
        sync()
    }
}
