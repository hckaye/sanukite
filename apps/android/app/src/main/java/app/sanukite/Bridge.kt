package app.sanukite

import android.content.Context
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import android.util.Base64
import java.io.File
import java.io.InputStream
import java.security.KeyStore
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec
import org.json.JSONArray
import org.json.JSONObject
import uniffi.sanukite.call

data class Note(val path: String, val text: String, val version: String)
internal data class NoteOptions(val dailyFolder: String = "", val dailyTemplate: String = "",
                                val templateFolder: String = "", val dateFormat: String = "YYYY-MM-DD")
enum class BundledCommand(val id: String, private val label: String) {
    TASK_LIST("taskList", "Open tasks in selection"),
    MARKDOWN_LIST("markdownList", "Convert bullets to a Markdown list");
    val title get() = tr(label)
}

class CommandList(data: JSONObject) {
    val source = data.getString("source")
    class Item(val title: String, val description: String?)
    val items = data.getJSONArray("items").also {
        check(it.length() <= 100) { tr("Up to 100 items") }
    }.objects().map { Item(it.getString("title"), it.opt("description") as? String) }
}
/** A lost connection or a busy server. The next attempt can succeed without the user. */
class TemporaryFailure(message: String) : IllegalStateException(message)
class Unauthorized : Exception(tr("Check your credentials."))
data class Hit(val path: String, val snippet: String = "", val matchStart: Int = -1,
               val matchEnd: Int = -1, val matchText: String? = null,
               val lead: String = "", val name: String = "", val tail: String = "") {
    /** Search offsets describe the indexed UTF-8 file, not necessarily the text just opened. */
    fun selection(source: String): IntRange? {
        val expected = matchText?.takeIf { it.isNotEmpty() } ?: return null
        if (matchStart < 0 || matchEnd <= matchStart) return null
        val offsets = ByteOffsets(source)
        return try {
            val start = offsets[matchStart]
            val end = offsets[matchEnd]
            if (end - start == expected.length && source.startsWith(expected, start)) start until end else null
        } catch (_: IllegalArgumentException) { null }
    }
}
/** A link candidate ranked by the core. [insert] replaces the text typed after "[[". */
data class Candidate(val insert: String, val label: String, val detail: String)
/** An attachment the core located and checked inside the Vault. */
class Attachment(val path: String, val type: String, val size: Long, val file: File)
/**
 * An HTML page on display. The core holds a fixed copy of its files under [session], and every
 * display gets an origin of its own. [files] are the sources of the page as Vault paths.
 */
class HtmlPage(val vault: Bridge, val session: String, val entry: String, val start: String,
               val files: List<String>, val skipped: Int, val scripts: Boolean) {
    val host = ByteArray(12).also { java.security.SecureRandom().nextBytes(it) }
        .joinToString("") { "%02x".format(it) } + ".sanukite-app.invalid"
}
class PageAsset(val type: String, val bytes: ByteArray, val policy: String, val features: String)
class Proposal(data: JSONObject) {
    val id: String = data.getString("id")
    val path: String = data.getString("path")
    val source: String = data.getString("source")
    val before: String = data.getString("before")
    val after: String = data.getString("after")
}
/** The suggestion to show after some were decided: the one that is [open] while it waits, or the next one that does. */
internal fun nextToReview(ids: List<String>, done: Set<String>, open: String?): String? {
    if (open != null && open !in done) return open
    val at = ids.indexOf(open)
    return (ids.drop(at + 1) + ids.take(at + 1)).firstOrNull { it !in done } ?: open
}
data class Span(val kind: String, override val start: Int, override val end: Int) : MarkRange
/** A picture, a file or a note that stands in the text. From [name] to [nameEnd] is what a person reads where it cannot be
 *  shown. */
data class Embed(override val start: Int, override val end: Int, val name: Int, val nameEnd: Int) : MarkRange
data class NoteLink(val target: String, override val start: Int, override val end: Int) : MarkRange
internal data class NoteEmbed(val link: NoteLink, private val note: NoteText) {
    val path get() = note.path
    val text get() = note.text
    val truncated get() = note.truncated
    val excerpt get() = note.excerpt
}
/** [title] is what a link to the heading says, and [plain] what a person reads. */
data class Heading(val title: String, val plain: String, val start: Int, val level: Int = 1)
/** How many steps each heading stands below the highest one of the note. No line is moved in by more than three. */
internal fun List<Heading>.steps(): List<Int> {
    val top = minOfOrNull { it.level } ?: return emptyList()
    return map { (it.level - top).coerceAtMost(3) }
}
/** The heading of the part that a place of the text belongs to, or -1 before the first one. */
internal fun List<Heading>.around(place: Int) = indexOfLast { it.start <= place }
/** The same while the page is at its very top and ends at [end]: the first heading that can be seen, or the one that someone
 *  went to in a note that needs no more room, where the [caret] is then. */
internal fun List<Heading>.onFirstPage(end: Int, caret: Int): Int =
    indexOfFirst { it.start == caret && caret < end }.takeIf { it >= 0 } ?: if (isNotEmpty() && first().start < end) 0 else -1
/** The heading that was number [at] in an [earlier] outline: the same one of those with its title. */
internal fun List<Heading>.again(earlier: List<Heading>, at: Int): Heading? {
    val title = earlier.getOrNull(at)?.title ?: return null
    val same = filter { it.title == title }
    return same.getOrNull(earlier.take(at).count { it.title == title }) ?: same.lastOrNull() ?: getOrNull(at)
}
data class Structure(val spans: List<Span>, val links: List<String>, val outline: List<Heading>,
                     val targets: List<NoteLink> = emptyList(), val reading: List<Span> = emptyList(),
                     val tables: List<NoteTable> = emptyList(), val math: List<Formula> = emptyList(),
                     val web: List<NoteLink> = emptyList(), val drawn: List<Span> = emptyList(),
                     val drawable: List<LiveBlock> = emptyList(), val folds: List<Fold> = emptyList(),
                     /** The pictures and the notes of the reading view. */
                     val shown: List<LiveBlock> = emptyList()) {
    val styles = MarkIndex(spans)
    val live = MarkIndex(drawn)
    val blocks = MarkIndex(drawable)
    val read = MarkIndex(reading)
    val destinations = MarkIndex(targets)
    val addresses = MarkIndex(web)
    /** The signs of the callouts that fold. The kind is the key of the fold. */
    val signs = MarkIndex(folds.map { Span(it.key, it.sign, it.sign + 1) })
    /** What the Tab key reaches in the reading view: links, boxes of tasks and the titles of callouts that fold. */
    val stops by lazy {
        (targets + web).map { Span("link", it.start, it.end) } + spans.filter { it.kind == "task" }.map { Span("task", it.end - 3, it.end) } +
            folds.map { Span("fold", it.title, it.start - 1) }
    }
    /** The box of the task in a line, as [taskAt] gives it. */
    fun taskIn(text: CharSequence, start: Int, end: Int): Pair<Int, String>? {
        var box = -1
        styles.forEach(start, end) { if (box < 0 && it.kind == "task") box = it.end - 2 }
        return if (box < 0) null else taskAt(text, box)
    }
    /** Where the bullet or the box begins that a caret touches in live preview, or -1. */
    fun markerAt(caret: Int): Int {
        var marker = -1
        live.forEach((caret - 1).coerceAtLeast(0), caret + 1) {
            when (it.kind) {
                "bullet", "checked", "unchecked" -> marker = it.start
                "lead" -> marker = it.end
            }
        }
        return marker
    }
    /** Whether a place is in a table, or behind its last letter. */
    fun inTable(place: Int) = tables.any { place in it.start..it.end }
    /** Whether a place is in a block or a piece of code. The properties look like one, and links are links there. */
    fun inCode(text: CharSequence, place: Int) = styles.at(place) { it.kind == "code" && (it.start > 0 || text[0] != '-') } != null
    fun blockAt(start: Int) = if (start < 0) null else blocks.at(start) { it.start == start }
    /** Whether what is written at a place becomes a part of code, also at the end of a line of it. */
    fun takesCode(text: CharSequence, place: Int): Boolean {
        val first = text.lastIndexOf('\n', place - 1) + 1
        val last = text.indexOf('\n', place).let { if (it < 0) text.length else it }
        return styles.at(place) { it.kind == "code" && it.start < place && (it.start > 0 || text[0] != '-') } != null ||
            place > first && live.at(place - 1) { it.kind == "block" } != null || live.codeAround(text, first, last) != first..last
    }
    /** The blocks of the live preview that a selection reaches, whose source it opens. */
    fun touched(text: CharSequence, first: Int, last: Int): List<LiveBlock> {
        val found = mutableListOf<LiveBlock>()
        if (drawable.isEmpty()) return found
        val end = text.indexOf('\n', last).let { if (it < 0) text.length else it }
        blocks.forEach(text.lastIndexOf('\n', first - 1) + 1, end + 1) { if (it.opens(first, last)) found.add(it) }
        return found
    }
    fun taskAt(text: CharSequence, offset: Int): Pair<Int, String>? {
        val task = styles.at(offset) { it.kind == "task" } ?: return null
        val start = task.end - 3
        if (start < task.start || offset < start || task.end > text.length ||
            text[start] != '[' || text[start + 2] != ']') return null
        return when (text[start + 1]) {
            ' ' -> start + 1 to "x"
            'x', 'X' -> start + 1 to " "
            else -> null
        }
    }
}

/** What may leave the note for the browser or the mail program. The core offers nothing else either. */
fun webAddress(address: String) = address.substringBefore(':', "").lowercase() in setOf("http", "https", "mailto")

fun JSONObject.note() = Note(getString("path"), getString("text"), getString("version"))
/** The parts of a cell that have a look or a link of their own, and those between them. */
internal fun JSONObject.pieces(): List<CellPiece> = optJSONArray("pieces")?.objects().orEmpty().map {
    CellPiece(withoutFiles(it.getString("text")), it.getJSONArray("look").strings(), it.opt("target") as? String, it.opt("web") as? String)
}
fun JSONArray.objects() = List(length()) { getJSONObject(it) }
fun JSONArray.strings() = List(length()) { getString(it) }

// Android may expose the same private directory through /data/user/0 and /data/data.
// Resolve that prefix once. A link supplied *inside* the vault tree is still rejected.
internal fun vaultHome(context: Context) = File(context.filesDir.canonicalFile, "vaults")

/** The caller runs on a worker. No invitation, credential, or note leaves the bridge in logs. */
class Bridge(context: Context, val name: String, create: Boolean = true) {
    private val state = File(context.noBackupFilesDir, "core").apply { mkdirs() }
    val vault = vaultHome(context).let { home ->
        val directory = File(home, name)
        check(directory.parentFile == home && directory.canonicalFile == directory.absoluteFile)
        if (create) directory.mkdirs()
        check(directory.isDirectory)
        directory
    }

    private fun request(op: String, vararg input: Pair<String, Any>): JSONObject {
        val request = JSONObject().put("op", op).put("stateDir", state.path).put("root", vault.path)
            .put("language", Messages.language)
        input.forEach { (key, value) -> request.put(key, value) }
        return request
    }
    fun run(op: String, vararg input: Pair<String, Any>) = answer(request(op, *input).toString())
    private fun answer(request: String): Any {
        val res = JSONObject(call(request))
        if (res.optString("code") == "unauthorized") throw Unauthorized()
        if (res.optString("code") == "temporary") throw TemporaryFailure(res.optString("error"))
        check(res.optBoolean("ok")) { res.optString("error", tr("Couldn’t complete the operation.")) }
        return res.get("data")
    }
    fun obj(op: String, vararg input: Pair<String, Any>) = run(op, *input) as JSONObject
    fun list(op: String, vararg input: Pair<String, Any>) = run(op, *input) as JSONArray

    internal fun noteOptions(update: NoteOptions? = null): NoteOptions {
        val saved = if (update == null) obj("noteOptions") else obj("setNoteOptions",
            "dailyFolder" to update.dailyFolder, "dailyTemplate" to update.dailyTemplate,
            "templateFolder" to update.templateFolder, "dateFormat" to update.dateFormat)
        return NoteOptions(saved.getString("dailyFolder"), saved.getString("dailyTemplate"),
            saved.getString("templateFolder"), saved.getString("dateFormat"))
    }

    fun command(note: Note, command: BundledCommand, start: Int, end: Int): JSONObject {
        check(start in 0 until end && end <= note.text.length) { tr("Select some text.") }
        return obj("command", "path" to note.path, "version" to note.version, "command" to command.id,
            "start" to utf8Index(note.text, start), "end" to utf8Index(note.text, end))
    }

    fun searchPage(query: String, searchId: String, cursor: String = "", limit: Int = 50) =
        searchResults(obj("searchPage", "query" to query, "searchId" to searchId, "cursor" to cursor, "limit" to limit))

    internal fun mentions(path: String, searchId: String, cursor: String = "", limit: Int = 16) =
        searchResults(obj("mentions", "path" to path, "searchId" to searchId, "cursor" to cursor, "limit" to limit))

    internal fun linkedMentions(path: String, cursor: String = "", limit: Int = 30): LinkedMentions {
        val page = obj("linkedMentions", "path" to path, "cursor" to cursor, "limit" to limit)
        val items = page.getJSONArray("items").objects().map {
            LinkingSentence(hit(it), it.getString("lead"), it.getString("name"), it.getString("tail"))
        }
        return LinkedMentions(items, if (page.isNull("next")) null else page.getString("next"), page.getInt("notes"))
    }

    private fun hit(item: JSONObject) = Hit(item.getString("path"), item.optString("snippet"),
        item.optInt("matchStart", -1), item.optInt("matchEnd", -1), item.opt("matchText") as? String,
        item.optString("lead"), item.optString("name"), item.optString("tail"))

    private fun searchResults(response: JSONObject) = SearchResults(
        response.getJSONArray("items").objects().map(::hit),
        if (response.isNull("next")) null else response.getString("next"))

    /** The texts of at most eight embedded notes, by their target. */
    internal fun noteTexts(path: String, targets: List<String>): Map<String, NoteText> =
        list("noteEmbeds", "path" to path, "targets" to JSONArray(targets)).objects().associate {
            val note = NoteText(it.getString("path"), it.getString("text"), it.getBoolean("truncated"))
            // Without its looks, the text is still worth reading.
            note.excerpt = runCatching { excerpt(note.text, parse(note.text, note.path)) }.getOrNull()
            it.getString("target") to note
        }

    /** The tags that the one at the end of [line] can become, which is what stands before the caret. Unsaved [text] tells
     *  which tags the note itself has. */
    fun tagCandidates(line: String, path: String, text: String = ""): List<Candidate> =
        obj("tagCandidates", "line" to line, "path" to path, "text" to text).getJSONArray("tags").objects().map {
            val tag = it.getString("tag")
            Candidate(tag, "#$tag", it.getLong("count").toString())
        }
    /** Notes, aliases and headings for the text typed after "[[", as a row of a [table] can hold them. Unsaved [text]
     *  supplies own headings. */
    fun linkCandidates(query: String, path: String, text: String?, table: Boolean = false): List<Candidate> {
        val input = mutableListOf<Pair<String, Any>>("query" to query, "path" to path, "limit" to 8, "table" to table)
        if (text != null) input += "text" to text
        return list("linkCandidates", *input.toTypedArray()).objects().map {
            Candidate(it.getString("insert"), it.getString("label"), it.getString("detail"))
        }
    }

    /** Only a path returned here may be decoded or handed to another app. */
    fun attachment(target: String): Attachment {
        val found = obj("attachmentFile", "path" to target)
        return Attachment(found.getString("path"), found.getString("type"), found.getLong("size"),
            File(found.getString("file")))
    }
    fun sources() = list("sourceList").strings()
    /** What was copied from a page as Markdown, or null when its plain words say as much. */
    internal fun markdownOf(html: String) = obj("pasteMarkdown", "html" to html).opt("text") as? String
    /** Keeps a note without a name. The reply has no version until its first line names the file. */
    fun saveNew(path: String, text: String, finished: Boolean = true) =
        obj("saveNew", "path" to path, "text" to text, "finished" to finished).note()
    fun source(path: String) = obj("sourceRead", "path" to path).note()
    fun saveSource(file: Note, text: String) =
        obj("sourceSave", "path" to file.path, "version" to file.version, "text" to text).note()
    fun openPage(entry: String): HtmlPage {
        val opened = obj("appOpen", "path" to entry)
        val folder = entry.substringBeforeLast('/', "").let { if (it.isEmpty()) "" else "$it/" }
        val files = opened.getJSONArray("files").objects()
            .filter { it.getString("type") in SOURCE_TYPES }.map { folder + it.getString("path") }
        return HtmlPage(this, opened.getString("session"), entry, opened.getString("start"), files,
            opened.getJSONArray("missing").length() + opened.getJSONArray("blocked").length(),
            opened.getBoolean("scripts"))
    }
    /** The note as it is now, or null when its file is gone. */
    internal fun current(path: String): Note? {
        val found = try { run("readCurrent", "path" to path) }
            catch (error: Exception) { if (vault.resolve(path).exists()) throw error else JSONObject.NULL }
        return if (found === JSONObject.NULL) null else (found as JSONObject).note()
    }
    /** Where a note is: its own path when it is there, the one that another program moved it to, or null when it is gone.
     *  [last] is what was read of it, if anything was. The index also knows what it held since. */
    internal fun whereabouts(path: String, last: Note?): String? {
        if (vault.resolve(path).exists()) return path
        fun moved(vararg known: Pair<String, Any>) = runCatching { run("moved", "path" to path, *known) as? String }.getOrNull()
        return last?.let { moved("version" to it.version, "text" to it.text) } ?: moved("version" to "")
    }
    /** Writes a note again whose file is gone. The core has its last version, apart from a file that only other programs wrote. */
    internal fun bringBack(note: Note) {
        val kept = try { obj("missingNote", "path" to note.path).getString("version") } catch (_: Exception) { "" }
        if (kept == note.version) run("restoreMissing", "path" to note.path, "version" to note.version)
        else run("save", "path" to note.path, "version" to "", "text" to note.text)
    }
    /** Brings back what was just deleted. A file that is too large for the history has another version by then. */
    internal fun restoreGone(gone: Note) {
        val version = if (isAttachment(gone.path)) obj("missingNote", "path" to gone.path).getString("version") else gone.version
        run("restoreMissing", "path" to gone.path, "version" to version)
    }
    /** The version of an attachment, which the core asks for before it takes the file away. */
    internal fun attachmentVersion(path: String): String =
        obj("attachmentFile", "path" to "./$path", "version" to true).getString("version")
    /** Takes back a move from [to] to [from], together with the changes to [links]. A folder has no [version]. */
    internal fun undoMove(from: String, to: String, version: String?, links: List<String>): JSONObject {
        val what = if (version == null) "folder" to true else "version" to version
        return obj("undoMove", "path" to from, "to" to to, what, "links" to JSONArray(links))
    }
    /** False once a file of the page differs from the copy on display. */
    fun pageCurrent(page: HtmlPage) = obj("appStatus", "session" to page.session).getBoolean("current")
    /** One file of the copy on display, under the policy that runs no script. [path] is still escaped. */
    fun asset(page: HtmlPage, path: String): PageAsset {
        val found = obj("appAsset", "session" to page.session, "path" to path, "static" to true)
        return PageAsset(found.getString("type"), Base64.decode(found.getString("base64"), Base64.DEFAULT),
            found.getString("policy"), found.getString("features"))
    }
    /** Without a page, every copy of this Vault is dropped. */
    fun closePage(page: HtmlPage? = null) {
        if (page == null) run("appClose") else run("appClose", "session" to page.session)
    }
    fun proposals(applied: Boolean) =
        list(if (applied) "appliedProposals" else "proposals").objects().map(::Proposal)

    fun saveAttachment(path: String, version: String, input: InputStream,
                       length: Long, expected: String?, limit: Long = MAX_FOLDER_FILE) =
        stageAttachment(vault, input, length, expected, limit) { staged, hash ->
            val saved = obj("attachStaged", "path" to path, "version" to version,
                "staged" to staged, "expected" to hash)
            check(saved.getString("version") == hash && saved.getString("path") == path)
        }

    /** Keeps a new file and returns its path, with a number when the name is taken. */
    fun attach(path: String, input: InputStream, length: Long = -1): String {
        val head = request("attach", "path" to path, "number" to true).toString()
        return (answer(withBase64(head, "base64", input, length, MAX_PICKED_ATTACHMENT)) as JSONObject).getString("path")
    }

    /** Saves the [text] that someone made of [base], and tells whether it was joined with the change of another program or
     *  device. The core does that when both changed different lines. Otherwise the reason for the first failure stands. */
    internal fun save(base: Note, text: String): Pair<Note, Boolean> = try {
        obj("save", "path" to base.path, "version" to base.version, "text" to text).note() to false
    } catch (error: Exception) {
        try { obj("saveMerged", "path" to base.path, "version" to base.version, "base" to base.text, "text" to text).note() to true }
        catch (_: Exception) { throw error }
    }

    fun parse(text: String, path: String): Structure {
        val parsed = obj("parse", "text" to text, "path" to path)
        val offsets = ByteOffsets(text)
        val spans = parsed.getJSONArray("spans").objects().map { span ->
            Span(span.getString("kind"), offsets[span.getInt("start")], offsets[span.getInt("end")])
        }
        val links = parsed.getJSONArray("links").objects().map {
            NoteLink(it.getString("target"), offsets[it.getInt("start")], offsets[it.getInt("end")])
        }
        val web = parsed.getJSONArray("web").objects().map {
            NoteLink(it.getString("address"), offsets[it.getInt("start")], offsets[it.getInt("end")])
        }
        val headings = parsed.getJSONArray("headings").objects().map {
            Heading(it.getString("title"), it.getString("plain").ifEmpty { it.getString("title") }, offsets[it.getInt("start")],
                it.getInt("level"))
        }
        val hidden = parsed.getJSONArray("hidden").objects().map {
            Span("hidden", offsets[it.getInt("start")], offsets[it.getInt("end")])
        }
        val tables = parsed.getJSONArray("tables").objects().map { table ->
            val rows = table.getJSONArray("rows").let { all -> List(all.length()) { all.getJSONArray(it).objects() } }
            NoteTable(offsets[table.getInt("start")], offsets[table.getInt("end")], table.getJSONArray("align").strings(),
                rows.map { row -> row.map { TableCell(withoutFiles(it.getString("text")), it.pieces()) } },
                rows.map { row -> row.map { endOfCell(text, offsets[it.getInt("start")], offsets[it.getInt("end")]) } })
        }
        val math = parsed.getJSONArray("math").objects().map {
            Formula(offsets[it.getInt("start")], offsets[it.getInt("end")], it.getBoolean("display"),
                it.getBoolean("alone"), it.getInt("heading"), it.getString("tex"))
        }
        val letters = parsed.getJSONArray("entities").objects().map {
            letterMark(it.getString("text"), offsets[it.getInt("start")], offsets[it.getInt("end")])
        }
        val comments = parsed.getJSONArray("comments").objects().map {
            Span("comment", offsets[it.getInt("start")], offsets[it.getInt("end")])
        }
        val embeds = parsed.getJSONArray("embeds").objects().map {
            val name = it.getJSONObject("name")
            Embed(offsets[it.getInt("start")], offsets[it.getInt("end")], offsets[name.getInt("start")], offsets[name.getInt("end")])
        }
        val folds = foldsOf(text, parsed.getJSONArray("folds").objects().map {
            Triple(offsets[it.getInt("start")], offsets[it.getInt("end")], it.getBoolean("closed"))
        })
        val long = longLines(text)
        val drawnTables = tables.outside(long, whole = true)
        val drawnMath = math.outside(long, whole = true)
        return Structure(spans.filter { inlineStyle(it.kind) }, links.map { it.target }.distinct(), headings, links,
            (readingMarks(text, spans, hidden, links + web, drawnTables, embeds, comments) + letters).outside(long), drawnTables, drawnMath, web,
            (liveMarks(text, spans, hidden, links + web, embeds) + letters).outside(long),
            liveBlocks(text, drawnTables, drawnMath, links).outside(long), folds, readingBlocks(text, links, drawnTables))
    }
}

class PairKey(context: Context, private val name: String) {
    private val prefs = context.getSharedPreferences("pairs", Context.MODE_PRIVATE)
    private val alias = "app.sanukite.pair"
    private fun key(): SecretKey {
        val store = KeyStore.getInstance("AndroidKeyStore").apply { load(null) }
        val found = store.getKey(alias, null)
        if (found != null) return found as SecretKey
        val generator = KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, "AndroidKeyStore")
        generator.init(KeyGenParameterSpec.Builder(alias, KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT)
            .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
            .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
            .build())
        return generator.generateKey()
    }
    fun has() = prefs.contains(name)
    fun write(value: String) {
        val cipher = Cipher.getInstance("AES/GCM/NoPadding")
        cipher.init(Cipher.ENCRYPT_MODE, key())
        cipher.updateAAD(name.toByteArray())
        val encrypted = cipher.iv + cipher.doFinal(value.toByteArray())
        check(prefs.edit().putString(name, Base64.encodeToString(encrypted, Base64.NO_WRAP)).commit())
    }
    fun read(): String {
        val box = Base64.decode(checkNotNull(prefs.getString(name, null)), Base64.NO_WRAP)
        val cipher = Cipher.getInstance("AES/GCM/NoPadding")
        cipher.init(Cipher.DECRYPT_MODE, key(), GCMParameterSpec(128, box, 0, 12))
        cipher.updateAAD(name.toByteArray())
        return cipher.doFinal(box, 12, box.size - 12).decodeToString()
    }
    fun clear() { check(prefs.edit().remove(name).commit()) }
}
