package app.sanukite

import android.app.Application
import android.content.ClipData
import android.content.Intent
import android.graphics.Bitmap
import android.graphics.ImageDecoder
import android.net.Uri
import android.os.Parcelable
import android.os.SystemClock
import android.widget.EditText
import androidx.compose.runtime.*
import androidx.core.content.FileProvider
import androidx.lifecycle.AndroidViewModel
import androidx.lifecycle.viewModelScope
import kotlinx.coroutines.*
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import org.json.JSONArray
import org.json.JSONObject
import java.io.File
import java.util.UUID
import java.time.LocalDateTime
import java.time.format.DateTimeFormatter
import java.util.Locale

enum class Panel { CLOSED, NOTES, OPEN, TABS, BOOKMARKS, TEMPLATES, OUTLINE, TAGS, GRAPH, PROPERTIES, COMMANDS, COMMAND_LIST, AGENT, AI, SETTINGS, VAULT, SYNC, SYNC_REVIEW, RECOVERY, MISSING, SYNC_HISTORY, CONFLICT, AD, PREVIEW, REVIEW, ATTACHMENT, SOURCES, APP, SHORTCUTS, ABOUT, LICENCES }
enum class Mode(private val label: String) {
    LIVE("Live preview"), RAW("Source"), SPLIT("Split view"), READ("Reading view");
    val title get() = tr(label)
}
/** What Android can pass from app to app in one piece. */
private const val LONGEST_SHARE = 100_000
/** For so long a file can be gone while another program writes it again. */
private const val MOMENT = 2_000L
/** The page before stays no longer than this while the looks of the next one are read. */
private const val LOOKS = 150L
data class Position(val path: String, val offset: Int, val scroll: Int, val end: Int = offset,
                    val search: SearchPosition? = null, val blank: Boolean = false, val place: Spot? = null,
                    /** Where the tab stood before it was closed. */
                    val tab: Int = -1,
                    /** That it was pinned then. */
                    val pin: Boolean = false)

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
            official.account?.active == false) { tr("Check your account and subscription.") }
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
        check(syncing?.isActive != true) { tr("Wait for sync to finish.") }
        BackgroundSync.awaitIdle(vaultName)
        official.delete(vault, uuid)
        if (provider == "official") disconnect()
    }
    private val prefs = app.getSharedPreferences("desk", 0)
    val preferences = EditorPreferences(prefs)
    /** The conversation of the AI panel. */
    internal val agent = AgentChat(app, prefs, viewModelScope, { vault }) { problem = it.forDisplay() }
    private val folders = Folders(app)
    private val serial = Mutex()
    private val parser = Mutex()
    private val folderLock = Mutex()
    private val queued = mutableSetOf<String>()
    private val stack = mutableStateListOf<Position>()
    private val ahead = mutableStateListOf<Position>()
    private val recentlyClosed = mutableStateListOf<Position>()
    private val tabPositions = mutableMapOf<String, Position>()
    internal val texts = TabTexts()
    /** The notes of tabs as they were left, to find them again when another program moved them. */
    private val known = TabTexts(2_000_000)
    val tabs = mutableStateListOf<String>()
    /** A note without a name has a tab as well, beside the others. */
    val unnamedTab get() = ready && note.version.isEmpty() && tabs.isNotEmpty()
    val tabCount get() = tabs.size + if (unnamedTab) 1 else 0
    var pinned by mutableStateOf<Set<String>>(emptySet())
        private set
    var folderPaths by mutableStateOf<List<String>>(emptyList())
        private set
    var bookmarks by mutableStateOf<List<String>>(emptyList())
        private set
    var templates by mutableStateOf<List<String>>(emptyList())
        private set
    /** Nobody chose a folder for templates, and none has the usual name. */
    var templatesNowhere by mutableStateOf(false)
        private set
    /** The order of the list of notes. Every vault has its own. */
    internal var order by mutableStateOf(SortOrder.NAME)
        private set
    private var chosenFolder by mutableStateOf<String?>(null)
    /** Where new attachments go. Every vault has its own place. Empty is the root. */
    val attachmentFolder get() = chosenFolder ?: tr("Attachments")
    /** Null takes the usual place again. */
    internal fun attachTo(folder: String?) {
        chosenFolder = folder?.takeIf { it != tr("Attachments") }
        prefs.edit().putString("$vaultName.attachments", chosenFolder).apply()
    }
    var collapsedFolders by mutableStateOf<Set<String>>(emptySet())
        private set
    var findOpen by mutableStateOf(false)
    var replaceOpen by mutableStateOf(false)
    var findRevision by mutableLongStateOf(0)
        private set
    private var idle: Job? = null
    private var captureJob: Job? = null
    private var analysis: Job? = null
    private var searching: Job? = null
    private var activeSearch: Pair<Bridge, String>? = null
    private var listing: Job? = null
    private var relations: Job? = null
    /** The notes and the attachments in the order of the list. */
    internal var entries by mutableStateOf(emptyList<Hit>(), referentialEqualityPolicy())
        private set
    private val files by derivedStateOf { entries.filterNot { isAttachment(it.path) } }
    /** The list shows attachments among the notes. Every vault has its own choice. */
    var attachmentsShown by mutableStateOf(false)
        private set
    fun showAttachments(shown: Boolean) {
        attachmentsShown = shown
        prefs.edit().putBoolean("$vaultName.attachmentsShown", shown).apply()
    }
    /** True once the whole list was read. */
    var listed by mutableStateOf(false)
        private set
    val emptyVault get() = listed && files.isEmpty()
    internal val notePaths by derivedStateOf { files.map { it.path } }
    /** The notes before the open one, the last one first, then the other tabs. */
    internal val recentPaths get() = (stack.map { it.path }.asReversed() + tabs.asReversed()).distinct() - note.path
    /** Other names of notes, by their path. */
    internal suspend fun aliases(): Map<String, List<String>> = try {
        io { it.list("aliases").objects() }.groupBy({ it.getString("path") }, { it.getString("title") })
    } catch (cancel: CancellationException) { throw cancel }
    catch (_: Exception) { emptyMap() }
    /** The number of suggested changes that wait for a decision. */
    var waitingChanges by mutableIntStateOf(0)
        private set
    private fun countChanges() = viewModelScope.launch {
        try { waitingChanges = io { it.list("proposals").length() } }
        catch (cancel: CancellationException) { throw cancel }
        catch (_: Exception) { }
    }
    private var inventoryRevision = 0
    private var syncing: Job? = null
    /** How many files of a vault are exported, and how many there are. Writing goes on meanwhile. */
    var exported by mutableStateOf<Pair<Int, Int>?>(null)
        private set
    private val exporting get() = exported != null
    @Volatile private var stopsExport = false
    /** The export begins when a sync that runs is through. */
    private var exportWaits: Job? = null
    fun stopExport() {
        stopsExport = true
        exportWaits?.cancel()
    }
    /** A PDF is being made. */
    var makingPdf by mutableStateOf(false)
        private set
    /** Something goes on beside the page that a line tells of. */
    val underway get() = attaching || makingPdf || exporting
    private var scanning: Job? = null
    private var looking: Job? = null
    private var syncAgain = false
    private val edit = EditBuffer()
    val revision get() = edit.revision
    val textReady get() = !edit.pending && !edit.composing
    private var parsedRevision = -1L
    val annotationsReady get() = parsedRevision == revision
    /** How long the last look at the whole text took, in milliseconds. */
    internal var parseTook = 0L
        private set
    /** The heading of the part of the note that is on the screen, by its place in the outline, or -1. */
    var section by mutableIntStateOf(-1)
    private var vault = Bridge(app, prefs.getString("vault", null) ?: run {
        val initial = if (File(app.filesDir, "vaults/メモ").isDirectory) "メモ" else tr("Notes")
        prefs.edit().putString("vault", initial).apply()
        initial
    })
    private var key = PairKey(app, vault.name)

    var vaultName by mutableStateOf(vault.name)
    var vaults by mutableStateOf(listOf(vault.name))
    private var titles by mutableStateOf(folders.titles())
    /** What the person calls the vault. An opened folder keeps its own name. */
    fun title(name: String = vaultName) = titles[name] ?: name
    fun opensFolder(name: String) = folders.linked(name)
    fun place(name: String) = if (opensFolder(name)) folders.place(name) ?: tr("Device folder") else tr("In this app")
    /** Vaults that the person took off the list. Their files stay where they are. */
    var hiddenVaults by mutableStateOf(prefs.getStringSet("hiddenVaults", null).orEmpty().toSet())
        private set
    private fun hide(names: Set<String>) {
        hiddenVaults = names
        prefs.edit().putStringSet("hiddenVaults", names).apply()
    }
    fun hideVault(name: String) {
        if (name == vaultName || name in hiddenVaults) return
        hide(hiddenVaults + name)
        vaults = vaults - name
        val background = BackgroundSync.enabled(app, name)
        inform(tr("Removed {0} from the list. Its files stay.", title(name)), tr("Undo")) {
            showVault(name)
            if (background) task { keepSynced(name, true) }
        }
        // What nobody sees does not transfer anything either.
        if (background) task { keepSynced(name, false) }
    }
    private suspend fun keepSynced(name: String, enabled: Boolean) =
        BackgroundSync.set(app, withContext(Dispatchers.IO) { Bridge(app, name, create = false) }, enabled)
    fun showVault(name: String) {
        if (name !in hiddenVaults) return
        hide(hiddenVaults - name)
        vaults = (vaults + name).distinct().sorted()
    }
    /** The person asked the system for more contrast. */
    var strong by mutableStateOf(false)
    private var shownPanel by mutableStateOf(Panel.CLOSED)
    /** The sheets that led to the open one. A step back returns to the last of them. */
    internal var trail by mutableStateOf(emptyList<Panel>())
        private set
    var panel: Panel
        get() = shownPanel
        set(value) {
            trail = trailTo(trail, shownPanel, value)
            shownPanel = value
        }
    var focusSearch by mutableStateOf(false)
    var focusCommands = false
    /** The setting that the settings show first. */
    var wantedSetting = ""
    fun showSetting(name: String) {
        wantedSetting = tr(name)
        panel = Panel.SETTINGS
    }
    fun showCommands(focus: Boolean = false) {
        focusCommands = focus
        panel = Panel.COMMANDS
    }
    /** Below the text where a window has room, or else in a sheet. */
    fun showAgent() {
        if (wide) {
            closePanel()
            focused = false
            agent.shown = true
        } else panel = Panel.AGENT
    }
    /** Set until the list of unlinked mentions is open and in view. */
    var mentionsAsked by mutableStateOf(false)
    fun showMentions() {
        closePanel()
        if (wide) {
            preferences.showOutline(true)
            focused = false
        } else panel = Panel.OUTLINE
        mentionsAsked = true
    }
    /** Lets the person see what became of the folders. */
    fun showFolders() = showNotes(search = false)
    /** The list of notes stands beside the text. */
    var sidebarShown by mutableStateOf(false)
    /** The list beside the text where it is shown, or else a sheet. */
    fun showNotes(search: Boolean, term: String? = null) {
        if (term != null) loadPage(term, SearchPage.first)
        focusSearch = search
        if (sidebarShown) closePanel() else panel = Panel.NOTES
    }
    fun selectedQuery(): String? {
        val start = minOf(cursor, cursorEnd)
        val end = maxOf(cursor, cursorEnd)
        if (!textReady || start < 0 || end > source.length || end - start !in 1..512) return null
        return source.substring(start, end).trim().takeIf { it.isNotEmpty() && '\n' !in it && '\r' !in it }
    }
    private var chosen by mutableStateOf(preferences.view)
    private var editing by mutableStateOf(if (preferences.view == Mode.READ) Mode.LIVE else preferences.view)
    /** A blank note is there to be written, whatever view the notes before it had. */
    private var writing by mutableStateOf(false)
    /** The window has room for lists or a second view beside the text. */
    var wide by mutableStateOf(app.resources.configuration.run { isWide(screenWidthDp, screenHeightDp) })
    val modes get() = Mode.entries.filter { it != Mode.SPLIT || wide }
    /** Only the text and the bar above it. The lists that were open come back afterwards. */
    var focused by mutableStateOf(false)
    /** The view stays the same from note to note. */
    var mode: Mode
        get() {
            val now = if (writing && chosen == Mode.READ) editing else chosen
            return if (now == Mode.SPLIT && !wide) Mode.LIVE else now
        }
        set(value) {
            turning?.cancel()
            if (!ready || annotationsReady || value == Mode.RAW) { turnTo(value); return }
            // What was just typed has no looks yet. The view of before stays until it has.
            next = value
            turning = viewModelScope.launch {
                withTimeoutOrNull(LOOKS) { snapshotFlow { structure; annotationsReady }.first { it } }
                turnTo(value)
            }
        }
    private var turning: Job? = null
    private var next: Mode? = null
    private fun turnTo(value: Mode) {
        next = null
        chosen = value
        if (value != Mode.READ) editing = value
        writing = false
    }
    fun toggleReading() { mode = if ((next ?: mode) == Mode.READ) editing else Mode.READ }
    /** Makes the text of notes larger or smaller by some steps, or takes the default for 0. */
    fun resizeText(steps: Int) {
        preferences.textSize(if (steps == 0) DEFAULT_SIZE else preferences.size + steps)
        inform(tr("Text size: {0}", preferences.size))
    }
    var status by mutableStateOf("Loading")
    var linked by mutableStateOf(key.has())
    var external by mutableStateOf(folders.linked(vault.name))
    var provider by mutableStateOf(prefs.getString("provider." + vault.name, "").orEmpty())
    private var destination by mutableStateOf(prefs.getString("target." + vault.name, "").orEmpty())
    val syncTarget get() = destinationLabel(provider, destination)
    var syncGate by mutableStateOf(SyncGate.CHECKING)
        private set
    val canTransfer get() = linked && !external && syncGate == SyncGate.READY
    var backgroundSync by mutableStateOf(BackgroundSync.enabled(app, vault.name))
        private set
    internal val allowsBackgroundSync get() = backgroundSync && ready && canTransfer && !dirty && textReady &&
        !busy && !syncRunning && !exporting && !sourceDirty && !sourceSaving
    var syncRevision by mutableIntStateOf(0)
        private set
    private var linkGeneration = 0
    var syncRunning by mutableStateOf(false)
        private set
    private var waiting: Authorization? = null
    var deviceCode by mutableStateOf("")
    var visit by mutableStateOf("")
    /** Why the last sync did not finish. */
    var syncFailure by mutableStateOf("")
        private set
    private val syncTrouble = SyncTrouble()
    private fun tellSync(text: String) {
        // It does not take the place of something that waits for the person. The sync panel has it as well.
        if (failure.action == null) syncTrouble.say(text)?.let { failure = it }
    }
    private fun forgetSync() {
        if (syncTrouble.over(failure)) problem = ""
        syncFailure = ""
    }
    /** When the last sync ended, whether it worked or not. */
    private var syncedAt = SystemClock.elapsedRealtime()
    /** Whether a sync that nobody asked for disturbs nothing. What is being written begins one itself once it is saved. */
    internal val canSyncAlone get() = ready && !busy && !syncRunning && !exporting && !edit.composing && !edit.pending &&
        (!dirty || unsaved != null)
    var connection by mutableStateOf(if (external) "Device folder" else if (linked) "Checking connection" else "On this device")
    /** Something failed or waits for a decision. */
    var failure by mutableStateOf(Notice(""))
        private set
    var problem: String
        get() = failure.text
        set(value) { failure = Notice(value) }
    /** A new try takes away what went wrong before, but not what still waits for the person, such as text that is not saved. */
    private fun forgetProblem() { if (failure.action == null) problem = "" }
    var news by mutableStateOf<Notice?>(null)
    private fun inform(text: String, action: String? = null, other: Pair<String, () -> Unit>? = null, run: () -> Unit = {}) {
        news = Notice(text, action, other, run)
    }
    var note by mutableStateOf(Note("", "", ""), referentialEqualityPolicy())
    var ready by mutableStateOf(false)
    var cursor by mutableIntStateOf(0)
    var cursorEnd by mutableIntStateOf(0)
    var scroll = 0
    /** The line that the person looks at. The heights above it can differ when the note comes back. */
    internal var place: Spot? = null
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
    /** The search that [hits] and [nextPage] belong to. While a new one runs, the rows of the last one stay. */
    internal var found by mutableStateOf("" to SearchPage.first)
        private set
    private fun answer(rows: List<Hit>, next: SearchPage? = null) {
        hits = rows
        nextPage = next
        found = query to searchPage
    }
    var searchLoading by mutableStateOf(false)
        private set
    var searchError by mutableStateOf<String?>(null)
        private set
    var restoreList by mutableStateOf<SearchPosition?>(null)
    var indexing by mutableStateOf(false)
    var scanningFolder by mutableStateOf(false)
    var folderIssues by mutableStateOf(emptyList<FolderIssue>())
    var choices by mutableStateOf<List<String>>(emptyList())
    var missingLink by mutableStateOf<String?>(null)
        private set
    private var choiceHeading: String? = null
    private var choiceTab = false
    var backlinks by mutableStateOf(LinkedMentions())
    private var backlinksFor: String? = null
    var records by mutableStateOf<List<JSONObject>>(emptyList())
    var proposal by mutableStateOf<JSONObject?>(null)
    var commandList by mutableStateOf<CommandList?>(null)
        private set
    var lastApproved by mutableStateOf<String?>(null)
    var reviewHistory by mutableStateOf(false)
        private set
    var reviewItems by mutableStateOf<List<Proposal>>(emptyList())
        private set
    var reviewSelected by mutableStateOf<Set<String>>(emptySet())
        private set
    var reviewStatus by mutableStateOf<Map<String, String>>(emptyMap())
        private set
    var reviewDone by mutableStateOf<Set<String>>(emptySet())
        private set
    var attachment by mutableStateOf<Attachment?>(null)
        private set
    var picture by mutableStateOf<Bitmap?>(null)
        private set
    var sources by mutableStateOf(emptyList<String>())
        private set
    /** The HTML page the open panel belongs to. A CSS, JavaScript or JSON file opens without one. */
    var sourceEntry by mutableStateOf<String?>(null)
        private set
    var page by mutableStateOf<HtmlPage?>(null)
        private set
    var pageError by mutableStateOf("")
        private set
    val scripts = PageScripts(this)
    /** Suggested changes stand over an HTML page, which goes on below them and is there again afterwards. */
    val overPage get() = panel == Panel.REVIEW && trail.lastOrNull() == Panel.APP && sourceFile != null
    var sourceFile by mutableStateOf<Note?>(null)
        private set
    var sourceShown by mutableStateOf(false)
        private set
    var sourceDirty by mutableStateOf(false)
        private set
    var sourceNotice by mutableStateOf("")
    /** Another program changed the file under unsaved text. Saving would write over that, so the text can go into a copy. */
    var sourceClash by mutableStateOf(false)
        private set
    /** What waits until the person saves or discards the source. */
    var sourceLeaving by mutableStateOf<(() -> Unit)?>(null)
        private set
    private var sourceSaving = false
    /** Changes when the editor must take the text of [sourceFile] again. */
    var sourceLoad by mutableIntStateOf(0)
        private set
    /** Text, selection and undo history of the source editor while its view is rebuilt. Memory only. */
    var sourceState: Parcelable? = null
    /** Unsaved text from before the app ended, which the editor begins with in place of that of [sourceFile]. */
    var sourceDraft: String? = null
    /** The view that the source is edited in. */
    var sourceField: EditText? = null
    private var sourceEdits = 0
    internal val keptSources = KeptSources(File(app.noBackupFilesDir, "unsaved-source.json"))
    /** The unsaved source is in [keptSources] too. */
    private var sourceKept = false
    var matching by mutableStateOf<List<Candidate>>(emptyList())
    /** The link or tag that [matching] was computed for. */
    internal var matchingFor: Typed? = null
        private set
    private var matchingStart = -1
    private val refusal = Refusal()
    /** The edit [matching] belongs to. A caret that moves later leaves the link without an edit. */
    private var matchingRevision = -1L
    val settledMatching get() = matching.isNotEmpty() && matchingRevision == revision
    var matchingIndex by mutableIntStateOf(0)
        private set
    val canComplete get() = matching.isNotEmpty() && mode != Mode.READ && !findOpen && panel == Panel.CLOSED
    fun stepMatching(step: Int) { matchingIndex = (matchingIndex + step).mod(matching.size) }
    fun dismissMatching() { matching = emptyList() }
    /** Esc closes the list for as long as the same link or tag is typed. */
    fun refuseMatching() {
        refusal.close(matchingStart)
        dismissMatching()
    }
    /** A candidate took the place of what was typed, which now ends at [caret]. */
    internal fun tookMatching(name: String, caret: Int) {
        if (matchingFor?.tag == true) refusal.close(caret - name.length, name)
        dismissMatching()
    }
    var hasTree by mutableStateOf(folders.last() != null)
    var busy by mutableStateOf(false)
    val canGoBack get() = stack.isNotEmpty()
    val canGoForward get() = ahead.isNotEmpty()
    val canReopen get() = recentlyClosed.isNotEmpty()
    private val current get() = Position(note.path, cursor, scroll, cursorEnd, blank = note.version.isEmpty(), place = place)
    private fun available(bridge: Bridge) = bridge.vault.parentFile?.listFiles()?.filter { it.isDirectory && !it.name.startsWith('.') }
        ?.map { it.name }?.sorted().orEmpty()

    override fun onCleared() {
        agent.leave()
        BackgroundSync.unregister(this)
        super.onCleared()
    }
    private fun start(first: String? = null) {
        val name = vault.name
        restoreTabs(name)
        collapsedFolders = prefs.getStringSet("$name.collapsed", null).orEmpty().toSet()
        // One direction once held for every vault.
        order = SortOrder.entries.firstOrNull { it.id == prefs.getString("$name.sort", null) }
            ?: if (prefs.getBoolean("reverse", false)) SortOrder.NAME_DESCENDING else SortOrder.NAME
        chosenFolder = prefs.getString("$name.attachments", null)
        attachmentsShown = prefs.getBoolean("$name.attachmentsShown", false)
        val path = prefs.getString("$name.path", first).orEmpty()
        val cursor = prefs.getInt("$name.cursor", 0)
        val line = prefs.getInt("$name.line", -1)
        // What was typed for the conflicts of another vault stays in its own file.
        merges = Merges(File(app.noBackupFilesDir, "merges/$name.json"))
        val previous = Position(path, cursor, prefs.getInt("$name.scroll", 0), prefs.getInt("$name.end", cursor),
            place = if (line < 0) null else Spot(line, prefs.getInt("$name.below", 0)))
        task {
            var gone = false
            var fault: Exception? = null
            val saved = try { if (path.isEmpty()) null else read(path) }
            catch (cancel: CancellationException) { throw cancel }
            catch (error: Exception) {
                if (io { it.vault.resolve(path).exists() }) {
                    fault = error
                    null
                } else {
                    val now = pursue(path)?.let { existing(it) }
                    gone = now == null
                    if (now == null) inform(tr("“{0}” was deleted.", Entry(path).title)) else tellMoved(path, now.path)
                    now
                }
            }
            val next = if (saved == null && path.isNotEmpty()) neighbour(path) else null
            fault?.let { failure = Notice(unreadable(path, it.forDisplay(), next?.first?.path)); unread = failure }
            if (gone) {
                vanish(path)
                // Without another note, the next start would speak of it once more.
                prefs.edit().remove("$name.path").apply()
            }
            show(saved ?: next?.first ?: untitled(), if (saved != null) previous.copy(path = saved.path) else next?.second)
            refreshLibrary()
            vaults = io(::available) - hiddenVaults
            titles = io { folders.nameEarlierFolders() }
        }
    }

    /** What was said about the last note of this vault, which could not be read. */
    private var unread: Notice? = null
    private val earlier = EarlierPaths()
    /** A menu or a dialog may still hold the earlier path of a note. A file that is at this path now is the one that is meant. */
    private suspend fun settled(path: String): String {
        if (!earlier.knows(path)) return path
        if (io { it.vault.resolve(path).exists() }) earlier.taken(path)
        return earlier.of(path)
    }
    private fun untitled(parent: String = ""): Note {
        val stamp = LocalDateTime.now().format(DateTimeFormatter.ofPattern("yyyy-MM-dd HHmmss-SSS"))
        return Note(childPath(parent, "$stamp.md"), "", "")
    }
    private fun task(action: suspend () -> Unit) = viewModelScope.launch {
        try { action() }
        catch (cancel: CancellationException) { throw cancel }
        catch (e: Unsaved) { tellUnsaved(e) }
        catch (e: Exception) { problem = e.forDisplay() }
    }
    /** The note could not be saved. [drafted] when its text waits in the drafts of this device. */
    private class Unsaved(val reason: String, val drafted: Boolean) : Exception(reason)
    /** The note that could not be saved, and what was said about it. */
    private var unsaved: Pair<String, Notice>? = null
    /** Every pause in typing tries to save again, and says a reason once. A command says it [again], since nothing else
     *  tells why it did nothing. */
    private fun tellUnsaved(error: Unsaved, again: Boolean = false) {
        val text = tr("Could not save: {0}", error.reason)
        if (!again && unsaved?.first == note.path && unsaved?.second?.text == text) return
        failure = if (error.drafted) Notice(text, tr("Review")) { recoveries() }
            else Notice(text, tr("Save to a file…")) { rescuing = true }
        unsaved = note.path to failure
    }
    private fun forgetUnsaved(path: String = note.path) {
        val (owner, notice) = unsaved ?: return
        if (owner != path) return
        if (failure === notice) problem = ""
        unsaved = null
    }
    /** Set while the person chooses a file for a text that not even the drafts could take. */
    var rescuing by mutableStateOf(false)
    fun rescue(uri: Uri) = task {
        val rev = revision
        val text = source
        withContext(Dispatchers.IO) {
            checkNotNull(app.contentResolver.openOutputStream(uri, "wt")).use { it.write(text.toByteArray()) }
        }
        if (edit.captured(rev)) dirty = false
        forgetUnsaved()
        inform(tr("The text is in the file you chose."))
    }
    private suspend fun <T> io(work: suspend (Bridge) -> T): T {
        val selected = vault
        val result = withContext(Dispatchers.IO) { work(selected) }
        if (vault !== selected) throw CancellationException()
        return result
    }
    private suspend fun read(path: String) = io { it.obj("read", "path" to path).note() }
    /** A note whose looks are read before it takes the page. */
    private class Early(val path: String, val text: String) {
        var looks: Structure? = null
        var job: Job? = null
    }
    private var early: Early? = null
    /** Reads the looks of a note that opens next, so that nobody sees its source first. A long one does not hold up the page. */
    private suspend fun prepare(value: Note): Note {
        if (value.path == note.path || mode == Mode.RAW) return value
        early?.job?.cancel()
        val next = Early(value.path, value.text)
        early = next
        val job = viewModelScope.launch {
            next.looks = try { looksOf(value.text, value.path) }
                catch (cancel: CancellationException) { throw cancel }
                catch (_: Exception) { null }
        }
        next.job = job
        withTimeoutOrNull(LOOKS) { job.join() }
        return value
    }
    /** A running native parser cannot be interrupted. Only one is active, and what is no longer wanted does not begin. */
    private suspend fun looksOf(text: String, path: String) = parser.withLock {
        val began = System.nanoTime()
        io { it.parse(text, path) }.also { parseTook = (System.nanoTime() - began) / 1_000_000 }
    }
    /** The note, also where another program moved it, or null when its file is gone. That is said, and its tab goes as well.
     *  The open one is looked for first. */
    private suspend fun open(path: String): Note? {
        try { return prepare(read(path)) }
        catch (cancel: CancellationException) { throw cancel }
        catch (error: Exception) { if (io { it.vault.resolve(path).exists() }) throw error }
        if (path == note.path) { lookAgain(note); return null }
        var now = pursue(path)
        if (now == null && path in tabs) {
            // Another program can be writing it again.
            withTimeoutOrNull(MOMENT) { while (io { !it.vault.resolve(path).exists() }) delay(200) }
            now = pursue(path)
        }
        if (now != null) return prepare(read(now)).also { tellMoved(path, it.path) }
        if (path in tabs) vanish(path) else forgetDeleted(path)
        refreshLibrary(index = false)
        inform(tr("“{0}” was deleted.", Entry(path).title))
        return null
    }
    /** What takes the place of a tab: the one after it or the last one before it. A note without a name gives way to the
     *  one that was open before it. */
    private suspend fun neighbour(path: String): Pair<Note, Position?>? {
        val unread = mutableListOf<Pair<String, String>>()
        return neighbour(path, unread).also { tellPassed(unread) }
    }
    private suspend fun neighbour(path: String, unread: MutableList<Pair<String, String>>): Pair<Note, Position?>? {
        val at = tabs.indexOf(path)
        val others = if (at < 0) recentPaths.filter { it in tabs && it != path } else tabs.drop(at + 1) + tabs.take(at).asReversed()
        for (other in others) {
            var reason = ""
            val found = readable(other) { reason = it }
            if (found != null) return prepare(found) to tabPositions[other]
            if (io { it.vault.resolve(other).exists() }) { unread.add(other to reason); continue }
            val moved = pursue(other)?.let { place -> readable(place) { unread.add(place to it) } }
            if (moved != null) return prepare(moved) to tabPositions[moved.path]
            lookForTabs()
        }
        return null
    }

    /** The note, or null when it cannot be read. Then [why] gets the reason. */
    private suspend fun readable(path: String, why: (String) -> Unit): Note? = try { read(path) }
        catch (cancel: CancellationException) { throw cancel }
        catch (error: Exception) { why(error.forDisplay()); null }
    /** The notes that were passed over because they cannot be read, and that were named. */
    private val named = HashSet<String>()
    /** Names one of the notes that another one opened in the place of, with the reason. Each is named once, and never over
     *  something that waits for the person. Whoever chooses its tab is told every time. */
    private fun tellPassed(notes: List<Pair<String, String>>) {
        val (path, reason) = notes.firstOrNull { it.first !in named } ?: return
        if (failure.action != null) return
        named.add(path)
        failure = Notice(notRead(path, reason))
        unread = failure
    }
    private fun notRead(path: String, reason: String) = tr("“{0}” couldn’t be opened. {1}", Entry(path).title, reason)

    /** The notes in tabs at the time when a note was last shown, by its path. */
    private val beside = HashMap<String, Set<String>>()
    /** Follows a note whose file is gone to where another program put it. Null when it was not found, and its own path when
     *  it is there. */
    private suspend fun pursue(path: String): String? {
        val last = known.look(path) as? Note
        val place = io { it.whereabouts(path, last) } ?: return null
        if (place == path) return path
        // Both were there at the same time, so this is another note with the same text.
        if (place in tabs && place in beside[path].orEmpty()) return null
        if (place in tabs) forgetTab(path)
        carryOver(path, place)
        return place
    }
    /** What leads to a note goes along with it. */
    private fun carryOver(from: String, to: String) {
        movePlaces(from, to)
        earlier.add(from, to)
    }
    private fun tellMoved(from: String, to: String) {
        if (from == to) return
        val (old, new) = Entry(from) to Entry(to)
        inform(if (old.title == new.title) tr("“{0}” is now “{1}”.", noteName(from), noteName(to))
            else tr("“{0}” is now “{1}”.", old.title, new.title))
    }
    /** Closes the tab of a note whose file is gone. Once it is back, the tab can be opened again. */
    private fun vanish(path: String) {
        rememberClosed(path)
        saveTabs()
    }
    private var tabSearch: Job? = null
    /** Files of other tabs are gone. They get the same moment as that of the open note before they are followed or closed. */
    private fun lookForTabs() {
        if (tabSearch?.isActive == true) return
        tabSearch = task {
            var gone = goneTabs()
            while (gone.isNotEmpty()) {
                delay(MOMENT)
                snapshotFlow { busy }.first { !it }
                serial.withLock { gone.filter { it in tabs && it != note.path && pursue(it) == null }.forEach(::vanish) }
                gone = goneTabs()
            }
        }
    }
    private suspend fun goneTabs() = (tabs - note.path).let { others -> io { db -> others.filter { !db.vault.resolve(it).exists() } } }

    private var vanishing: Job? = null
    /** The file of the open note is gone. In a moment it can be there again, and another program may have given it a new
     *  name. Until that is known, the note stays. */
    private fun lookAgain(base: Note) {
        if (vanishing?.isActive == true) return
        vanishing = task {
            delay(MOMENT)
            snapshotFlow { busy }.first { !it }
            serial.withLock {
                // Saving what was typed meanwhile finds the new place as well.
                fun same() = note === base && !dirty && !edit.composing && !busy
                if (!same()) return@withLock
                val place = io { it.whereabouts(base.path, base) }
                val next = if (place == null || place != base.path && place in tabs) neighbour(base.path) else null
                if (!same()) return@withLock
                if (place == base.path) reloadCurrent()
                else if (place != null && place !in tabs) {
                    follow(base.path, place)
                    reloadCurrent()
                } else closeVanished(next)
            }
        }
    }
    /** The open note has another name now. Its text, the steps to undo, the caret and the keyboard stay as they are. */
    private fun follow(from: String, to: String) {
        if (dirty) behind += from to note.version
        carryOver(from, to)
        note = note.copy(path = to)
        forgetUnsaved(from)
        persist()
        tellMoved(from, to)
        // From another folder, its links can lead somewhere else. What is being typed is read anyway.
        if (textReady) {
            parsedRevision = -1
            analyze()
        }
        reveal(to)
        refreshLibrary()
    }
    /** Puts [next] in the place of a note that someone else deleted. Whoever was writing does not go on in another note. */
    private fun closeVanished(next: Pair<Note, Position?>?) {
        val gone = note
        val place = current.copy(tab = tabs.indexOf(gone.path), pin = gone.path in pinned)
        val marked = gone.path in bookmarks
        rest()
        findLost = findOpen
        closeDeleted(next, keepPanel = true)
        if (place.tab >= 0) keepClosed(place)
        refreshLibrary(index = false)
        inform(tr("“{0}” was deleted.", Entry(gone.path).title), tr("Undo")) { undelete(gone, open = true, marked, place) }
    }

    private fun show(value: Note, position: Position? = null, heading: String? = null, keepPanel: Boolean = false) {
        idle?.cancel()
        captureJob?.cancel()
        val other = value.path != note.path
        named.remove(value.path)
        if (other) {
            if (note.path in tabs) known.keep(note.path, note.text.length, note)
            behind.clear()
            goal = null
            findOpen = false
            writing = value.version.isEmpty()
            liveNotes.clear()
            turned = emptyMap()
        }
        vaultAge++
        wanted = -1
        // Another program or device changed the open note. The caret and the page stay at their words.
        val same = ready && !other && value.text != source
        val (start, end, line) = listOf(position?.offset ?: afterProperties(value.text), position?.end ?: position?.offset ?: afterProperties(value.text),
            position?.place?.line ?: 0).let { if (same && position != null) carried(source, value.text, it) else it }
        edit.load(value.text)
        note = value
        cursor = start.coerceIn(0, source.length)
        cursorEnd = end.coerceIn(0, source.length)
        scroll = position?.scroll ?: 0
        // Below its properties a note begins with the caret, but the page begins with them.
        place = if (position == null && cursor > 0) Spot(0, 0) else position?.place?.copy(line = line.coerceIn(0, source.length))
        dirty = false
        display++
        ready = true
        status = if (note.version.isEmpty()) "New note" else "Saved"
        if (!keepPanel) closePanel()
        matching = emptyList()
        if (other) refusal.clear()
        if (other || !keepPanel) {
            choices = emptyList()
            missingLink = null
        }
        if (other) {
            // The same note keeps the looks that it has until the new text was read.
            structure = Structure(emptyList(), emptyList(), emptyList())
        }
        hand()
        handed = null
        persist()
        if (note.version.isNotEmpty()) beside[note.path] = tabs.toSet()
        analyze(heading)
        refresh()
        if (external && note.version.isNotEmpty()) reconcile(note.path)
    }
    private fun persist() {
        if (note.version.isEmpty()) return
        if (note.path !in tabs) {
            tabs.add(note.path)
            recentlyClosed.removeAll { it.path == note.path }
            saveTabs()
        }
        prefs.edit().putString("vault", vaultName).putString("$vaultName.path", note.path)
            .putInt("$vaultName.cursor", cursorEnd.coerceAtMost(cursor)).putInt("$vaultName.end", cursorEnd.coerceAtLeast(cursor))
            .putInt("$vaultName.scroll", scroll).putInt("$vaultName.line", place?.line ?: -1)
            .putInt("$vaultName.below", place?.below ?: 0).apply()
    }
    private fun restoreTabs(name: String) {
        val data = prefs.getString("$name.tabs", null) ?: return
        val entries = runCatching { JSONArray(data).objects() }.getOrNull() ?: return
        val pins = mutableSetOf<String>()
        for (entry in entries) {
            val path = entry.optString("path")
            if (!path.endsWith(".md", true) || path in tabPositions ||
                path.split('/').any { it.isEmpty() || it == ".." || it == "." }) continue
            tabs.add(path)
            val line = entry.optInt("line", -1)
            tabPositions[path] = Position(path, entry.optInt("start"), entry.optInt("scroll"), entry.optInt("end"),
                place = if (line < 0) null else Spot(line, entry.optInt("below")))
            if (entry.optBoolean("pin")) pins.add(path)
        }
        pinned = pins
    }
    private fun saveTabs() {
        val entries = JSONArray()
        for (path in tabs) {
            val pos = if (path == note.path) current else tabPositions[path]
            entries.put(JSONObject().put("path", path).put("pin", path in pinned)
                .put("start", pos?.offset ?: 0).put("end", pos?.end ?: 0).put("scroll", pos?.scroll ?: 0)
                .put("line", pos?.place?.line ?: -1).put("below", pos?.place?.below ?: 0))
        }
        prefs.edit().putString("$vaultName.tabs", entries.toString()).apply()
    }
    /** Gives the editor the text of the note that was opened, before another key can come. The editor puts this here. */
    var hand: () -> Unit = {}
    /** A change in an editor with the text of revision [held]. False when it is not the text of the open note. */
    fun changed(held: Long, start: Int, removed: Int, inserted: Int, length: Int): Boolean {
        if (!edit.changed(held, start, removed, inserted, length)) return false
        dirty = true
        goal = null
        status = "Editing"
        idle?.cancel()
        captureJob?.cancel()
        analysis?.cancel()
        return true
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
        if (findOpen && !composing) findRevision = rev
        // Many keyboards compose every word, so the looks and the names of links do not wait for its end.
        analyze()
        idle?.cancel()
        idle = task {
            delay(preferences.saveDelay.toLong())
            // Once Rust has started a commit we must observe the returned version.
            // Later keystrokes can replace the timer but must never cancel that commit.
            idle = null
            saveCaptured(rev, finished = false)
            if (note.version.isNotEmpty() || !dirty) return@task
            idle = task {
                delay(30_000)
                idle = null
                saveCaptured(rev)
            }
        }
    }
    fun checkpoint(composing: Boolean) {
        keepMerges()
        persist()
        if (ready) saveTabs()
        if (!dirty) return
        idle?.cancel()
        val rev = revision
        task { saveCaptured(rev, composing) }
    }
    /** The command, which says every time why a note cannot be saved. */
    fun saveNow() {
        settle()
        persist()
        if (ready) saveTabs()
        if (!dirty) return
        idle?.cancel()
        val rev = revision
        task { try { saveCaptured(rev) } catch (error: Unsaved) { tellUnsaved(error, again = true) } }
    }
    private suspend fun saveCaptured(rev: Long, draft: Boolean = false, finished: Boolean = true) = serial.withLock {
        // A delayed writer may have waited for another commit while new keys arrived.
        if (!dirty || !edit.captured(rev)) return@withLock
        if (draft || edit.composing) {
            val base = note
            val body = source
            io { it.run("draft", "path" to base.path, "version" to base.version, "text" to body) }
        } else save(finished)
    }
    /** Leaving a new note finishes it. While it is written it stays a draft until its first line names it. */
    private suspend fun save(finished: Boolean = true) {
        if (!dirty || edit.pending || edit.composing) return
        val base = note
        val text = source
        val rev = revision
        status = "Saving"
        try {
            val (saved, joined) = io {
                if (base.version.isEmpty()) it.saveNew(base.path, text, finished) to false else it.save(base, text)
            }
            if (base.path != note.path) return
            val whole = edit.captured(rev)
            if (joined && !whole) {
                // What was typed meanwhile goes on from the text that was sent. The next save joins it as well.
                note = base.copy(text = text)
                return
            }
            if (saved.version.isEmpty()) {
                if (edit.captured(rev)) {
                    dirty = text.isNotBlank()
                    status = if (dirty) "Draft saved" else "New note"
                }
                return
            }
            forgetUnsaved(base.path)
            if (base.version.isEmpty()) {
                earlier.add(base.path, saved.path)
                texts.move(base.path, saved.path)
            }
            // The lines that changed elsewhere come into the text like any change from outside.
            if (joined && saved.text != text) show(saved, current, keepPanel = true) else note = saved
            persist()
            if (whole) {
                dirty = false
                status = "Saved"
                leaveDrafts()
                if (linked) sync()
                if (external) reconcile(saved.path)
            }
            if (base.version.isEmpty()) {
                if (files.none { it.path == saved.path }) entries = listOf(Hit(saved.path)) + entries
                search(query)
                refreshLibrary(index = false)
            } else if (order == SortOrder.CHANGED && files.firstOrNull()?.path != saved.path) {
                inventoryRevision++
                entries = listOf(Hit(saved.path)) + entries.filter { it.path != saved.path }
                if (query.isBlank()) search(query)
            }
            refresh()
        } catch (cancel: CancellationException) { throw cancel }
        catch (error: Exception) {
            // Another program may have given the file a new name, or is just writing it again.
            val gone = base.version.isNotEmpty() && io { !it.vault.resolve(base.path).exists() }
            val place = if (!gone) null else try { io { it.whereabouts(base.path, base) } }
                catch (cancel: CancellationException) { throw cancel }
                catch (_: Exception) { null }
            if (place != null && note === base && (place == base.path || place !in tabs)) {
                if (place != base.path) follow(base.path, place)
                return save(finished)
            }
            status = "Cannot save"
            val drafted = try {
                io { it.run("draft", "path" to base.path, "version" to base.version, "text" to text) }
                true
            } catch (cancel: CancellationException) { throw cancel }
            catch (_: Exception) { false }
            throw Unsaved(error.forDisplay(), drafted)
        }
    }
    /** The paths and versions under which the open note can have drafts, because another program moved it before it was saved. */
    private val behind = mutableListOf<Pair<String, String>>()
    /** What these drafts kept is in the file now. Nobody has to look at them any more. */
    private suspend fun leaveDrafts() {
        if (behind.isEmpty()) return
        val old = behind.toList()
        behind.clear()
        io { db ->
            runCatching {
                db.list("drafts").objects().filter { it.getString("path") to it.getString("version") in old }
                    .forEach { db.run("discard", "id" to it.getString("id")) }
            }
        }
    }
    /** Takes the word that the keyboard still composes as it stands. The editor puts this here. */
    var settle: () -> Unit = {}
    /** Takes the caret and the keyboard away from the text. The editor puts this here. */
    var rest: () -> Unit = {}
    /** The find bar closes because its note is gone. The keyboard does not go on in the note that takes its place. */
    internal var findLost = false
    /** Saves the open note and then does [action]. With [leaving], a note that cannot be saved does not
     *  hold the person: its text stays behind as a draft. */
    private fun transition(leaving: Boolean = false, action: suspend () -> Unit) {
        if (busy) return
        settle()
        busy = true
        task {
            var left: Unsaved? = null
            val generation = display
            val base = note.path
            try {
                serial.withLock {
                    try {
                        // Keys that come while the text is saved are saved as well.
                        var rounds = 0
                        do {
                            if (rounds > 0) settle()
                            save()
                        } while (dirty && ++rounds < 5)
                    }
                    catch (error: Unsaved) {
                        if (!leaving || !error.drafted) throw error
                        left = error
                        dirty = false
                    }
                    check(!dirty) { tr("Finish text input first.") }
                    if (note.version.isNotEmpty()) tabPositions[note.path] = current
                    action()
                }
            } catch (error: Unsaved) { tellUnsaved(error, again = true) }
            finally {
                busy = false
                resumeScan()
                left?.let {
                    // Whatever did not leave the note after all has not saved it either.
                    if (display == generation) { dirty = true; tellUnsaved(it, again = true) }
                    else {
                        failure = Notice(tr("Could not save: {0}", it.reason) + "\n" +
                            tr("Your text is kept as a draft on this device. It is under “Drafts and history”."),
                            tr("Review")) { recoveries() }
                        unsaved = base to failure
                    }
                }
            }
        }
    }
    private fun rememberVisit(position: Position = current) {
        ahead.clear()
        if (!position.blank || position.search != null) stack.add(position)
    }
    /** Opens a note from a list or a link in the tab of the open one. A pinned tab stays, and then, or when someone wants a
     *  [newTab], the note gets one of its own. */
    fun visit(path: String, origin: SearchPosition? = null, heading: String? = null, mention: Hit? = null, newTab: Boolean = false) =
        go(path, origin, heading, mention, here = !newTab)
    /** Goes to a note in its tab, or to a new one without a path. [here] gives it the tab of the open note if it has none. */
    fun go(path: String? = null, origin: SearchPosition? = null, heading: String? = null, mention: Hit? = null,
           here: Boolean = false) = transition(leaving = true) {
        if (path == note.path && origin == null && heading == null) { closePanel(); return@transition }
        val from = current.copy(search = origin ?: searchBeside())
        val parent = if (preferences.sameFolder) note.path.substringBeforeLast('/', "") else ""
        val hit = mention?.takeIf { it.path == path } ?: if (origin != null && origin.query.isNotBlank() && origin.query == found.first && origin.page === found.second)
            hits.firstOrNull { it.path == path } else null
        val destination = if (path == null) untitled(parent) else open(path) ?: return@transition
        val match = if (hit == null) null else withContext(Dispatchers.Default) { hit.selection(destination.text) }
        val selected = match?.let { Position(destination.path, it.first, 0, it.last + 1) }
            ?: tabPositions[destination.path]?.takeIf { heading == null && origin?.query.isNullOrBlank() }
        rememberVisit(from)
        if (here) handTab(destination)
        show(destination, selected, heading)
        leaveSearch()
        if (match != null) { if (annotationsReady) unfold(match.first) else wanted = match.first }
        if (path == null) focusText(type = true)
    }
    /** The note whose tab went to the one that opens, until the editor put its text away. */
    private var handed: String? = null
    /** The steps to undo stay for the notes of the tabs, and for one that the way back leads to. */
    internal fun keepsSteps(path: String) = path in tabs || path == handed
    /** Gives the tab of the open note to the [next] one, unless that has a tab already. */
    private fun handTab(next: Note) {
        val at = tabs.indexOf(note.path)
        if (at < 0 || next.version.isEmpty() || next.path in tabs || note.path in pinned) return
        known.keep(note.path, note.text.length, note)
        handed = note.path
        recentlyClosed.removeAll { it.path == next.path }
        tabs[at] = next.path
        saveTabs()
    }
    /** The search in the sidebar, which the way back brings again. */
    private fun searchBeside() = if (!sidebarShown || query.isBlank()) null
        else SearchPosition(query, searchPage, 0, 0, sheet = false, anchor = null)
    /** The note that opened is there to be read, and the list shows where it is. */
    private fun leaveSearch() { if (query.isNotBlank()) search("") }
    /** Goes past the tabs whose notes cannot be read. */
    fun nextTab(step: Int) {
        val order = tabs.tabsFrom(note.path, step)
        if (order.isNotEmpty()) transition(leaving = true) {
            val from = current.copy(search = searchBeside())
            val unread = mutableListOf<Pair<String, String>>()
            var next: Note? = null
            for (path in order) {
                next = try { open(path) }
                    catch (cancel: CancellationException) { throw cancel }
                    catch (error: Exception) { unread.add(path to error.forDisplay()); null }
                if (next != null) break
            }
            val found = next
            if (found == null) {
                unread.firstOrNull()?.let { (path, reason) -> error(notRead(path, reason)) }
                return@transition
            }
            tellPassed(unread)
            rememberVisit(from)
            show(found, tabPositions[found.path])
            leaveSearch()
        }
    }
    /** Puts a tab in the place of another. Pinned tabs stay together at the start. */
    fun moveTab(path: String, to: Int) {
        if (!canMoveTab(path, to)) return
        tabs.add(to, tabs.removeAt(tabs.indexOf(path)))
        saveTabs()
    }
    fun canMoveTab(path: String, to: Int): Boolean {
        val at = tabs.indexOf(path)
        val other = tabs.getOrNull(to) ?: return false
        return at >= 0 && at != to && (path in pinned) == (other in pinned)
    }
    fun pinTab(path: String) {
        if (path !in tabs || busy) return
        pinned = if (path in pinned) pinned - path else pinned + path
        tabs.sortByDescending { it in pinned }
        saveTabs()
    }
    private fun forgetTab(path: String) {
        earlier.forget(path)
        tabs.remove(path)
        texts.forget(path)
        known.forget(path)
        tabPositions.remove(path)
        pinned = pinned - path
    }
    private fun rememberClosed(path: String) {
        if (path !in tabs) return
        keepClosed((tabPositions[path] ?: Position(path, 0, 0)).copy(tab = tabs.indexOf(path), pin = path in pinned))
        forgetTab(path)
    }
    private fun keepClosed(tab: Position) {
        recentlyClosed.removeAll { it.path == tab.path }
        recentlyClosed.add(tab)
        if (recentlyClosed.size > 20) recentlyClosed.removeAt(0)
    }
    /** Puts a tab back where it was. Tabs with a fixed place stay together at the start. */
    private fun putTab(tab: Position) {
        recentlyClosed.removeAll { it.path == tab.path }
        if (tab.path in tabs) return
        val fixed = tabs.count { it in pinned }
        tabs.add(tab.tab.coerceIn(if (tab.pin) 0..fixed else fixed..tabs.size), tab.path)
        if (tab.pin) pinned = pinned + tab.path
        saveTabs()
    }
    fun reopenTab() = transition(leaving = true) {
        recentlyClosed.removeAll { it.path in tabs }
        // One whose file is gone waits until it is back, and one that cannot be read until it can.
        val closed = recentlyClosed.toList().asReversed().filter { tab -> io { it.vault.resolve(tab.path).isFile } }
        val unread = mutableListOf<Pair<String, String>>()
        val (tab, found) = closed.firstNotNullOfOrNull { tab -> readable(tab.path) { unread.add(tab.path to it) }?.let { tab to it } }
            ?: error(unread.firstOrNull()?.let { (path, reason) -> notRead(path, reason) } ?: tr("The previous note was deleted."))
        tellPassed(unread)
        val reopened = prepare(found)
        rememberVisit(current.copy(search = searchBeside()))
        putTab(tab)
        show(reopened, tab)
        leaveSearch()
        saveTabs()
    }
    fun closeOtherTabs(path: String) = transition(leaving = true) {
        if (path !in tabs) return@transition
        if (path != note.path) {
            val active = open(path) ?: return@transition
            rememberVisit()
            show(active, tabPositions[active.path])
        }
        tabs.filter { it != note.path && it !in pinned }.forEach { rememberClosed(it) }
        saveTabs()
    }
    fun closeTab(tab: String = note.path) = transition(leaving = true) {
        val path = settled(tab)
        if (path != note.path) { rememberClosed(path); saveTabs(); return@transition }
        val next = neighbour(path)
        rememberClosed(path)
        saveTabs()
        if (next == null) prefs.edit().remove("$vaultName.path").apply()
        show(next?.first ?: untitled(), next?.second)
        if (next == null) focusText()
    }
    fun closePanel() {
        if (panel == Panel.APP && sourceDirty) {
            sourceLeaving = { closePanel() }
            return
        }
        keepMerges()
        closeSource()
        mentionsAsked = false
        missingLink = null
        templates = emptyList()
        commandList = null
        reviewItems = emptyList()
        reviewSelected = emptySet()
        reviewStatus = emptyMap()
        reviewDone = emptySet()
        versions = emptyList()
        attachment = null
        picture = null
        panel = Panel.CLOSED
    }
    /** What the person closes is the sheet, and not the HTML page below it. */
    fun closeSheet() { if (overPage) leavePanel() else closePanel() }
    /** One step up: from a page to the one that led to it, and from the first one to the text. */
    fun leavePanel() {
        val up = trail.lastOrNull()
        if (up == null || panel == Panel.APP) closePanel()
        else { keepMerges(); panel = up }
    }
    fun back() {
        if (panel != Panel.CLOSED) leavePanel()
        else if (canGoBack) revisit(stack, ahead)
    }
    fun forward() {
        if (canGoForward) revisit(ahead, stack)
    }
    private fun revisit(from: MutableList<Position>, to: MutableList<Position>) = transition(leaving = true) {
        val unread = mutableListOf<Pair<String, String>>()
        val passed = mutableListOf<Position>()
        var found: Note? = null
        while (found == null && from.isNotEmpty()) {
            val last = from.last()
            if (last.blank) { found = Note(last.path, "", ""); break }
            // Another device may have deleted a note since. Where it was moved, this place goes along.
            val place = pursue(last.path)
            if (place == null) vanish(last.path)
            else {
                found = readable(place) { unread.add(place to it) }
                // One note that cannot be read does not end the way to the others.
                if (found != null) break
                passed.add(from.last())
            }
            from.removeAt(from.lastIndex)
        }
        if (found == null) {
            // With none that can be read, they may be back later.
            from.addAll(passed.asReversed())
            error(unread.firstOrNull()?.let { (path, reason) -> notRead(path, reason) } ?: tr("The previous note was deleted."))
        }
        tellPassed(unread)
        val position = from.last()
        val destination = if (position.blank) found else prepare(found)
        from.removeAt(from.lastIndex)
        to.add(current.copy(search = searchBeside()))
        handTab(destination)
        show(destination, position)
        // Without the sidebar, a search that only stood beside the note does not come forward.
        val search = position.search?.takeIf { it.anchor != null || sidebarShown }
        if (search == null) leaveSearch()
        else {
            val sheet = search.sheet && !sidebarShown
            loadPage(search.query, search.page, search.copy(sheet = sheet))
            if (sheet) panel = Panel.NOTES
        }
    }
    fun jump(offset: Int, remember: Boolean = true) {
        if (!annotationsReady || edit.composing) return
        if (remember && offset != cursor && (note.version.isNotEmpty() || dirty))
            rememberVisit(current.copy(blank = false))
        cursor = offset.coerceIn(0, source.length)
        cursorEnd = cursor
        scroll = 0
        place = null
        unfold(cursor)
        display++
        panel = Panel.CLOSED
    }

    /** Where someone wanted to go while the text was still being read. */
    private var goal: ((List<Heading>) -> Unit)? = null
    /** Goes to the heading at a place of the outline. While the text is being read, the outline is that of the text before. */
    fun visit(at: Int) {
        val known = structure.outline
        if (annotationsReady) known.getOrNull(at)?.let { jump(it.start) }
        else goal = { now -> now.again(known, at)?.let { jump(it.start) } }
    }

    private fun analyze(heading: String? = null) {
        analysis?.cancel()
        val text = source
        val rev = revision
        val offset = cursor.coerceIn(0, text.length)
        val path = note.path
        analysis = task {
            // The end of a word that was composed is no other text.
            if (!annotationsReady) {
                val begun = early?.takeIf { it.path == path && it.text == text }
                if (begun != null) {
                    early = null
                    begun.job?.join()
                }
                val parsed = begun?.looks ?: looksOf(text, path)
                if (revision != rev) return@task
                parsedRevision = rev
                structure = parsed
                if (wanted >= 0) unfold(wanted)
                wanted = -1
                checkLinks()
                goal?.let {
                    goal = null
                    it(parsed.outline)
                }
            }
            if (heading != null) {
                followHeading(heading, remember = false)
                return@task
            }
            suggest(text, offset, path, rev)
        }
    }
    /** The callouts that the person folded or opened in the open note, by their keys. */
    internal var turned by mutableStateOf<Map<String, Boolean>>(emptyMap())
        private set
    /** A place that has to be seen once the callouts of its text are known, or -1. */
    private var wanted = -1
    internal fun turn(key: String, closed: Boolean) { turned = turned + (key to closed) }
    /** Opens the callouts that hide a place. */
    internal fun unfold(place: Int) {
        val shut = structure.folds.shut(turned).filter { place in it.start until it.end }
        if (shut.isNotEmpty()) turned = turned + shut.associate { it.key to false }
    }
    /** Targets of the open note that no note or file answers to yet. */
    internal var missing by mutableStateOf<Set<String>>(emptySet())
        private set
    private var checkedLinks: List<String>? = null
    private var checking: Job? = null
    /** Asks again only when the note has other links than before, or when the vault changed. */
    private fun checkLinks(changed: Boolean = false) {
        if (changed) checkedLinks = null
        if (!annotationsReady) return
        val targets = structure.links
        if (targets == checkedLinks) return
        checking?.cancel()
        val rev = revision
        checking = viewModelScope.launch {
            val found = try {
                if (targets.isEmpty()) emptySet<String>() else io { it.list("missingLinks", "targets" to JSONArray(targets)).strings() }.toSet()
            } catch (cancel: CancellationException) { throw cancel }
            catch (_: Exception) { return@launch }
            if (revision != rev) return@launch
            checkedLinks = targets
            if (missing != found) missing = found
        }
    }
    /** Candidates for the name after "[[" or the tag after "#". They keep their place until the next ones arrive. */
    private suspend fun suggest(text: String, offset: Int, path: String, rev: Long) {
        val typing = if (mode == Mode.READ || cursor != cursorEnd) null else typedName(text, offset)
        if (typing == null) { refusal.clear(); dismissMatching(); return }
        val typed = typing.text
        val start = offset - typed.length
        // Two brackets in code are no link, and Enter breaks the line there.
        if (refusal.holds(start, typed) || structure.inCode(text, start - if (typing.tag) 1 else 2)) { dismissMatching(); return }
        val found = if (typing.tag) tagsFor(text, offset, path) else linksFor(typed, text, offset, path)
        if (revision != rev) return
        // Esc came first, or the caret went somewhere else.
        if (cursor != offset || cursor != cursorEnd || refusal.holds(start, typed)) { dismissMatching(); return }
        if (typing != matchingFor) matchingIndex = 0
        matchingIndex = matchingIndex.coerceIn(0, found.lastIndex.coerceAtLeast(0))
        matchingFor = typing
        matchingStart = start
        matchingRevision = rev
        matching = found
    }
    private suspend fun tagsFor(text: String, offset: Int, path: String): List<Candidate> {
        // A line can be a whole chapter. The core looks at the last word of it.
        val line = text.substring(maxOf(text.lastIndexOf('\n', offset - 1) + 1, offset - 200), offset)
        return try { io { it.tagCandidates(line, path, if (text.length <= 200_000) text else "") } }
            catch (cancel: CancellationException) { throw cancel }
            catch (_: Exception) { emptyList() }
    }
    private suspend fun linksFor(typed: String, text: String, offset: Int, path: String): List<Candidate> {
        // The core ranks notes, aliases and headings of any note identically on every OS.
        // A very long note uses its saved copy for its own headings.
        val row = inRow(text, offset) || structure.inTable(offset)
        return try { io { it.linkCandidates(typed, path, text.takeIf { body -> body.length <= 200_000 }, row) } }
            catch (cancel: CancellationException) { throw cancel }
            catch (_: Exception) { emptyList() }.ifEmpty { listOfNotNull(newLink(typed)) }
    }
    internal fun sortBy(value: SortOrder) {
        if (order == value) return
        order = value
        prefs.edit().putString("$vaultName.sort", value.id).apply()
        refreshLibrary(index = false)
    }
    /** Someone asked for the index since it was last read. */
    private var indexAsked = false
    fun refreshLibrary(index: Boolean = true) {
        inventoryRevision++
        if (index) indexAsked = true
        if (listing?.isActive == true) return
        indexing = true
        listing = task {
            val owner = vault
            try {
                delay(120)
                do {
                    val generation = inventoryRevision
                    val sort = order
                    val (names, dirs, saved) = io { db ->
                        Triple(db.list("list", "sort" to sort.id, "includeAttachments" to true).strings().map { Hit(it) },
                            db.list("folders", "sort" to if (sort == SortOrder.CHANGED) SortOrder.NAME.id else sort.id).strings(),
                            db.list("bookmarks").strings())
                    }
                    if (generation == inventoryRevision) {
                        entries = names
                        names.forEach { earlier.taken(it.path) }
                        val missing = tabs.toMutableSet()
                        missing.remove(note.path)
                        for (file in names) {
                            if (missing.isEmpty()) break
                            missing.remove(file.path)
                        }
                        if (missing.isNotEmpty()) lookForTabs()
                        listed = true
                        folderPaths = dirs
                        bookmarks = saved
                        collapse(collapsedFolders.intersect(dirs.toSet()))
                        search(query)
                    }
                    if (indexAsked) {
                        indexAsked = false
                        io { it.run("index") }
                    }
                } while (generation != inventoryRevision)
                countChanges()
                vaultAge++
                refresh()
            } finally { if (owner === vault) indexing = false }
        }
    }
    private fun refresh() {
        checkLinks(changed = true)
        relations?.cancel()
        val file = note.path
        if (backlinksFor != file) {
            backlinksFor = file
            backlinks = LinkedMentions()
        }
        relations = task {
            delay(100)
            if (query.isNotBlank()) search(query)
            // Pages that were already opened stay open when the index changes.
            val shown = backlinks.items.size.coerceAtLeast(30)
            val incoming = io { it.linkedMentions(file, limit = shown) }
            if (note.path == file) backlinks = incoming
        }
    }
    fun moreBacklinks() {
        val file = note.path
        val before = backlinks
        val cursor = before.next ?: return
        task {
            val more = io { it.linkedMentions(file, cursor) }
            if (note.path == file && backlinks === before) backlinks = before.with(more)
        }
    }
    private fun cancelSearch() {
        searching?.cancel()
        searchLoading = false
        val (db, id) = activeSearch ?: return
        activeSearch = null
        cancelSearch(db, id)
    }
    private fun cancelSearch(db: Bridge, id: String) {
        viewModelScope.launch(Dispatchers.IO) { runCatching { db.run("cancelSearch", "searchId" to id) } }
    }
    internal suspend fun mentions(path: String, page: SearchPage): SearchResults {
        val db = vault
        val id = UUID.randomUUID().toString()
        return suspendCancellableCoroutine { pending ->
            pending.invokeOnCancellation { cancelSearch(db, id) }
            viewModelScope.launch(Dispatchers.IO) {
                if (pending.isActive) pending.resumeWith(runCatching { db.mentions(path, id, page.cursor) })
            }
        }
    }
    /** The pictures that were read already. They are looked up again more often than they change. */
    private var decoded = emptyMap<String, Bitmap>()
    private fun decode(db: Bridge, target: String, before: Map<String, Bitmap>, now: MutableMap<String, Bitmap>): Bitmap? = runCatching {
        val item = db.attachment(target)
        val look = "${item.file.path} ${item.size} ${item.file.lastModified()}"
        (before[look] ?: preview(item, 1024))?.also { now[look] = it }
    }.getOrNull()
    /** What a page shows in the place of links, by their target, for the main thread. */
    internal val livePictures = HashMap<String, Loaded<Bitmap>>()
    /** The width and the height of every picture that was read, also of those that are not kept. */
    internal val pictureSizes = HashMap<String, PictureSize>()
    /** Keeps the pictures of a page within its memory. Only their sizes stay of the others, and of the [last] one that was
     *  read if there is no room for it. */
    internal fun letGo(wanted: Wanted, last: String? = null) {
        val held = HashMap<String, Int>()
        for ((target, picture) in livePictures) picture.item?.let { held[target] = it.allocationByteCount }
        if (livePictures.keys.removeAll(surplus(held, wanted.seen, last, wanted.memory))) forgetDecoded()
    }
    private fun forgetDecoded() {
        val kept = livePictures.values.mapNotNull { it.item }
        decoded = decoded.filterValues { picture -> kept.any { it === picture } }
    }
    internal val liveNotes = HashMap<String, Loaded<NoteText>>()
    /** Counts the times that files of the vault may have changed. What was loaded before is looked up again. */
    internal var vaultAge by mutableIntStateOf(0)
        private set
    private var loadingBlocks = false
    private var blocksLoaded = {}
    /** Loads what a page lacks, one request at a time. [loaded] looks at what is there by then and asks for
     *  what is still missing. */
    internal fun loadBlocks(wanted: Wanted, loaded: () -> Unit) {
        if (wanted.empty && !loadingBlocks) return
        blocksLoaded = loaded
        if (loadingBlocks) return
        loadingBlocks = true
        viewModelScope.launch {
            val age = vaultAge
            val path = note.path
            val more = try {
                for (part in wanted.notes.chunked(8)) {
                    val found = io { db -> runCatching { db.noteTexts(path, part) }.getOrDefault(emptyMap()) }
                    if (note.path == path) for (target in part) liveNotes[target] = Loaded(found[target], age)
                    blocksLoaded()
                }
                for (target in wanted.pictures) {
                    val before = decoded
                    val now = mutableMapOf<String, Bitmap>()
                    val found = io { db -> decode(db, target, before, now) }
                    livePictures[target] = Loaded(found, age)
                    if (found == null) pictureSizes.remove(target) else pictureSizes[target] = PictureSize(found.width, found.height, found.allocationByteCount)
                    decoded = decoded + now
                    if (found != null) letGo(wanted, target)
                    blocksLoaded()
                }
                if (livePictures.size > MOST_PICTURES) livePictures.keys.retainAll(wanted.seen)
                forgetDecoded()
                keepFormulas(wanted.formulas.toList()) { blocksLoaded() }
                true
            } catch (cancel: CancellationException) {
                // Another vault was opened meanwhile. Its note asks for its own.
                currentCoroutineContext().ensureActive()
                true
            } catch (_: Exception) { false }
            loadingBlocks = false
            val show = blocksLoaded
            // Nothing holds on to the view after the last request.
            blocksLoaded = {}
            if (more) show()
        }
    }
    /** Pictures by their look, for the main thread. Null marks a formula that the core cannot read. Those that nobody
     *  looked at for the longest time go first. */
    internal val formulas = object : LinkedHashMap<FormulaLook, FormulaPicture?>(64, .75f, true) {
        override fun removeEldestEntry(eldest: MutableMap.MutableEntry<FormulaLook, FormulaPicture?>) = size > 500
    }
    private var formulaJob: Job? = null
    /** Calls [shown] after every part of the pictures. A new request takes the place of the last one. */
    internal fun drawFormulas(looks: List<Pair<FormulaLook, Int>>, shown: () -> Unit) {
        formulaJob?.cancel()
        if (looks.isEmpty()) return
        formulaJob = viewModelScope.launch {
            try { keepFormulas(looks, shown) }
            catch (cancel: CancellationException) { throw cancel }
            catch (_: Exception) {}
        }
    }
    private suspend fun keepFormulas(looks: List<Pair<FormulaLook, Int>>, shown: () -> Unit) {
        for ((room, group) in looks.distinct().groupBy({ it.second }, { it.first })) for (part in group.chunked(40)) {
            val drawn = io { it.formulas(part, room) }
            part.zip(drawn).forEach { (look, picture) -> formulas[look] = picture }
            shown()
        }
    }
    fun search(term: String) = loadPage(term, if (term == query) searchPage else SearchPage.first)
    internal fun showIndex(view: Panel) = transition(leaving = true) { panel = view }
    internal suspend fun properties(text: String) = io { db ->
        db.list("properties", "text" to text).objects().map {
            NoteProperty(it.getString("name"), it.getString("kind"), it.getString("value"), it.getBoolean("editable"))
        }
    }
    internal suspend fun changeProperty(source: PropertySource, property: NoteProperty, originalName: String?,
                                        remove: Boolean): PropertyEdit = io { db ->
        val args = buildList<Pair<String, Any>> {
            add("text" to source.text)
            add("name" to property.name)
            add("kind" to property.kind)
            add("value" to property.value)
            if (originalName != null) add("originalName" to originalName)
            if (remove) { require(originalName != null); add("remove" to true) }
        }
        val after = db.obj("setProperty", *args.toTypedArray()).getString("text")
        check(after.toByteArray().size <= MAX_FOLDER_FILE) { tr("The updated note exceeds 50 MiB.") }
        propertyEdit(source.text, after)
    }
    internal suspend fun tags(query: String) = io { db ->
        db.list("tags", "query" to query, "limit" to 500).objects().map {
            TagCount(it.getString("tag"), it.getInt("count"))
        }
    }
    internal suspend fun graph(query: String, center: String?, depth: Int, orphans: Boolean) = io { db ->
        val args = buildList<Pair<String, Any>> {
            add("query" to query)
            add("limit" to 100)
            add("orphans" to orphans)
            if (center != null) { add("path" to center); add("depth" to depth) }
        }
        NoteGraph.parse(db.obj("graph", *args.toTypedArray()))
    }
    fun turnPage(target: SearchPage) {
        val (term, page) = found
        if (query.isNotBlank() && query == term && (target === page.previous || target === nextPage)) loadPage(term, target)
    }
    private fun loadPage(term: String, page: SearchPage, restore: SearchPosition? = null) {
        val typed = query != term
        cancelSearch()
        searchError = null
        if (typed || page !== searchPage || restore != null) restoreList = restore
        query = term
        searchPage = page
        if (term.isBlank()) { answer(files); return }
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
                answer(result.items, page.following(result))
            } catch (error: Exception) {
                currentCoroutineContext().ensureActive()
                if (activeSearch === pending) {
                    answer(emptyList())
                    searchError = error.forDisplay("Search failed.")
                }
            } finally {
                if (activeSearch === pending) {
                    activeSearch = null
                    searchLoading = false
                }
            }
        }
    }
    private fun followHeading(title: String, remember: Boolean = true) {
        if (!annotationsReady) {
            goal = { followHeading(title, remember) }
            return
        }
        val heading = structure.outline.firstOrNull { it.title.equals(title, true) }
        if (heading != null) jump(heading.start, remember) else problem = tr("Heading not found.")
    }
    /** Hands an address to the browser or the mail program. Nothing of it was loaded before. */
    fun openWeb(address: String) {
        if (!webAddress(address)) return
        val action = if (address.startsWith("mailto:", ignoreCase = true)) Intent.ACTION_SENDTO else Intent.ACTION_VIEW
        val opened = runCatching {
            app.startActivity(Intent(action, Uri.parse(address)).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
        }
        if (opened.isFailure) problem = tr("No app can open this link.")
    }
    fun chooseLink(path: String, newTab: Boolean = choiceTab) = visit(path, heading = choiceHeading, newTab = newTab)
    fun settleMissingLink(create: Boolean) {
        val path = missingLink ?: return
        missingLink = null
        if (create) createNote(path)
    }
    fun resolve(target: String, newTab: Boolean = false) = task {
        val origin = panel
        val heading = target.substringAfter('#', "").takeIf { it.isNotEmpty() }
        if (target.startsWith("#")) {
            followHeading(heading.orEmpty())
            return@task
        }
        val generation = display
        val found = io { it.list("resolve", "target" to target).strings() }
        if (generation != display) return@task
        if (found.isEmpty() && linkExtension(target) in SOURCE_TYPES) {
            val from = note.path
            val files = io { sourceTargets(target, from, it.sources()) }
            if (generation != display) return@task
            when (files.size) {
                0 -> problem = tr("File not found.")
                1 -> showSource(files.first())
                else -> { sources = files; panel = Panel.SOURCES }
            }
            return@task
        }
        if (found.isEmpty() && attachmentLink(target)) {
            present(target, generation)
            return@task
        }
        choiceHeading = heading
        choiceTab = newTab
        choices = found
        when (choices.size) {
            0 -> {
                val path = io { it.obj("newLinkPath", "target" to target).opt("path") as? String }
                if (generation != display || panel != origin) return@task
                if (path.isNullOrBlank()) problem = tr("Note not found.") else missingLink = path
            }
            1 -> chooseLink(choices.first())
            else -> panel = Panel.OUTLINE
        }
    }
    /** Opens a file of the list as a link to it does. */
    fun openAttachment(path: String) = task { present("./$path", display) }
    /** Shows an attachment the core located. Pixels are bounded before decoding. */
    private suspend fun present(target: String, generation: Int) {
        val (found, image) = io { db ->
            val item = db.attachment(target)
            item to if (item.type in PREVIEW_IMAGES) runCatching { preview(item) }.getOrNull() else null
        }
        if (generation != display) return
        attachment = found
        picture = image
        panel = Panel.ATTACHMENT
    }
    private fun preview(item: Attachment, limit: Int = 2048): Bitmap? {
        if (item.size > 50L * 1024 * 1024) return null
        // Turns a photo the way it was taken, and reads a small version of a large one.
        return ImageDecoder.decodeBitmap(ImageDecoder.createSource(item.file)) { decoder, info, _ ->
            val (width, height) = info.size.width to info.size.height
            check(width.toLong() * height <= 200_000_000)
            var sample = 1
            while (width / sample > limit || height / sample > limit) sample *= 2
            decoder.setTargetSampleSize(sample)
            decoder.allocator = ImageDecoder.ALLOCATOR_SOFTWARE
        }
    }
    fun listSources() = task {
        sources = io { it.sources() }
        panel = Panel.SOURCES
    }
    /** Opens an HTML page, or a CSS, JavaScript or JSON file as source. */
    fun openSource(path: String) = task { showSource(path) }
    private suspend fun showSource(path: String) {
        val previous = page
        val entry = path.takeIf(::pageFile)
        val (file, kept, opened) = io { db ->
            previous?.let { runCatching { db.closePage(it) } }
            // A page that cannot be displayed still opens as source, where it can be repaired.
            Triple(db.source(path), keptSources.find(db.name, path), entry?.let { runCatching { db.openPage(it) } })
        }
        sourceEntry = entry
        page = opened?.getOrNull()
        pageError = opened?.exceptionOrNull()?.forDisplay("Couldn’t display this page.").orEmpty()
        sourceLeaving = null
        sourceShown = entry == null
        beginSource(file, kept)
        panel = Panel.APP
    }
    /** Shows a file that was just read, with the changes that were not saved before the app ended. */
    private fun beginSource(file: Note, kept: KeptSource?) {
        sourceKept = kept != null
        val draft = kept?.takeIf { it.text != file.text }
        // With the version that they were made in, a save never writes over what came into the file since.
        sourceFile = if (draft == null) file else Note(file.path, draft.base, draft.version)
        if (draft == null) forgetSource() else sourceShown = true
        sourceState = null
        sourceDraft = draft?.text
        sourceDirty = draft != null
        sourceNotice = if (draft == null) "" else tr("Your unsaved changes from last time are here.")
        sourceClash = false
        if (draft != null && draft.version != file.version) meetChange(sourceNotice + "\n")
        sourceLoad++
    }
    private fun meetChange(before: String = "") {
        sourceClash = true
        sourceNotice = before + tr("This file changed outside the app. Your text can be saved as a copy beside it.")
    }
    /** Keeps unsaved source until it is saved or discarded. Not on a worker: Android may end the app right after this. */
    fun keepSource() {
        val file = sourceFile ?: return
        val text = sourceField?.text?.toString() ?: return
        if (sourceDirty) runCatching {
            keptSources.keep(KeptSource(vault.name, file.path, file.version, file.text, text))
            sourceKept = true
        }
    }
    private fun forgetSource() {
        val file = sourceFile ?: return
        if (!sourceKept) return
        sourceKept = false
        runCatching { keptSources.forget(vault.name, file.path) }
    }
    fun editSource(path: String) = leaveSource {
        task {
            val (file, kept) = io { it.source(path) to keptSources.find(it.name, path) }
            beginSource(file, kept)
        }
    }
    fun sourceEdited() {
        sourceEdits++
        sourceDirty = true
    }
    fun showPage(shown: Boolean) {
        if (shown) leaveSource { sourceShown = false; checkSource() } else sourceShown = true
    }
    /** Runs [next] at once, or after the person saved or discarded the unsaved source. */
    fun leaveSource(next: () -> Unit) {
        if (sourceDirty) sourceLeaving = next else next()
    }
    fun settleSource(save: Boolean?, text: String) {
        val next = sourceLeaving ?: return
        sourceLeaving = null
        when (save) {
            true -> if (sourceClash) copySource(text, next) else saveSource(text, next)
            false -> {
                forgetSource()
                sourceState = null
                sourceDirty = false
                sourceLoad++
                next()
            }
            null -> Unit
        }
    }
    /** The command, from a keyboard. */
    fun saveSource() {
        val text = sourceField?.text?.toString() ?: return
        if (sourceDirty) saveSource(text)
    }
    /** Keeps the typed text in a new file beside the one that another program changed, and goes on with that one. */
    fun copySource(text: String, then: () -> Unit = {}) = task {
        val file = sourceFile ?: return@task
        if (sourceSaving) return@task
        sourceSaving = true
        val edits = sourceEdits
        val (copy, latest) = try {
            io { db ->
                val names = db.vault.resolve(file.path).parentFile?.list().orEmpty().map { it.lowercase() }.toSet()
                db.saveSource(Note(copyPath(file.path, names), "", ""), text) to runCatching { db.source(file.path) }.getOrNull()
            }
        } finally { sourceSaving = false }
        if (sourceFile !== file) return@task
        problem = ""
        // What was typed meanwhile is in neither file yet.
        if (edits == sourceEdits) {
            forgetSource()
            if (latest == null) showSource(copy.path) else beginSource(latest, null)
        }
        sourceNotice = tr("Saved as {0}", copy.path.substringAfterLast('/'))
        if (sourceDirty) return@task
        val told = sourceNotice
        then()
        if (panel != Panel.APP) inform(told)
    }
    /** Saves the source as typed. The page is read again, so the display shows the saved version. */
    fun saveSource(text: String, then: () -> Unit = {}) = task {
        val file = sourceFile ?: return@task
        // A repeated command would send the version that the save in flight replaces.
        if (sourceSaving) return@task
        sourceSaving = true
        val entry = sourceEntry
        val shown = page
        val edits = sourceEdits
        val (saved, opened) = try {
            io { db ->
                val saved = if (text == file.text) file else db.saveSource(file, text)
                saved to entry?.let {
                    shown?.let { old -> runCatching { db.closePage(old) } }
                    runCatching { db.openPage(it) }
                }
            }
        } catch (cancel: CancellationException) { throw cancel }
        catch (refused: Exception) {
            val now = io { db -> runCatching { db.source(file.path).version }.getOrNull() }
            if (sourceFile !== file || now == file.version) throw refused
            meetChange()
            error(tr("Could not save: {0}", tr("This file changed outside the app.")))
        } finally { sourceSaving = false }
        if (sourceFile !== file || page !== shown) {
            opened?.getOrNull()?.let { extra -> withContext(Dispatchers.IO) { runCatching { extra.vault.closePage(extra) } } }
            return@task
        }
        sourceFile = saved
        sourceDirty = edits != sourceEdits
        if (!sourceDirty) forgetSource() else if (sourceKept) keepSource()
        sourceNotice = ""
        sourceClash = false
        if (opened != null) {
            page = opened.getOrNull()
            pageError = opened.exceptionOrNull()?.forDisplay("Couldn’t display this page.").orEmpty()
        }
        then()
    }
    /** Files change under an open panel through sync or another app. */
    fun checkSource() = task {
        val file = sourceFile ?: return@task
        val entry = sourceEntry
        val shown = page
        val (latest, opened) = io { db ->
            val stale = entry != null && (shown == null || !runCatching { db.pageCurrent(shown) }.getOrDefault(false))
            db.source(file.path) to if (stale) {
                shown?.let { old -> runCatching { db.closePage(old) } }
                runCatching { db.openPage(entry!!) }
            } else null
        }
        if (sourceFile !== file || page !== shown) {
            opened?.getOrNull()?.let { extra -> withContext(Dispatchers.IO) { runCatching { extra.vault.closePage(extra) } } }
            return@task
        }
        if (opened != null) {
            page = opened.getOrNull()
            pageError = opened.exceptionOrNull()?.forDisplay("Couldn’t display this page.").orEmpty()
            if (shown != null) sourceNotice = if (shown.halted || shown.running) tr("Scripts stopped because the app changed.")
                else tr("Reloaded after an external change.")
        }
        if (latest.version != file.version) {
            if (sourceDirty) meetChange()
            else {
                sourceFile = latest
                sourceState = null
                sourceLoad++
            }
        }
    }
    /** A page whose renderer ended, or a device without a usable WebView, falls back to the source. */
    fun pageFailed(failed: HtmlPage, reason: String) {
        if (page !== failed) return
        page = null
        pageError = reason
        viewModelScope.launch(Dispatchers.IO) { runCatching { failed.vault.closePage(failed) } }
    }
    private fun closeSource() {
        val shown = page
        page = null
        pageError = ""
        sourceEntry = null
        sourceFile = null
        sourceState = null
        sourceDraft = null
        sourceKept = false
        sourceDirty = false
        sourceLeaving = null
        sourceNotice = ""
        sourceClash = false
        if (shown != null) viewModelScope.launch(Dispatchers.IO) { runCatching { shown.vault.closePage(shown) } }
    }
    private fun collapse(paths: Set<String>) {
        if (collapsedFolders == paths) return
        collapsedFolders = paths
        prefs.edit().putStringSet("$vaultName.collapsed", paths).apply()
    }
    fun toggleFolder(path: String) {
        collapse(if (path in collapsedFolders) collapsedFolders - path else collapsedFolders + path)
    }
    fun collapseAll(collapse: Boolean) {
        this.collapse(if (collapse) folderPaths.toSet() else emptySet())
    }
    /** Opens the folders above a note. A search goes on, and shows it when it answers. */
    private fun reveal(path: String) {
        collapse(collapsedFolders.filterNot { path.startsWith("$it/") }.toSet())
    }
    /** Why a new note or folder cannot have this path, or the one at [from] when it is renamed. Null when it can. */
    internal suspend fun nameProblem(path: String, from: String?): String? = io {
        (if (from == null) it.run("checkName", "path" to path)
            else it.run("checkName", "path" to path, "from" to from)) as? String
    }
    /** How many notes link to this one. */
    internal suspend fun linkingNotes(path: String): Int = try { settled(path).let { now -> io { it.list("backlinks", "path" to now).length() } } }
        catch (cancel: CancellationException) { throw cancel }
        catch (_: Exception) { 0 }
    fun createFolder(path: String, done: () -> Unit = {}) = transition {
        fun make(db: Bridge) { db.run("createFolder", "path" to path) }
        if (external) inFolder { folders.createFolder(it, path) { make(it) } } else io { make(it) }
        done()
        reveal(path)
        // No search finds a folder.
        leaveSearch()
        refreshLibrary(index = false)
    }
    /** What goes with a folder. Names that begin with a dot are not counted. */
    internal suspend fun folderContents(path: String) = io { db ->
        val found = db.obj("folderContents", "path" to path)
        val notes = found.getInt("notes")
        // The notes are files as well.
        val here = FolderContents(notes, found.getInt("files") - notes, found.getInt("folders"))
        // The opened folder can have files that the app has no copy of. They go with it.
        val there = if (external) folders.contents(db, path) else null
        if (there == null) here else FolderContents(maxOf(here.notes, there.notes), maxOf(here.files, there.files),
            maxOf(here.folders, there.folders))
    }
    /** Deletes a folder with all that is in it. Its tabs close, and the undo opens them again. */
    fun deleteFolder(path: String) = transition {
        fun inside(other: String) = other.startsWith("$path/")
        fun tab(other: String, position: Position) = position.copy(tab = tabs.indexOf(other), pin = other in pinned)
        val open = inside(note.path)
        val shown = if (open && note.version.isNotEmpty()) tab(note.path, current) else null
        val closed = tabs.filter { inside(it) && it != note.path }.map { tab(it, tabPositions[it] ?: Position(it, 0, 0)) }
        val marked = bookmarks.filter(::inside)
        fun remove(db: Bridge): String? {
            if (db.vault.resolve(path).list().isNullOrEmpty()) { db.run("deleteFolder", "path" to path); return null }
            return db.obj("deleteFolder", "path" to path, "contents" to true).getString("id")
        }
        val id = if (!external) io { remove(it) } else holding(tr("Comparing files"), tr("The folder is deleted afterwards."), tr("Comparison stopped")) { step ->
            inFolder { db ->
                folders.deleteFolder(db, path, step, here = { remove(db) }) { gone ->
                    if (gone == null) db.run("createFolder", "path" to path) else db.run("restoreFolder", "id" to gone)
                }
            }
        }
        // What another program changed there meanwhile has stayed, and comes back with the next look.
        if (external) looksAgain = true
        folderIssues = folderIssues.filterNot { inside(it.path) }
        closed.forEach { forgetDeleted(it.path) }
        for (history in listOf(stack, ahead, recentlyClosed)) history.removeAll { inside(it.path) && it.path != note.path }
        inform(tr("Deleted “{0}”.", Entry(path, folder = true).title), tr("Undo")) {
            if (id == null) createFolder(path) else restoreFolder(id, marked, closed, shown)
        }
        if (shown != null) closeDeleted(neighbour(note.path), keepPanel = panel == Panel.NOTES)
        else if (open) show(untitled(), keepPanel = true)
        refreshLibrary(index = false)
        if (linked) sync()
    }
    /** Brings a deleted folder back with all that was in it, the bookmarks of the notes that were [marked], and the tabs that were
     *  [closed] with the one that was [shown]. From the [list] of what was deleted, it says what came back. */
    internal fun restoreFolder(id: String, marked: List<String> = emptyList(), closed: List<Position> = emptyList(), shown: Position? = null,
                               list: Boolean = false) = transition(leaving = true) {
        val answer = io { it.obj("restoreFolder", "id" to id) }
        val path = answer.getString("path")
        val skipped = answer.getJSONArray("skipped").length()
        if (external) giveFolder(path)
        val (notes, back) = io { db ->
            fun there(other: String) = db.vault.resolve(other).isFile
            marked.filter(::there).forEach { db.run("setBookmark", "path" to it, "enabled" to true) }
            closed.filter { there(it.path) } to shown?.takeIf { there(it.path) }
        }
        for (tab in (notes + listOfNotNull(back)).sortedBy { it.tab }) {
            tabPositions[tab.path] = tab
            putTab(tab)
        }
        if (back != null) {
            val found = prepare(read(back.path))
            rememberVisit()
            show(found, back, keepPanel = panel == Panel.NOTES)
        }
        if (list) closePanel()
        when {
            skipped == 1 -> inform(tr("1 file has a newer file in its place and was not restored."))
            skipped > 1 -> inform(tr("{0} files have a newer file in their place and were not restored.", skipped))
            list -> inform(tr("Restored {0}.", Entry(path, folder = true).title))
        }
        reveal("$path/")
        refreshLibrary(index = false)
        if (linked) sync()
    }
    /** Puts a folder that came back into the opened folder as well. What a break in the middle leaves out follows with the
     *  comparison of all files that the mark asks for. */
    private suspend fun giveFolder(path: String) {
        val owed = folderAway.noted
        folderAway.note()
        try {
            holding(tr("Copying files"), tr("The opened folder gets its files back."), tr("Stopped. The whole folder is compared next.")) { step ->
                inFolder { folders.give(it, path, step) }
            }
            if (!owed) folderAway.forget()
        } catch (error: Exception) {
            currentCoroutineContext().ensureActive()
            if (error !is CancellationException) problem = error.forDisplay("Check the destination.")
            looksAgain = true
        }
    }
    internal suspend fun deletedFolders() = io { db ->
        db.list("deletedFolders").objects().map {
            DeletedFolder(it.getString("id"), it.getString("path"), it.getInt("files"), it.getLong("deleted"))
        }
    }
    fun bookmarkAction(path: String) = if (path in bookmarks) tr("Remove bookmark") else tr("Add bookmark")
    fun toggleBookmark(path: String) = task {
        val owner = vault
        serial.withLock {
            if (vault !== owner) return@withLock
            val enabled = path !in bookmarks
            bookmarks = io { it.list("setBookmark", "path" to path, "enabled" to enabled).strings() }
            inventoryRevision++
            if (panel == Panel.COMMANDS) closePanel()
        }
    }
    internal suspend fun noteOptions(update: NoteOptions? = null) = io { it.noteOptions(update) }
    private fun noteTime(): Array<Pair<String, String>> {
        val now = LocalDateTime.now()
        return arrayOf("date" to now.toLocalDate().toString(),
            "time" to now.format(DateTimeFormatter.ofPattern("HH:mm", Locale.ROOT)))
    }
    fun openDailyNote() = transition(leaving = true) {
        val daily = try { io { it.obj("dailyNote", *noteTime()).note() } }
            catch (e: IllegalStateException) {
                if (e is CancellationException) throw e
                val folder = io { db -> db.noteOptions().dailyFolder.takeUnless { db.vault.resolve(it).isDirectory } } ?: throw e
                failure = Notice(tr("The daily notes folder “{0}” was not found.", folder), tr("Choose a folder…")) {
                    showSetting("Daily notes folder")
                }
                return@transition
            }
        if (daily.path == note.path && daily.version == note.version) closePanel()
        else openCreated(daily, editBlank = daily.text.isEmpty())
    }
    fun showTemplates() = transition {
        val generation = display
        val (paths, folder) = io { it.list("templateList").strings() to it.noteOptions().templateFolder }
        if (generation == display && panel == Panel.COMMANDS && mode != Mode.READ) {
            templates = templatesIn(paths, folder)
            templatesNowhere = folder.isEmpty() && templates.isEmpty()
            panel = Panel.TEMPLATES
        }
    }
    fun insertTemplate(path: String, insert: (String) -> Boolean) = transition {
        val generation = display
        val rev = revision
        // The provisional name of a note is not one.
        val title = if (note.version.isEmpty()) "" else Entry(note.path).title
        val rendered = io { it.obj("templateText", "path" to path, "title" to title, *noteTime()).getString("text") }
        if (generation != display || rev != revision || panel != Panel.TEMPLATES || mode == Mode.READ) return@transition
        if (rendered.isEmpty() || insert(rendered)) closePanel()
    }
    /** Counts the requests to put the caret into the text. The Activity follows them once nothing covers it. */
    var focusing by mutableIntStateOf(0)
        private set
    /** Whether the last request asked for the keyboard on the screen as well: someone wants to write now. */
    var typing = false
        private set
    fun focusText(type: Boolean = false) {
        typing = type
        focusing++
    }
    /** A request from outside the app. The open note is saved first, as before any other note. */
    internal fun receive(request: Inbox.Request) = when (request) {
        Inbox.Blank -> transition(leaving = true) {
            if (note.version.isNotEmpty() || dirty) {
                rememberVisit()
                show(untitled())
                leaveSearch()
            } else panel = Panel.CLOSED
            writing = true
            focusText(type = true)
        }
        Inbox.Daily -> openDailyNote()
        is Inbox.Shared -> transition(leaving = true) {
            val attached = mutableListOf<String>()
            val saved = mutableListOf<Note>()
            val failed = request.failed.toMutableList()
            val folder = attachmentFolder
            try {
                io { db ->
                    for (file in request.files) {
                        val path = childPath(folder, file.name)
                        try {
                            file.inputStream().use {
                                db.saveAttachment(path, "", it, file.length(), expected = null, limit = MAX_PICKED_ATTACHMENT)
                            }
                            attached += path
                        } catch (e: Exception) {
                            failed += tr("{0}: {1}", file.name, e.forDisplay("Couldn’t read the file."))
                        }
                    }
                    check(request.texts.isNotEmpty() || attached.isNotEmpty()) { failed.distinct().joinToString("\n") }
                    val first = (request.texts.take(1) + attached.map { "![[$it]]" }).joinToString("\n\n")
                    for (text in listOf(first) + request.texts.drop(1)) saved += db.saveNew(untitled().path, text + "\n")
                }
                withContext(Dispatchers.IO) { request.files.forEach { it.parentFile?.deleteRecursively() } }
                openCreated(saved.last(), editBlank = true)
                if (failed.isNotEmpty()) inform(failed.distinct().joinToString("\n"))
            } finally {
                // One that cannot be kept does not hold back those before it.
                if (external) (attached + saved.map { it.path }).forEach(::reconcile)
                if (saved.size < request.texts.size) refreshLibrary(index = false)
            }
        }
    }
    fun createNote(path: String, done: () -> Unit = {}) = transition(leaving = true) {
        val created = io { it.obj("save", "path" to notePath(path), "version" to "", "text" to "").note() }
        done()
        openCreated(created, editBlank = true)
    }
    /** Makes a copy beside the note and opens it. */
    fun duplicate(target: String = note.path) = transition(leaving = true) {
        val path = settled(target)
        val copy = io { db ->
            val version = db.obj("read", "path" to path).getString("version")
            val names = db.vault.resolve(path).parentFile?.list().orEmpty().map { it.lowercase() }.toSet()
            db.obj("duplicate", "path" to path, "version" to version, "to" to copyPath(path, names)).note()
        }
        openCreated(copy, editBlank = false, keepSearch = true)
    }
    private suspend fun openCreated(saved: Note, editBlank: Boolean, keepSearch: Boolean = false) {
        prepare(saved)
        if (saved.path != note.path) rememberVisit(current.copy(search = if (keepSearch) null else searchBeside()))
        show(saved, tabPositions[saved.path])
        if (editBlank) writing = true
        if (editBlank && saved.text.isBlank()) focusText(type = true)
        reveal(saved.path)
        if (!keepSearch) leaveSearch()
        refreshLibrary(index = false)
        if (linked) sync()
    }
    /** What a move did to the links that lead there: the notes that changed, by the id of the change, the changes that wait for a
     *  decision, and the number of notes that could not be changed. */
    private class Relinked(answer: JSONObject) {
        val updated = answer.optJSONArray("updated")?.objects().orEmpty().map { it.getString("id") to it.getString("path") }
        val waiting = answer.optJSONArray("proposals")?.objects().orEmpty().map { it.getString("id") }
        val skipped = answer.optJSONArray("skipped")?.length() ?: 0
    }
    fun rename(path: String, origin: String = note.path, folder: Boolean = false, done: () -> Unit = {}) =
        move(path, origin, folder, null, done)
    /** Gives a note, a file or a folder another path, and the links that lead there as well. With [back] it takes back the move
     *  that did this to the links. */
    private fun move(path: String, origin: String, folder: Boolean, back: Relinked?, done: () -> Unit = {}): Unit = transition {
        val from = if (folder) origin else settled(origin)
        val to = if (folder) path else filePath(path, from)
        if (to == from) { done(); return@transition }
        val unnamed = from == note.path && note.version.isEmpty()
        if (!unnamed) {
            settleLinking(from, to, folder)
            settleOutside(from, folder)
        }
        val base = if (folder) null else version(from)
        fun change(db: Bridge) = when {
            unnamed -> db.obj("save", "path" to to, "version" to "", "text" to base?.text.orEmpty())
            back != null -> db.undoMove(from, to, base?.version, back.updated.map { it.first } + back.waiting)
            base == null -> db.obj("moveFolder", "path" to from, "to" to to, "links" to "update")
            else -> db.obj("rename", "path" to from, "version" to base.version, "to" to to, "links" to "update")
        }
        // Until the changed links are in the opened folder as well, a break makes the next start compare all of it.
        val owner = vault
        val owed = !external || unnamed || folderAway.noted
        if (!owed) folderAway.note()
        val renamed = try {
            if (external && !unnamed) inFolder { folders.move(it, from, to, folder) { change(it) } } else io { change(it) }
        } catch (error: Exception) {
            if (!owed && error !is CancellationException && vault === owner) folderAway.forget()
            throw error
        }
        done()
        folderIssues = folderIssues.filterNot { it.path == from || it.path.startsWith("$from/") }
        fun moved(old: String) = movedPath(old, from, to, folder)
        movePlaces(from, to, folder)
        if (folder) {
            collapse(collapsedFolders.map(::moved).toSet())
            moved(attachmentFolder).let { if (it != attachmentFolder) attachTo(it) }
        }
        val links = Relinked(renamed)
        // The answer does not name the notes whose links went back.
        val changed = (back?.updated.orEmpty().map { moved(it.second) } + links.updated.map { it.second }).distinct()
        val active = moved(note.path)
        if (active != note.path) {
            val page = if (folder) read(active) else renamed.note()
            show(page, currentIn(page.text), keepPanel = panel == Panel.NOTES)
        } else {
            if (panel == Panel.COMMANDS) closePanel()
            if (active in changed) reloadCurrent(resolving = true)
        }
        reveal(to)
        refreshLibrary(index = false)
        if (linked) sync()
        if (external) changed.forEach(::reconcile)
        if (!owed) task {
            // This waits behind all of them.
            folderLock.withLock { if (vault === owner && queued.isEmpty() && folderIssues.isEmpty()) folderAway.forget() }
        }
        if (links.waiting.isNotEmpty() || back != null) countChanges()
        if (back == null && !unnamed) inform(movedNotice(from, to, folder, links.updated.size), tr("Undo"),
            if (links.waiting.isEmpty()) null else tr("Suggested changes") to { openReview(false) }) {
            // The changes that wait belong to the new name.
            if (panel == Panel.REVIEW) closePanel()
            move(from, to, folder, links)
        }
        if (links.skipped > 0) problem = if (links.skipped == 1) tr("Links couldn’t be updated in 1 file.")
            else tr("Links couldn’t be updated in {0} files.", links.skipped)
    }
    /** Where the person is in the open note, once it has this [text]: at the same words. */
    private fun currentIn(text: String): Position {
        if (text == source) return current
        val (start, end, line) = carried(source, text, listOf(cursor, cursorEnd, place?.line ?: 0))
        return current.copy(offset = start, end = end, place = place?.copy(line = line))
    }
    /** Another program may have changed the notes whose links change now. Their text comes from the opened folder first. */
    private suspend fun settleLinking(from: String, to: String, folder: Boolean) {
        if (!external) return
        // What does not work here is a matter of that note and is said with it.
        suspend fun attempt(work: suspend () -> Unit) {
            try { work() }
            catch (error: Exception) { if (error is CancellationException || error is SecurityException) throw error }
        }
        inFolder { db ->
            attempt {
                if (folder) for (file in folders.outside(db)) attempt { folders.take(db, file, ::editing) }
                else for (change in db.list("renamePreview", "path" to from, "to" to to).objects())
                    attempt { folders.settle(db, change.getString("path")) }
            }
        }
    }
    /** Tabs and the places to go back to follow a note or a folder to its new path. */
    private fun movePlaces(from: String, to: String, folder: Boolean = false) {
        fun moved(old: String) = movedPath(old, from, to, folder)
        for (history in listOf(stack, ahead, recentlyClosed)) history.replaceAll {
            val search = it.search?.run { copy(anchor = anchor?.let(::moved)) }
            it.copy(path = moved(it.path), search = search)
        }
        pinned = pinned.map(::moved).toSet()
        earlier.changed(::moved)
        // A question names the note as it is called now.
        asking = asking?.let { (entry, action) -> entry.copy(path = moved(entry.path)) to action }
        for ((i, old) in tabs.toList().withIndex()) {
            val new = moved(old)
            if (new != old) {
                tabs[i] = new
                texts.move(old, new)
                known.move(old, new)
                tabPositions.remove(old)?.let { tabPositions[new] = it.copy(path = new) }
            }
        }
        val seen = beside.map { (path, others) -> moved(path) to others.map(::moved).toSet() }
        beside.clear()
        beside.putAll(seen)
        saveTabs()
    }
    /** The file as it is now. The text of an attachment stays empty. */
    private suspend fun version(path: String): Note = when {
        path == note.path -> note
        isAttachment(path) -> Note(path, "", io { it.attachmentVersion(path) })
        else -> read(path)
    }
    /** A change in an opened folder. What was saved before it is there already. */
    private suspend fun <T> inFolder(work: suspend (Bridge) -> T): T {
        pauseScan()
        return folderLock.withLock {
            try { io(work) }
            catch (_: SecurityException) {
                connection = "Reconnect folder"
                error(tr("Select the same folder again."))
            }
        }
    }
    /** Work on many files that the page waits for. It can be stopped, as nothing was changed until then. */
    internal var working by mutableStateOf<FolderWork?>(null)
        private set
    @Volatile private var stopsWork = false
    fun stopWork() { stopsWork = true }
    /** [work] tells how many files are done, and of how many. [stopped] is said when the person ends it. */
    private suspend fun <T> holding(title: String, then: String, stopped: String, work: suspend ((Int, Int) -> Unit) -> T): T {
        stopsWork = false
        working = FolderWork(title, then, 0, 0)
        try {
            return work { done, all ->
                if (stopsWork) throw CancellationException()
                working = FolderWork(title, then, done, all)
            }
        } catch (cancel: CancellationException) {
            if (stopsWork) inform(stopped)
            throw cancel
        } finally { working = null }
    }
    /** A file has to be the same on this device and in the opened folder before it gets another name or goes. */
    private suspend fun settleOutside(path: String, folder: Boolean, leaving: Boolean = false) {
        if (!external) return
        if (folder) holding(tr("Comparing files"), tr("The folder gets its new name or place afterwards."), tr("Comparison stopped")) { step ->
            inFolder { folders.settleAll(it, path, step = step) }
        } else inFolder { folders.settle(it, path, leaving) }
        // The open note can be another one now.
        reloadCurrent(resolving = true)
    }
    fun trash(target: String = note.path) = transition {
        val path = settled(target)
        val open = note.path == path
        if (!open || note.version.isNotEmpty()) settleOutside(path, folder = false, leaving = true)
        val base = version(path)
        val marked = path in bookmarks
        if (base.version.isNotEmpty()) {
            fun remove(db: Bridge) { db.run("delete", "path" to base.path, "version" to base.version) }
            if (external) inFolder { db ->
                folders.delete(db, path, here = { remove(db) },
                    back = { db.restoreGone(base) })
            } else io { remove(it) }
            folderIssues = folderIssues.filterNot { it.path == path }
            inform(tr("Deleted {0}.", Entry(path).title), tr("Undo")) { undelete(base, open, marked) }
        }
        if (open) closeDeleted(neighbour(path), keepPanel = panel == Panel.NOTES) else forgetDeleted(path)
        refreshLibrary(index = false)
        if (linked) sync()
    }
    /** Brings a note back as it was: its text and history, its bookmark, and on the screen when it was there. With a [place],
     *  its tab and the caret are back as well. */
    private fun undelete(gone: Note, open: Boolean, marked: Boolean, place: Position? = null) = transition(leaving = true) {
        io {
            if (place != null) it.bringBack(gone) else it.restoreGone(gone)
            if (marked) it.run("setBookmark", "path" to gone.path, "enabled" to true)
        }
        if (open) {
            val back = prepare(read(gone.path))
            rememberVisit()
            if (place != null) putTab(place)
            show(back, place, keepPanel = panel == Panel.NOTES)
        }
        reconcile(gone.path)
        reveal(gone.path)
        refreshLibrary(index = false)
        if (linked) sync()
    }
    private fun forgetDeleted(path: String) {
        forgetTab(path)
        for (history in listOf(stack, ahead, recentlyClosed)) history.removeAll { it.path == path }
        saveTabs()
    }
    /** The open note is gone. [next] takes its place, or a blank note. */
    private fun closeDeleted(next: Pair<Note, Position?>?, keepPanel: Boolean) {
        prefs.edit().remove("$vaultName.path").apply()
        forgetDeleted(note.path)
        show(next?.first ?: untitled(), next?.second, keepPanel = keepPanel)
        if (next == null && !keepPanel) focusText()
    }
    /** A file action from the keyboard or a menu whose dialog is open. */
    internal var asking by mutableStateOf<Pair<Entry, FileAction>?>(null)
    /** Steps through the matches that the keyboard asked for. The find bar takes them one by one. */
    var findSteps by mutableIntStateOf(0)
        private set
    fun findNext(step: Int) { if (findOpen) findSteps += step else findOpen = true }
    /** What waits until the editor can take its links. */
    internal var picked by mutableStateOf(emptyList<Picked>())
        private set
    var attaching by mutableStateOf(false)
        private set
    internal fun pick(files: Picked) { if (files.photo != null || files.uris.isNotEmpty()) picked = picked + files }
    /** Keeps the files that wait first and hands their links to the text. Typing goes on meanwhile. */
    internal fun attachPicked(insert: (String) -> Unit) {
        val next = picked.firstOrNull() ?: return
        if (attaching) return
        picked = picked.drop(1)
        attaching = true
        val target = vault
        val folder = attachmentFolder
        val generation = display
        task {
            try {
                val kept = mutableListOf<String>()
                val failed = mutableListOf<String>()
                withContext(Dispatchers.IO) {
                    val photo = next.photo?.let { listOf { Offer(null, "image/jpeg", it.length()) { it.inputStream() } } }
                    for (file in photo ?: next.uris.map { { app.offer(it) } }) {
                        var name: String? = null
                        try {
                            val offer = file()
                            name = offer.name
                            kept += target.attach(offer, folder)
                        } catch (cancel: CancellationException) { throw cancel }
                        catch (e: Exception) {
                            val reason = e.forDisplay("Couldn’t read the file.")
                            failed += name?.let { tr("{0}: {1}", it, reason) } ?: reason
                        }
                    }
                }
                // Leaving the note saves it first. A link that arrives in between would be lost.
                snapshotFlow { busy }.first { !it }
                val told = mutableListOf<String>()
                if (kept.isNotEmpty()) {
                    if (vault === target && display == generation && mode != Mode.READ)
                        insert(kept.joinToString("\n") { "![[$it]]" })
                    else told += tr("Kept in the vault: {0}", kept.joinToString())
                    if (vault === target && external) kept.forEach(::reconcile)
                    if (vault === target) refreshLibrary(index = false)
                }
                // A photo that was just taken exists nowhere else.
                if (failed.isNotEmpty() && next.photo != null)
                    failure = Notice(failed.joinToString("\n"), tr("Retry")) { pick(next) }
                else {
                    told += failed.distinct()
                    next.release()
                }
                if (told.isNotEmpty()) inform(told.joinToString("\n"))
            } finally { attaching = false }
        }
    }

    /** Gives the editor the Markdown of what was copied from a page, or null when its plain words say as much. By then the text was
     *  read as well, which tells code from words, and no other note is on its way. */
    internal fun readPage(html: String, done: (String?) -> Unit) = viewModelScope.launch {
        val found = try { io { it.markdownOf(html) } }
            catch (cancel: CancellationException) { throw cancel }
            catch (_: Exception) { null }
        snapshotFlow { busy }.first { !it }
        withTimeoutOrNull(MOMENT) { snapshotFlow { structure; annotationsReady }.first { it } }
        done(found)
    }

    fun command(command: BundledCommand, start: Int, end: Int) = transition {
        val base = note
        val generation = display
        val result = io { it.command(base, command, start, end) }
        if (panel != Panel.COMMANDS || display != generation || note.version != base.version || dirty) return@transition
        when (command) {
            BundledCommand.MARKDOWN_LIST -> {
                proposal = result
                countChanges()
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
            val change = Proposal(checkNotNull(proposal))
            val value = try { io { it.obj("approve", "id" to id).note() } }
                catch (cancel: CancellationException) { throw cancel }
                catch (error: Exception) { error(refusal(change.path, change.before, error)) }
            lastApproved = id
            showChanged(value)
        } else io { it.run("reject", "id" to id) }
        countChanges()
        proposal = null
        panel = Panel.CLOSED
    }
    fun undoCommand() = transition {
        val id = checkNotNull(lastApproved)
        showChanged(io { it.obj("undo", "id" to id).note() })
        lastApproved = null
    }
    /** Shows a note that a command changed. The caret stays at its words, or where the note was left when another one is
     *  open. */
    private fun showChanged(value: Note) {
        if (value.path == note.path) { show(value, current); return }
        rememberVisit()
        show(value, tabPositions[value.path])
    }
    /** Puts new changes before the person. Nothing is written until they are approved. */
    private fun offer(changes: List<Proposal>) {
        reviewHistory = false
        reviewItems = changes
        reviewSelected = emptySet()
        reviewStatus = emptyMap()
        reviewDone = emptySet()
        countChanges()
        panel = Panel.REVIEW
    }
    /** Shows what the last answer of the AI panel would make of the text that is selected. */
    fun compareAnswer() = transition {
        val id = checkNotNull(agent.finished) { tr("Only the latest response is available.") }
        val base = note
        val start = minOf(cursor, cursorEnd)
        val end = maxOf(cursor, cursorEnd)
        check(base.version.isNotEmpty() && start in 0 until end && end <= base.text.length) { tr("Select the text to replace.") }
        val change = Proposal(io {
            it.obj("agentPropose", "id" to id, "path" to base.path, "version" to base.version,
                "start" to utf8Index(base.text, start), "end" to utf8Index(base.text, end))
        })
        offer(listOf(change))
        reviewSelected = setOf(change.id)
    }
    /** Shows the files of the last answer as changes. */
    fun reviewAnswerFiles() = transition {
        val id = checkNotNull(agent.finished) { tr("Only the latest response is available.") }
        offer(io { it.list("agentPropose", "id" to id, "files" to true).objects().map(::Proposal) })
    }
    fun openReview(history: Boolean) = transition {
        val items = io { it.proposals(history) }
        reviewHistory = history
        reviewItems = items
        reviewSelected = emptySet()
        reviewStatus = emptyMap()
        reviewDone = emptySet()
        panel = Panel.REVIEW
    }
    /** Shows a change that the HTML page asks for. False when the person is busy with something else. */
    internal fun reviewForPage(change: Proposal): Boolean {
        if (panel != Panel.APP || sourceShown || busy || sourceLeaving != null) { countChanges(); return false }
        offer(listOf(change))
        reviewSelected = setOf(change.id)
        return true
    }
    fun selectProposal(id: String, selected: Boolean) {
        if (!busy && id !in reviewDone) reviewSelected = if (selected) reviewSelected + id else reviewSelected - id
    }
    private val undecided get() = reviewItems.map { it.id }.filter { it !in reviewDone }.toSet()
    /** Every change that still waits is chosen. */
    val allSelected get() = undecided.let { it.isNotEmpty() && reviewSelected.containsAll(it) }
    fun selectAllProposals() {
        if (!busy) reviewSelected = if (allSelected) emptySet() else undecided
    }
    /** Why a change could not be made. Nobody has to try again when the note is gone. A file that the change would make,
     *  which has nothing [before] it, was never there. */
    private suspend fun refusal(path: String, before: String, error: Exception): String {
        val gone = before.isNotEmpty() && io { it.whereabouts(path, null) } == null
        return if (gone) tr("“{0}” was deleted.", noteName(path)) else error.forDisplay("Couldn’t apply the change.")
    }
    /** Approves, rejects or undoes the checked proposals one by one. The core verifies the
     * expected version of every note, so a failed item stays checked and the others proceed. */
    fun processReview(action: String) = transition {
        check(panel == Panel.REVIEW && (action == "undo") == reviewHistory &&
            action in setOf("approve", "reject", "undo")) { tr("Select the changes again.") }
        val history = reviewHistory
        val items = reviewItems
        var selected = reviewSelected
        var status = reviewStatus
        var done = reviewDone
        var reloaded: Note? = null
        val changed = mutableListOf<String>()
        for (item in items.filter { it.id in selected }) {
            try {
                if (action == "reject") io { it.run("reject", "id" to item.id) }
                else {
                    val saved = io { it.obj(action, "id" to item.id).note() }
                    changed += saved.path
                    if (saved.path == note.path) reloaded = saved
                    if (action == "undo" && item.id == lastApproved) lastApproved = null
                }
                status = status + (item.id to when (action) {
                    "approve" -> tr("Approved")
                    "reject" -> tr("Rejected")
                    else -> tr("Undone")
                })
                selected = selected - item.id
                done = done + item.id
            } catch (cancel: CancellationException) { throw cancel }
            catch (error: Exception) {
                status = status + (item.id to tr("Pending · {0}", refusal(item.path, item.before, error)))
            }
        }
        // show() closes the sheet. Keep the results visible after reloading the open note.
        reloaded?.let { show(it, current, keepPanel = overPage) }
        reviewHistory = history
        reviewItems = items
        reviewSelected = selected
        reviewStatus = status
        reviewDone = done
        countChanges()
        panel = Panel.REVIEW
        if (changed.isNotEmpty()) {
            if (reloaded == null) refresh()
            if (linked) sync()
            if (external) changed.forEach(::reconcile)
        }
    }
    /** Drafts of the vault, then the versions of the open note from the last to the first. */
    var versions by mutableStateOf<List<Version>>(emptyList())
        private set
    /** The last version of a full page of history. An older page can follow it. */
    var olderThan by mutableStateOf<String?>(null)
        private set
    fun recoveries(before: String? = null) = task {
        val path = note.path
        val (drafts, history) = io { db ->
            (if (before == null) db.list("drafts").objects() else emptyList()) to
                db.list("history", "path" to path, "before" to (before ?: JSONObject.NULL)).objects()
        }
        olderThan = history.lastOrNull()?.getString("id")?.takeIf { history.size == 100 }
        versions = (if (before == null) emptyList() else versions) + (drafts + history).map { Version(path, it) }
        panel = Panel.RECOVERY
    }
    internal suspend fun compare(before: String, after: String) =
        io { Comparison(it.obj("compare", "before" to before, "after" to after)) }
    /** The note as it is saved now, or null when it is gone. */
    internal suspend fun existing(path: String): Note? = try { read(path) }
        catch (cancel: CancellationException) { throw cancel }
        catch (_: Exception) { null }
    /** Writes an earlier text into its note. What the note says now becomes a version itself. */
    fun returnTo(version: Version) {
        if (busy) return
        // The draft that is chosen holds the text on the screen. Nothing else has to be kept of it.
        val held = dirty && version.draft != null && version.path == note.path && version.text == source
        if (held) dirty = false
        transition(leaving = true) {
            val (now, saved) = try { read(version.path).let { it to write(it, version.text) } }
                catch (error: Exception) { if (held) dirty = true; throw error }
            if (held) forgetUnsaved()
            if (version.draft != null) io { it.run("discard", "id" to version.draft) }
            inform(tr("Returned to the earlier version."), tr("Undo")) {
                transition(leaving = true) {
                    // Text written since then is not replaced.
                    val latest = read(saved.path)
                    check(latest.version == saved.version) { tr("The note changed since then.") }
                    write(latest, now.text)
                }
            }
        }
    }
    private suspend fun write(base: Note, text: String): Note {
        val saved = io { it.obj("save", "path" to base.path, "version" to base.version, "text" to text).note() }
        if (saved.path == note.path) show(saved, current) else closePanel()
        refreshLibrary(index = false)
        if (linked) sync()
        if (external) reconcile(saved.path)
        return saved
    }
    suspend fun missingNotes() = io { it.list("missingNotes", "includeAttachments" to true).strings() }
    /** The last copy of a deleted file. One that is no note has a size in the place of a text. */
    suspend fun missingNote(path: String): Pair<Note, Long?> = io {
        val found = it.obj("missingNote", "path" to path)
        if (found.isNull("text")) Note(path, "", found.getString("version")) to found.optLong("size") else found.note() to null
    }
    fun restoreMissing(preview: Note) = transition(leaving = true) {
        io { it.run("restoreMissing", "path" to preview.path, "version" to preview.version) }
        if (noteName(preview.path) == preview.path) {
            closePanel()
            inform(tr("Restored {0}.", Entry(preview.path).title))
        } else show(prepare(read(preview.path)))
        reconcile(preview.path)
        refreshLibrary(index = false)
        if (linked) sync()
    }
    suspend fun eraseWarning(path: String): String = io { it.obj("eraseWarning", "path" to path).getString("warning") }
    /** Returns what the person should know when traces may remain. */
    suspend fun eraseMissing(preview: Note): String? = io {
        val result = it.obj("eraseMissing", "path" to preview.path, "version" to preview.version)
        if (result.isNull("note")) null else result.getString("note")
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
        db.list("officialHistory", "credentials" to secret, "path" to path, "before" to (before ?: JSONObject.NULL)).objects().map {
            SyncVersion(it.getLong("seq"), it.getLong("created"), it.getLong("size"))
        }
    }
    suspend fun syncRevision(seq: Long): String? = historyRead { db, secret, path ->
        val value = db.obj("officialRevision", "credentials" to secret, "path" to path, "seq" to seq)
        if (value.isNull("text")) null else value.getString("text")
    }
    internal suspend fun previewHistoryCleanup(): HistoryCleanup {
        val selected = vault
        val generation = linkGeneration
        fun checkSelection() {
            if (vault !== selected || generation != linkGeneration || panel != Panel.SYNC ||
                !canTransfer || provider != "official") throw CancellationException()
        }
        checkSelection()
        val summary = authenticated { db, secret ->
            check(official.matchesSession(db.name)) { tr("Sign in again.") }
            db.obj("officialHistoryPreview", "credentials" to secret)
        }
        checkSelection()
        return HistoryCleanup(selected.name, generation, summary)
    }
    internal fun deleteOldHistory(confirmed: HistoryCleanup) = transition {
        check(canTransfer && provider == "official" && panel == Panel.SYNC &&
            confirmed.appliesTo(vaultName, linkGeneration)) { tr("Check the connection details.") }
        check(!syncRunning) { tr("Wait for sync to finish.") }
        val result = authenticated { db, secret ->
            check(official.matchesSession(db.name)) { tr("Sign in again.") }
            db.obj("officialHistoryCleanup", "credentials" to secret, "count" to confirmed.count,
                "bytes" to confirmed.bytes, "through" to confirmed.through)
        }
        inform(if (result.getLong("count") == 0L) tr("No old versions") else tr("Old versions deleted"))
        checkOfficial()
    }
    fun copyRecovery(text: String, draft: String? = null) = task {
        val selected = vault
        val generation = revision
        serial.withLock {
            if (selected !== vault || !edit.captured(generation) || busy) return@withLock
            val current = note
            val unsaved = dirty
            val body = source
            if (unsaved) io { it.run("draft", "path" to current.path, "text" to body, "version" to current.version) }
            val copy = untitled()
            val saved = io { it.saveNew(copy.path, text) }
            // The text is a note now. A draft of it would hold back the sync of the note it was made for.
            if (draft != null) io { it.run("discard", "id" to draft) }
            if (unsaved && body == text) io { db ->
                db.list("drafts").objects().filter { it.getString("path") == current.path &&
                    it.getString("version") == current.version && it.getString("text") == text }
                    .forEach { db.run("discard", "id" to it.getString("id")) }
            }
            if (edit.captured(generation)) show(saved) else inform(tr("Saved as {0}", noteName(saved.path)))
            refreshLibrary(index = false)
        }
    }

    /** Why a new vault cannot have this name. */
    fun vaultNameProblem(name: String): String? = when {
        !name.matches(Regex("[\\p{L}\\p{N}_ -]{1,64}")) || name.isBlank() ->
            tr("Use up to 64 letters, numbers, spaces, hyphens or underscores.")
        name in vaults || name in hiddenVaults || name in titles.values -> tr("A vault with this name already exists.")
        else -> null
    }
    fun openVault(name: String, create: Boolean = false) = transition(leaving = true) {
        if (create) vaultNameProblem(name)?.let { error(it) }
        switch(Bridge(app, name))
    }
    /** What was just saved reaches the opened folder first. */
    private suspend fun leaveFolder() {
        looking?.cancelAndJoin()
        scanning?.cancelAndJoin()
        comparesAgain = false
        looksAgain = false
        val done = withTimeoutOrNull(30_000) { folderLock.withLock { true } }
        check(done == true) { tr("Wait for the folder to finish saving.") }
    }
    private suspend fun switch(next: Bridge, first: String? = null) {
        leaveFolder()
        if (ready) { persist(); saveTabs() }
        agent.leave()
        news = null
        if (failure === unread) problem = ""
        named.clear()
        forgetAway()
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
        entries = emptyList()
        waitingChanges = 0
        listed = false
        backlinksFor = null
        backlinks = LinkedMentions()
        checking?.cancel()
        checkedLinks = null
        missing = emptySet()
        restoreList = null
        folderIssues = emptyList()
        vault = next
        livePictures.clear()
        pictureSizes.clear()
        vaultName = next.name
        backgroundSync = BackgroundSync.enabled(app, next.name)
        key = PairKey(app, next.name)
        cancelOAuth()
        provider = prefs.getString("provider." + next.name, "").orEmpty()
        destination = prefs.getString("target." + next.name, "").orEmpty()
        linked = key.has()
        external = folders.linked(next.name)
        connection = if (external) "Device folder" else if (linked) "Checking connection" else "On this device"
        forgetSync()
        prefs.edit().putString("vault", vaultName).apply()
        stack.clear()
        ahead.clear()
        recentlyClosed.clear()
        pinned = emptySet()
        tabs.clear()
        texts.clear()
        known.clear()
        beside.clear()
        behind.clear()
        earlier.clear()
        tabPositions.clear()
        folderPaths = emptyList()
        bookmarks = emptyList()
        collapsedFolders = emptySet()
        asking = null
        query = ""
        searchPage = SearchPage.first
        answer(emptyList())
        searchError = null
        ready = false
        note = Note("", "", "")
        edit.load("")
        lastApproved = null
        closeSource()
        closePanel()
        start(first)
    }
    fun copyIn(uri: Uri? = folders.last(), live: Boolean = false) = transition(leaving = true) {
        // A folder that is open already does not get a second copy.
        val open = if (live && uri != null) folders.openedAs(uri) else null
        if (open != null) {
            io { folders.reconnect(open, uri!!) }
            showVault(open)
            if (open == vaultName) { closePanel(); lookAtFolder() } else switch(Bridge(app, open))
            return@transition
        }
        val next = holding(tr("Copying files"), tr("The vault opens afterwards."), tr("Stopped. No vault was added.")) { step ->
            pauseScan()
            folderLock.withLock { io { folders.copyIn(checkNotNull(uri), live, step) } }
        }
        titles = folders.titles()
        hasTree = true
        switch(next.first, next.second)
    }
    fun detachTree() = transition {
        leaveFolder()
        io { folders.detach(it.name) }
        external = false
        folderAway.forget()
        forgetAway()
        folderIssues = emptyList()
        connection = "On this device"
    }
    fun stopScan() { scanning?.cancel() }
    /** Set while a comparison of the whole folder gives way to a change that the person makes. It can take minutes, and
     *  nobody could write until then. */
    private var comparesAgain = false
    private var looksAgain = false
    private suspend fun pauseScan() {
        if (looking?.isActive == true) looksAgain = true
        looking?.cancelAndJoin()
        if (!scanningFolder) return
        comparesAgain = true
        scanning?.cancelAndJoin()
    }
    private fun resumeScan() {
        val (compares, looks) = comparesAgain to looksAgain
        comparesAgain = false
        looksAgain = false
        // A comparison finds all that a look does.
        if (compares) scanFolder(again = true) else if (looks) lookAtFolder()
    }
    private suspend fun editing(path: String) = withContext(Dispatchers.Main.immediate) { path == note.path && dirty }
    /** Compares every file of the opened folder. [again] after something else came between, whose problem is still to be read. */
    fun scanFolder(uri: Uri? = null, again: Boolean = false) {
        if (!external || scanningFolder) return
        val selected = vault
        scanningFolder = true
        scanning = task {
            try {
                folderLock.withLock {
                    if (selected !== vault || !external) return@withLock
                    if (!again) problem = ""
                    connection = "Comparing files"
                    val (issues, fault) = folderAway.compared({
                        withContext(Dispatchers.IO) {
                            if (uri != null) folders.reconnect(selected.name, uri)
                            folders.scan(selected, ::editing)
                        }
                    }, ::folderFault)
                    folderIssues = issues
                    connection = if (issues.isEmpty()) "Folder up to date" else "Needs attention"
                    if (fault == null) forgetAway() else missFolder(fault)
                }
            } catch (cancel: CancellationException) { connection = "Comparison stopped"; throw cancel }
            catch (e: Exception) {
                connection = if (e is SecurityException) "Reconnect folder" else "Needs attention"
                problem = if (e is SecurityException) tr("Select the same folder again.") else e.forDisplay("Check the destination.")
            } finally {
                if (selected === vault) {
                    scanningFolder = false
                    refreshLibrary(index = false)
                    if (external && !comparesAgain && !dirty && note.version.isNotEmpty() &&
                        folderIssues.none { it.path == note.path }) refreshCurrent(note.path)
                }
            }
        }
    }
    /** The opened folder could not be reached. What is written meanwhile stays here, and all of it is compared once the
     *  folder is back, also after a restart. */
    private val folderAway = FolderAway({ prefs.getBoolean("$vaultName.folderAway", false) }) { away ->
        prefs.edit().apply { if (away) putBoolean("$vaultName.folderAway", true) else remove("$vaultName.folderAway") }.apply()
    }
    /** What was said about that since the vault was opened. */
    private var awayNotice: Notice? = null
    private suspend fun folderFault(): Exception? =
        io { try { folders.reach(it.name); null } catch (error: Exception) { error } }
    /** Says once which folder is missing, and every time when the person [asked]. */
    private fun missFolder(fault: Exception, asked: Boolean = false) {
        connection = "Reconnect folder"
        folderAway.note()
        if (awayNotice != null && !asked) return
        // Trying again does not bring a permission back.
        val refused = fault is SecurityException
        failure = Notice(tr("The folder “{0}” can’t be opened. This app has a copy of your notes, and you can go on writing.",
            folders.place(vaultName) ?: title()), if (refused) tr("Reconnect folder") else tr("Retry"),
            tr("Switch vault…") to { panel = Panel.VAULT }) { if (refused) panel = Panel.SYNC else lookAtFolder(asked = true) }
        awayNotice = failure
    }
    private fun forgetAway() {
        if (failure === awayNotice) problem = ""
        awayNotice = null
    }
    /** Finds what other programs added to an opened folder or changed there. Only files whose size or time is another than
     *  before are read. [asked] when the person wants to know, who then also learns why it did not work. */
    fun lookAtFolder(asked: Boolean = false) {
        if (!external || scanningFolder || looking?.isActive == true) return
        val selected = vault
        var taken = 0
        looking = task {
            try {
                val found = io { folders.outside(it) }
                if (folderAway.noted) {
                    forgetAway()
                    scanFolder()
                    return@task
                }
                for (file in found) {
                    // A note that is being saved comes in between.
                    val issue = folderLock.withLock {
                        if (selected !== vault || !external) return@task
                        try {
                            when (io { folders.take(it, file, ::editing) }) {
                                FolderChange.PULL -> { taken++; null }
                                FolderChange.CONFLICT -> FolderIssue(file.path, true)
                                else -> null
                            }
                        } catch (error: FolderSizeException) { FolderIssue(file.path, false, error.message) }
                        catch (error: Exception) {
                            if (error is CancellationException || error is SecurityException) throw error
                            // The next look tries this file again.
                            null
                        }
                    }
                    if (issue != null) {
                        folderIssues = folderIssues.filterNot { it.path == issue.path } + issue
                        connection = "Needs attention"
                    }
                }
            } catch (cancel: CancellationException) { throw cancel }
            catch (e: Exception) {
                val fault = folderFault()
                if (fault != null) { missFolder(fault, asked); return@task }
                if (e is SecurityException) connection = "Reconnect folder"
                if (asked) problem = if (e is SecurityException) tr("Select the same folder again.") else e.forDisplay("Check the destination.")
            } finally {
                if (selected === vault && taken > 0) {
                    refreshLibrary(index = false)
                    if (!dirty && note.version.isNotEmpty()) refreshCurrent(note.path)
                }
            }
        }
    }
    /** The command of the list. */
    fun refreshFiles() {
        lookAtFolder(asked = true)
        refreshLibrary()
    }
    private fun refreshCurrent(path: String) = task {
        val rev = revision
        val latest = try { read(path) }
            // It has another name by now, or gets one just then.
            catch (error: Exception) { if (path != note.path || busy) return@task else throw error }
        if (!dirty && revision == rev && path == note.path && latest.version != note.version)
            show(latest, current, keepPanel = true)
    }
    fun keepBoth(path: String) = transition {
        check(external && !scanningFolder)
        val copy = folderLock.withLock { checkNotNull(io { folders.reconcile(it, path, keepBoth = true) }) }
        folderIssues = folderIssues.filterNot { it.path == path }
        connection = if (folderIssues.isEmpty()) "Both versions saved locally" else "Needs attention"
        if (path == note.path) show(read(path), current, keepPanel = true)
        refreshLibrary(index = false)
        inform(tr("Local copy saved as {0}. Compare the entire folder to upload it.", noteName(copy)))
    }
    fun restoreFolderFile(issue: FolderIssue) = transition {
        val missing = checkNotNull(issue.missing)
        folderLock.withLock {
            check(external && !scanningFolder && issue in folderIssues) { tr("Files changed. Compare again.") }
            io { folders.reconcile(it, issue.path, restore = missing, skip = ::editing) }
            folderIssues = folderIssues.filterNot { it.path == issue.path }
            connection = if (folderIssues.isEmpty()) "Folder up to date" else "Needs attention"
        }
        if (!missing.external) {
            refreshLibrary(index = false)
            if (note.path == issue.path) show(read(issue.path), current, keepPanel = true)
        }
    }
    private fun reconcile(path: String) {
        if (!external || path.isBlank() || connection == "Reconnect folder") return
        val root = vault
        val id = root.name + "/" + path
        queued += id
        task {
            folderLock.withLock {
                if (!queued.remove(id) || vault !== root || !external) return@withLock
                connection = "Comparing files"
                try {
                    io { folders.reconcile(it, path, skip = ::editing) }
                    folderIssues = folderIssues.filterNot { it.path == path }
                    connection = if (folderIssues.isEmpty()) "Saved to folder" else "Needs attention"
                    if (path == note.path && !dirty) {
                        refreshCurrent(path)
                    }
                } catch (cancel: CancellationException) {
                    throw cancel
                } catch (error: Exception) {
                    val fault = folderFault()
                    if (fault != null) { missFolder(fault); return@withLock }
                    connection = if (error is SecurityException) "Reconnect folder" else "Needs attention"
                    val known = folderIssues.any { it.path == path }
                    val missing = (error as? MissingOriginal)?.copy
                    val reason = if (error is FolderSizeException || missing != null) error.message else null
                    folderIssues = folderIssues.filterNot { it.path == path } +
                        FolderIssue(path, error is FolderConflict, reason, missing)
                    if (error is SecurityException) error(tr("Local copy kept. Select the same folder again in Sync."))
                    // The list of the sync panel has it already. The next save does not repeat it.
                    if (!known) throw error
                }
            }
        }
    }
    /** Hands the text of a note to another app. The open note goes with what is on the screen. */
    fun shareText(path: String = note.path) = task {
        val now = settled(path)
        val text = if (now == note.path) source else read(now).text
        check(text.length <= LONGEST_SHARE) { tr("This text is too long for other apps. Share the file instead.") }
        share(Entry(now).title, Intent(Intent.ACTION_SEND).setType("text/plain").putExtra(Intent.EXTRA_TEXT, text))
    }
    /** Hands the Markdown file to another app, which may read this single file and nothing else of the vault. */
    fun shareFile(target: String = note.path) = transition {
        val path = settled(target)
        val file = io { it.vault.resolve(path) }
        check(file.isFile) { tr("File not found.") }
        val uri = FileProvider.getUriForFile(app, app.packageName + ".attachments", file)
        val send = Intent(Intent.ACTION_SEND).setType("text/markdown").putExtra(Intent.EXTRA_STREAM, uri)
            .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
        send.clipData = ClipData.newRawUri(file.name, uri)
        share(Entry(path).title, send)
    }
    private fun share(title: String, send: Intent) {
        send.putExtra(Intent.EXTRA_SUBJECT, title)
        val opened = runCatching {
            app.startActivity(Intent.createChooser(send, title).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
        }
        if (opened.isFailure) problem = tr("No app can open this file type.")
        else if (panel == Panel.COMMANDS) closePanel()
    }
    var pdf by mutableStateOf<PdfFile?>(null)
    /** A note as PDF. The open note is taken with its unsaved text. */
    fun exportPdf(target: String = note.path) {
        if (makingPdf) return
        makingPdf = true
        task {
            try {
                forgetProblem()
                val path = settled(target)
                val text = source.takeIf { path == note.path }
                val font = preferences.font
                val code = preferences.codeFont
                pdf = io { db -> db.exportPdf(path, text, font, code, app.cacheDir) { preview(db.attachment(it), 2400) } }
            } catch (cancel: CancellationException) { throw cancel }
            catch (e: Exception) { if (failure.action == null) throw e else inform(e.forDisplay()) }
            finally { makingPdf = false }
        }
    }
    fun savePdf(made: PdfFile, uri: Uri) = task {
        withContext(Dispatchers.IO) {
            val output = app.contentResolver.openOutputStream(uri, "wt") ?: throw java.io.IOException(tr("Export incomplete. Check {0}.", made.name))
            output.use { to -> made.file.inputStream().use { it.copyTo(to) } }
        }
        pdf = null
        inform(tr("Exported to {0}", made.name))
    }
    /** The note is saved first. Then the files are copied beside the page, and people write and look around as before. */
    fun export(uri: Uri) = transition {
        if (exporting) return@transition
        forgetProblem()
        stopsExport = false
        exported = 0 to 0
        val from = vault
        task {
            try {
                coroutineScope { exportWaits = launch { syncing?.join() } }
                if (stopsExport) throw CancellationException()
                val name = withContext(Dispatchers.IO) {
                    folders.export(uri, from) { done, all ->
                        if (stopsExport) throw CancellationException()
                        exported = done to all
                    }
                }
                inform(tr("Exported to {0}", name))
            } catch (cancel: CancellationException) {
                if (stopsExport) inform(tr("Export stopped."))
                throw cancel
            } finally {
                exported = null
                if (syncAgain) { syncAgain = false; sync() }
            }
        }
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
        check(syncing?.isActive != true) { tr("Wait for sync to finish before disconnecting.") }
        BackgroundSync.awaitIdle(vaultName)
        val count = io { it.obj("status").getInt("pending") }
        if (count != expectedPending) {
            syncRevision++
            error(tr("The number of pending files changed. Check again."))
        }
        disconnect()
    }
    private suspend fun disconnect() {
        setBackground(false)
        val store = key
        val cloud = provider == "official"
        io { it.run("disconnect"); store.clear(); if (cloud) official.clearVault(it.name) }
        rememberProvider("", "")
        linkGeneration++
        syncGate = SyncGate.CHECKING
        linked = false
        forgetSync()
        connection = "On this device"
    }
    private fun rememberProvider(name: String, target: String) {
        provider = name
        destination = target
        prefs.edit().putString("provider." + vaultName, name).putString("target." + vaultName, target).apply()
    }
    private suspend fun setBackground(enabled: Boolean) {
        check(!enabled || canTransfer) { tr("Check the connection details.") }
        BackgroundSync.set(app, vault, enabled)
        backgroundSync = enabled
    }
    fun changeBackgroundSync(enabled: Boolean) = task {
        val selected = vault
        serial.withLock {
            if (vault === selected && backgroundSync != enabled) setBackground(enabled)
        }
    }
    private suspend fun reviewConnection(name: String, target: String) {
        setBackground(false)
        rememberProvider(name, target)
        linkGeneration++
        syncGate = SyncGate.REVIEW
        linked = true
        problem = ""
        connection = "Awaiting sync approval"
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
            preview.generation == linkGeneration) { tr("Check the connection details.") }
        io { it.run("approveSync", "token" to preview.token) }
        syncGate = SyncGate.READY
        problem = ""
        if (panel == Panel.SYNC_REVIEW) panel = Panel.SYNC
        sync()
    }
    fun deleteMissing(count: Int) = transition {
        check(linked && panel == Panel.SYNC)
        io { it.run("deleteMissing", "count" to count) }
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
        if (auth.earliestMillis > SystemClock.elapsedRealtime()) {
            problem = tr("Try again a few seconds after signing in.")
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
        check(provider.isNotBlank()) { tr("Check device registration.") }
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
            catch (_: Unauthorized) { if (selected === vault && canTransfer) connection = "Sign in again"; return }
            catch (_: Exception) {
                delay(backoff)
                backoff = minOf(60000, backoff * 2)
            }
        }
    }
    /** Most services do not tell when another device wrote something, and what could not be sent waits for the next attempt.
     *  So the vault syncs again from time to time while the app is in front. */
    suspend fun keepSyncing() {
        if (!canTransfer || provider.isEmpty()) return
        val selected = vault
        while (selected === vault && canTransfer && provider.isNotEmpty()) {
            val left = syncTrouble.pause - (SystemClock.elapsedRealtime() - syncedAt)
            val spares = app.sparesPower()
            if (left <= 0 && canSyncAlone && !spares) sync()
            // Another sync can end meanwhile, and fail.
            delay(if (spares) 30_000 else left.coerceIn(3_000, 30_000))
        }
    }
    private fun applySyncGate(gate: SyncGate): Boolean {
        syncGate = gate
        check(gate != SyncGate.CHECKING) { tr("Check the connection.") }
        if (gate == SyncGate.REVIEW) connection = "Awaiting sync approval"
        return canTransfer
    }
    private suspend fun reloadCurrent(resolving: Boolean = false) {
        val base = note
        val rev = revision
        // What another program did since may let the text into its file now.
        if (dirty && !resolving && unsaved?.first == base.path && base.version.isNotEmpty()) task { saveCaptured(rev) }
        if (dirty || edit.composing || base.version.isEmpty()) return
        val fresh = io { it.current(base.path) }
        fun unchanged() = note === base && edit.captured(rev) && !edit.composing && !dirty && (!busy || resolving)
        if (!unchanged()) return
        if (fresh == null) {
            // Without a decision that was made here, the note can have another name by now.
            if (!resolving) { lookAgain(base); return }
            val next = neighbour(base.path)
            if (!unchanged()) return
            closeDeleted(next, keepPanel = true)
            inform(tr("“{0}” was deleted.", Entry(base.path).title))
        } else if (fresh.version != base.version) {
            show(fresh, current, keepPanel = true)
        }
    }
    fun sync() {
        if (external) {
            if (!dirty && note.version.isNotEmpty()) reconcile(note.path)
            return
        }
        if (!linked) { task { reloadCurrent() }; return }
        if (syncGate == SyncGate.REVIEW) { syncRevision++; return }
        if (exporting || syncing?.isActive == true) { syncAgain = true; return }
        val selected = vault
        syncing = task {
            syncRunning = true
            try {
                if (BackgroundSync.awaitIdle(selected.name)) {
                    refreshLibrary(index = false)
                    reloadCurrent()
                }
                if (syncGate == SyncGate.CHECKING) {
                    if (!applySyncGate(io { SyncGate.from(it.obj("status")) })) return@task
                }
                connection = "Syncing"
                val state = authenticated { db, secret -> db.obj("sync", "credentials" to secret) }
                if (!applySyncGate(SyncGate.from(state))) return@task
                BackgroundSync.authenticated(app, selected.name)
                forgetSync()
                connection = when {
                    state.getInt("conflicts") > 0 || state.getInt("drafts") > 0 -> "Needs attention"
                    state.getInt("pending") > 0 -> "Waiting to send"
                    state.optInt("held") > 0 -> "Needs attention"
                    else -> "Synced"
                }
                if (state.optInt("received") > 0) refreshLibrary(index = false)
                reloadCurrent()
            } catch (e: Exception) {
                if (e is CancellationException || selected !== vault) throw e
                connection = when {
                    !canTransfer -> "Check connection"
                    e is TemporaryFailure -> "Waiting to send"
                    else -> "Needs attention"
                }
                syncFailure = e.forDisplay()
                syncTrouble.failed(passes = e is TemporaryFailure)
                // Every save tries again. The state beside the title says so, and the reason is in the
                // sync panel. Only what needs the person interrupts, and only once.
                if (e !is TemporaryFailure) tellSync(syncFailure)
            } finally {
                if (selected === vault && currentCoroutineContext().isActive) {
                    syncing = null
                    syncRunning = false
                    syncedAt = SystemClock.elapsedRealtime()
                    syncRevision++
                    if (syncAgain) { syncAgain = false; sync() }
                }
            }
        }
    }
    /** What the person typed under "Merge by hand". No way out of the panel throws it away. */
    internal var merges = Merges(File(""))
        private set
    private fun keepMerges() {
        val kept = merges
        if (!kept.changed) return
        val now = kept.take()
        viewModelScope.launch(Dispatchers.IO + NonCancellable) { mergesLock.withLock { runCatching { kept.write(now) } } }
    }
    private val mergesLock = Mutex()
    fun conflicts() = task {
        val kept = merges
        val (open, saved) = io { it.list("conflicts").objects() to mergesLock.withLock { kept.read() } }
        records = open
        kept.show(open.map { it.getString("id") to it.getString("path") }, saved)
        keepMerges()
        panel = Panel.CONFLICT
    }
    fun keepAllConflicts() = transition {
        val listed = records.any { it.optString("path") == note.path }
        val result = io { it.obj("keepAllConflicts") }
        merges.clear()
        keepMerges()
        panel = Panel.CLOSED
        if (listed) reloadCurrent(resolving = true)
        refreshLibrary(index = false)
        if (!result.isNull("note")) problem = result.getString("note")
        sync()
    }
    fun resolveConflict(id: String, choice: String, text: String) = transition {
        val path = records.firstOrNull { it.getString("id") == id }?.getString("path")
        io { it.run("resolveConflict", "id" to id, "choice" to choice, "text" to text) }
        merges.remove(id)
        keepMerges()
        panel = Panel.CLOSED
        if (path == note.path) reloadCurrent(resolving = true)
        refreshLibrary(index = false)
        sync()
    }

    // The first note can be shown at once, so everything above has to be there by now.
    init {
        BackgroundSync.register(this)
        start()
    }
}
