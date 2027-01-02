package app.sanukite

import android.content.Context
import android.content.Intent
import android.net.Uri
import android.os.Build
import android.provider.DocumentsContract
import android.provider.DocumentsContract.Document
import androidx.documentfile.provider.DocumentFile
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.ensureActive
import java.io.File
import java.util.UUID

/** An app-private working copy keeps IME input and recovery available if SAF is offline.
 * Never use a content URI as a local path or infer deletions from missing entries. */
class Folders(private val context: Context) {
    private val resolver = context.contentResolver

    private fun selected(uri: Uri): DocumentFile {
        val folder = checkNotNull(DocumentFile.fromTreeUri(context, uri))
        check(folder.isDirectory && folder.canRead()) { tr("Reopen the folder.") }
        return folder
    }
    private val trees = context.getSharedPreferences("trees", Context.MODE_PRIVATE)
    fun last() = trees.getString("last", null)?.let { Uri.parse(it) }
    private fun baseline(name: String) = context.getSharedPreferences("versions-$name", Context.MODE_PRIVATE)
    fun linked(name: String) = trees.contains("folder/$name")
    /** Where the folder of a vault lies, as far as its provider says so. */
    fun place(name: String) = trees.getString("folder/$name", null)?.let { Uri.parse(it) }
        ?.let { folderPlace(it.authority, DocumentsContract.getTreeDocumentId(it)) }
    /** The vault that this folder is open as. */
    fun openedAs(uri: Uri) = trees.all.firstNotNullOfOrNull { (key, value) ->
        key.removePrefix("folder/").takeIf { key.startsWith("folder/") && value is String && sameFolder(Uri.parse(value), uri) }
    }
    private fun linkedTree(name: String): Uri {
        val tree = Uri.parse(checkNotNull(trees.getString("folder/$name", null)))
        if (resolver.persistedUriPermissions.none { it.uri == tree && it.isReadPermission && it.isWritePermission })
            throw SecurityException()
        return tree
    }
    /** Fails when the opened folder is not there, and with a [SecurityException] when this app may not open it any more. */
    fun reach(name: String) { selected(linkedTree(name)) }
    /** How the files of the folder looked when they were last read, by path. */
    private fun stamps(name: String) = context.getSharedPreferences("stamps-$name", Context.MODE_PRIVATE)
    fun detach(name: String) {
        check(trees.edit().remove("folder/$name").commit())
        baseline(name).edit().clear().apply()
        stamps(name).edit().clear().apply()
    }
    private fun flags(doc: DocumentFile): Int {
        val column = DocumentsContract.Document.COLUMN_FLAGS
        return checkNotNull(resolver.query(doc.uri, arrayOf(column), null, null, null)).use {
            check(it.moveToFirst()) { tr("Reconnect to the sync service.") }
            it.getInt(0)
        }
    }
    private fun requireWritable(tree: DocumentFile) {
        check(flags(tree) and Document.FLAG_DIR_SUPPORTS_CREATE != 0) {
            tr("Read-only folder. Import a copy instead.")
        }
    }
    private fun sameFolder(previous: Uri, uri: Uri) = previous.authority == uri.authority &&
        DocumentsContract.getTreeDocumentId(previous) == DocumentsContract.getTreeDocumentId(uri)
    private fun withinVault(previous: Uri, uri: Uri): Boolean {
        if (previous.authority != uri.authority) return false
        if (sameFolder(previous, uri)) return true
        val childId = DocumentsContract.getTreeDocumentId(uri)
        if (Build.VERSION.SDK_INT >= 29) {
            val parent = DocumentsContract.buildDocumentUriUsingTree(previous, DocumentsContract.getTreeDocumentId(previous))
            val child = DocumentsContract.buildDocumentUriUsingTree(uri, childId)
            return DocumentsContract.isChildDocument(resolver, parent, child)
        }
        // Android 9 has no public isChildDocument. SAF IDs are opaque, not file paths.
        return inventory(previous).any { it.directory && DocumentsContract.getDocumentId(it.uri) == childId }
    }
    private fun remember(uri: Uri, live: Boolean) {
        val write = if (live) Intent.FLAG_GRANT_WRITE_URI_PERMISSION else 0
        resolver.takePersistableUriPermission(uri, Intent.FLAG_GRANT_READ_URI_PERMISSION or write)
    }
    fun reconnect(name: String, uri: Uri) {
        val previous = Uri.parse(checkNotNull(trees.getString("folder/$name", null)))
        check(sameFolder(previous, uri)) {
            tr("Select the same folder. To open a different folder, go to Vaults.")
        }
        requireWritable(selected(uri))
        remember(uri, live = true)
        check(trees.edit().putString("folder/$name", uri.toString()).commit())
    }
    class Remote internal constructor(internal val uri: Uri, val path: String, internal val length: Long,
                                      internal val directory: Boolean, internal val stamp: String?)

    private fun children(folder: Uri, columns: Array<String>, visit: (android.database.Cursor) -> Unit) {
        val uri = DocumentsContract.buildChildDocumentsUriUsingTree(folder, DocumentsContract.getDocumentId(folder))
        checkNotNull(resolver.query(uri, columns, null, null, null)).use { cursor ->
            check(!cursor.extras.getBoolean(DocumentsContract.EXTRA_LOADING) &&
                !cursor.extras.containsKey(DocumentsContract.EXTRA_ERROR)) { tr("The destination is still loading. Try again later.") }
            while (cursor.moveToNext()) visit(cursor)
        }
    }
    private fun document(uri: Uri) = checkNotNull(DocumentFile.fromSingleUri(context, uri))
    private fun child(folder: Uri, name: String): Uri? {
        var found: Uri? = null
        children(folder, arrayOf(Document.COLUMN_DOCUMENT_ID, Document.COLUMN_DISPLAY_NAME)) { cursor ->
            val candidate = checkNotNull(cursor.getString(1))
            if (candidate.equals(name, ignoreCase = true)) {
                check(found == null && name == candidate) { tr("Multiple items have the same name.") }
                found = DocumentsContract.buildDocumentUriUsingTree(folder, cursor.getString(0))
            }
        }
        return found
    }

    // DocumentFile.listFiles followed by name, type and length makes multiple
    // provider calls per note. Read each directory in one query, rejecting partial results.
    /** What is in the folder [top] of a tree, which has this [path] there. [step] comes before every folder. */
    private fun inventory(tree: Uri, top: String = DocumentsContract.getTreeDocumentId(tree), path: String = "",
                          step: () -> Unit = {}): List<Remote> {
        val files = mutableListOf<Remote>()
        val seen = mutableSetOf<String>()
        val columns = arrayOf(Document.COLUMN_DOCUMENT_ID, Document.COLUMN_DISPLAY_NAME,
            Document.COLUMN_MIME_TYPE, Document.COLUMN_SIZE, Document.COLUMN_LAST_MODIFIED)
        fun visit(id: String, parent: String, depth: Int) {
            step()
            check(depth <= 64 && seen.add(id)) { tr("Check the folder structure.") }
            val directories = mutableListOf<Pair<String, String>>()
            val names = mutableSetOf<String>()
            children(DocumentsContract.buildDocumentUriUsingTree(tree, id), columns) { cursor ->
                val name = checkNotNull(cursor.getString(1))
                if (name.startsWith('.')) return@children
                check(name.isNotBlank() && name.none { it == '/' || it == '\\' || it == '\u0000' })
                check(names.add(name.lowercase())) { tr("Multiple files have the same name.") }
                val child = checkNotNull(cursor.getString(0))
                val directory = checkNotNull(cursor.getString(2)) == Document.MIME_TYPE_DIR
                val path = parent + name
                val length = if (cursor.isNull(3)) -1 else cursor.getLong(3)
                files += Remote(DocumentsContract.buildDocumentUriUsingTree(tree, child), path, length, directory,
                    folderStamp(length, if (cursor.isNull(4)) 0 else cursor.getLong(4)))
                if (directory) directories += child to "$path/"
            }
            for ((child, path) in directories) visit(child, path, depth + 1)
        }
        visit(top, if (path.isEmpty()) "" else "$path/", 0)
        return files
    }
    /** The names of opened folders by vault. A folder may use characters that a vault may not. */
    fun titles(): Map<String, String> = trees.all.mapNotNull { (key, value) ->
        if (key.startsWith("title/") && value is String) key.removePrefix("title/") to value else null
    }.toMap()
    private fun vaultNames() = vaultHome(context).list()?.filter { !it.startsWith('.') }.orEmpty()
    /** Give the folders opened by an earlier release their own names. The vaults stay where they are. */
    fun nameEarlierFolders(): Map<String, String> {
        val known = titles().toMutableMap()
        for (name in vaultNames()) {
            if (name in known || !codedVault(name) || !linked(name)) continue
            // Without the permission or the provider, the code stays until a later start.
            val folder = runCatching { selected(linkedTree(name)).name }.getOrNull() ?: continue
            val title = folderTitle(folder, vaultNames() + known.values)
            if (trees.edit().putString("title/$name", title).commit()) known[name] = title
        }
        return known
    }
    /** [step] hears how many files are copied, and of how many. It can end it by throwing, and then nothing is left of it. */
    fun copyIn(uri: Uri, live: Boolean, step: (Int, Int) -> Unit): Pair<Bridge, String> {
        val tree = selected(uri)
        if (live) requireWritable(tree)
        val parent = vaultHome(context)
        val vaults = vaultNames()
        val title = folderTitle(tree.name, vaults + titles().values)
        val name = folderVault(title, vaults)
        val target = File(parent, name)
        check(target.parentFile == parent && !linked(name))
        val files = inventory(uri) { step(0, 0) }
        val all = files.count { !it.directory }
        var done = 0
        importVault(target) { stage ->
            val versions = if (live) baseline(name).edit().clear() else null
            val seen = if (live) stamps(name).edit().clear() else null
            for (file in files) {
                step(done, all)
                val dest = File(stage, file.path)
                check(dest.canonicalFile == dest.absoluteFile && !dest.exists())
                if (file.directory) {
                    check(dest.mkdir())
                } else {
                    val hex = verifiedCopy(file.length,
                        { checkNotNull(resolver.openInputStream(file.uri)).watched { step(done, all) } },
                        dest::outputStream, dest::inputStream)
                    versions?.putString(file.path, "$hex|$hex")
                    seen?.putString(file.path, file.stamp)
                    done++
                }
            }
            remember(uri, live)
            val prefs = trees.edit().putString("last", uri.toString()).putString("title/$name", title)
            if (versions != null) {
                check(versions.commit())
                seen?.apply()
                prefs.putString("folder/$name", uri.toString())
            }
            check(prefs.commit())
        }
        val bridge = Bridge(context, name)
        return bridge to bridge.list("list").optString(0, "")
    }

    // What is over the limit is not taken over, but it can be written, get another name and go. Then it is read as well.
    private fun digest(doc: DocumentFile, limit: Long = MAX_FOLDER_FILE): String {
        check(doc.isFile)
        return digest(doc.uri, doc.length().takeIf { it > 0 } ?: -1, limit)
    }
    private fun digest(uri: Uri, length: Long, limit: Long = MAX_FOLDER_FILE) =
        checkNotNull(resolver.openInputStream(uri)).use { transferDigest(it, length, limit = limit) }
    private fun digest(file: File, limit: Long = MAX_FOLDER_FILE): String {
        check(file.isFile)
        return file.inputStream().use { transferDigest(it, file.length(), limit = limit) }
    }
    private fun readMarkdown(uri: Uri, length: Long, expected: String): String {
        if (length > MAX_FOLDER_FILE) throw FolderSizeException(MAX_FOLDER_FILE)
        val bytes: ByteArray
        val hash: String
        if (length >= 0) {
            bytes = ByteArray(length.toInt())
            java.io.DataInputStream(checkNotNull(resolver.openInputStream(uri))).use {
                it.readFully(bytes)
                check(it.read() == -1) { tr("Destination changed while reading.") }
            }
            hash = transferDigest(bytes.inputStream(), length)
        } else {
            val out = java.io.ByteArrayOutputStream()
            hash = checkNotNull(resolver.openInputStream(uri)).use { transferDigest(it, length, out) }
            bytes = out.toByteArray()
        }
        check(hash == expected) { tr("Destination changed while reading.") }
        return bytes.decodeToString(throwOnInvalidSequence = true)
            .removePrefix("\uFEFF").replace("\r\n", "\n").replace('\r', '\n')
    }
    private fun remember(bridge: Bridge, path: String, local: String, remote: String) {
        check(baseline(bridge.name).edit().putString(path, "$local|$remote").commit())
    }
    private fun pull(bridge: Bridge, path: String, version: String, uri: Uri, length: Long, remoteHash: String) {
        val localHash = if (path.endsWith(".md", true)) {
            val text = readMarkdown(uri, length, remoteHash)
            bridge.obj("save", "path" to path, "text" to text, "version" to version).getString("version")
        } else checkNotNull(resolver.openInputStream(uri)).use {
            bridge.saveAttachment(path, version, it, length, remoteHash)
        }
        remember(bridge, path, localHash, remoteHash)
    }

    private fun local(bridge: Bridge, path: String): File {
        val file = File(bridge.vault, path)
        check(file.canonicalFile == file.absoluteFile && file.toPath().startsWith(bridge.vault.toPath()))
        return file
    }
    /** What looks new or changed in the folder. Every folder in it is asked once, and no file is read. */
    fun outside(bridge: Bridge): List<Remote> {
        val tree = linkedTree(bridge.name)
        selected(tree)
        val types = bridge.list("attachmentTypes").strings().toSet()
        val versions = baseline(bridge.name)
        val seen = stamps(bridge.name)
        val found = inventory(tree).filter { !it.directory && managedPath(it.path, types) &&
            worthReading(versions.contains(it.path), seen.getString(it.path, null), it.stamp) }
        if (found.all { versions.contains(it.path) }) return found
        // A name that differs from one here only by case waits for the full comparison, which says so.
        val names = bridge.list("list", "includeAttachments" to true).strings().associateBy { it.lowercase() }
        return found.filter { (names[it.path.lowercase()] ?: it.path) == it.path }
    }
    /** Takes over a file that another program added or changed. One that is missing on either side stays as it is. */
    suspend fun take(bridge: Bridge, file: Remote, skip: suspend (String) -> Boolean): FolderChange {
        linkedTree(bridge.name)
        val path = file.path
        val here = local(bridge, path).let { if (it.exists()) digest(it) else null }
        val there = digest(file.uri, file.length)
        val last = baseline(bridge.name).getString(path, null)
        val change = folderChange(last, here, there)
        when (change) {
            FolderChange.CONFLICT -> return change
            FolderChange.PULL -> {
                if (path.endsWith(".md", true) && skip(path)) return FolderChange.SAME
                pull(bridge, path, here.orEmpty(), file.uri, file.length, there)
            }
            FolderChange.SAME -> if (here == there && last != "$here|$there") remember(bridge, path, there, there)
            FolderChange.PUSH, FolderChange.MISSING -> Unit
        }
        stamps(bridge.name).edit().putString(path, file.stamp).apply()
        return change
    }

    /** A user-initiated scan. Missing entries are never interpreted as deletions. */
    suspend fun scan(bridge: Bridge, skip: suspend (String) -> Boolean): List<FolderIssue> {
        val tree = linkedTree(bridge.name)
        selected(tree)
        val types = bridge.list("attachmentTypes").strings().toSet()
        val job = currentCoroutineContext()
        val remote = inventory(tree) { job.ensureActive() }.filter { !it.directory && managedPath(it.path, types) }.associateBy { it.path }
        val paths = bridge.list("list", "includeAttachments" to true).strings().toMutableSet()
        paths += remote.keys
        check(paths.map { it.lowercase() }.toSet().size == paths.size) { tr("File names differ only by case.") }
        val versions = baseline(bridge.name)
        val seen = stamps(bridge.name).edit()
        val issues = mutableListOf<FolderIssue>()
        for (path in paths) {
            currentCoroutineContext().ensureActive()
            try {
                val entry = remote[path]
                // One that is only here goes there whatever its size.
                val limit = if (entry == null) Long.MAX_VALUE else MAX_FOLDER_FILE
                val here = local(bridge, path).let { if (it.exists()) digest(it, limit) else null }
                val there = entry?.let { digest(it.uri, it.length) }
                val last = versions.getString(path, null)
                val change = folderChange(last, here, there)
                when {
                    change == FolderChange.SAME -> {
                        if (here == there && last != "$here|$there") remember(bridge, path, checkNotNull(here), checkNotNull(there))
                        seen.putString(path, entry?.stamp)
                    }
                    change == FolderChange.CONFLICT -> issues += FolderIssue(path, true)
                    change == FolderChange.MISSING -> {
                        val missing = (here ?: there)?.let { MissingCopy(there == null, it) }
                        issues += FolderIssue(path, false, tr("Previous file missing. Check both locations."), missing)
                    }
                    path.endsWith(".md", true) && skip(path) -> issues += FolderIssue(path, false)
                    change == FolderChange.PULL -> {
                        checkNotNull(entry)
                        pull(bridge, path, here.orEmpty(), entry.uri, entry.length, checkNotNull(there))
                        seen.putString(path, entry.stamp)
                    }
                    else -> reconcile(bridge, path, skip = skip)
                }
            } catch (cancel: kotlinx.coroutines.CancellationException) { throw cancel }
            catch (denied: SecurityException) { throw denied }
            catch (error: FolderSizeException) { issues += FolderIssue(path, false, error.message) }
            catch (_: FolderConflict) { issues += FolderIssue(path, true) }
            catch (_: Exception) { issues += FolderIssue(path, false) }
        }
        seen.apply()
        return issues
    }

    /** Compare both sides with the last successfully verified versions. The caller
     * serializes these operations. Rust remains the only writer of local notes. */
    suspend fun reconcile(bridge: Bridge, path: String, keepBoth: Boolean = false, restore: MissingCopy? = null,
                          skip: suspend (String) -> Boolean = { false }): String? {
        val tree = linkedTree(bridge.name)
        val original = File(bridge.vault, path)
        check(original.canonicalFile == original.absoluteFile && original.toPath().startsWith(bridge.vault.toPath()))
        val localHash = if (original.exists()) digest(original, Long.MAX_VALUE) else null
        val versions = baseline(bridge.name)
        val last = versions.getString(path, null)
        val name = path.substringAfterLast('/')
        val createParents = localHash != null && if (restore == null) last == null && !keepBoth
            else last != null && restore.external && localHash == restore.version
        var folder = selected(tree).uri
        for (part in path.split('/').dropLast(1)) {
            check(part.isNotEmpty() && !part.startsWith('.'))
            val found = child(folder, part)
            folder = found ?: if (createParents) checkNotNull(DocumentsContract.createDocument(resolver, folder, Document.MIME_TYPE_DIR, part))
                else if (last != null && localHash != null && restore == null) throw MissingOriginal(MissingCopy(true, localHash))
                else error(tr("Destination folder not found."))
            check(document(folder).let { it.isDirectory && it.name == part })
        }
        val existing = child(folder, name)?.let(::document)
        val remoteHash = existing?.let { digest(it, Long.MAX_VALUE) }
        val change = folderChange(last, localHash, remoteHash, restore)
        fun receive() {
            checkNotNull(existing)
            pull(bridge, path, localHash.orEmpty(), existing.uri, existing.length().takeIf { it > 0 } ?: -1,
                checkNotNull(remoteHash))
        }
        if (keepBoth) {
            check(change == FolderChange.CONFLICT && localHash != null) { tr("Files changed. Compare again.") }
            val copy = conflictCopyName(path)
            if (path.endsWith(".md", true)) {
                val current = bridge.obj("read", "path" to path).note()
                check(current.version == localHash) { tr("Edits in progress. Compare again when finished.") }
                bridge.obj("save", "path" to copy, "version" to "", "text" to current.text)
            } else original.inputStream().use {
                bridge.saveAttachment(copy, "", it, original.length(), localHash)
            }
            try { receive() }
            catch (error: Exception) {
                throw IllegalStateException(tr("Local copy saved as {0}. Compare the external file again.", noteName(copy)), error)
            }
            return copy
        }
        when (change) {
            FolderChange.SAME -> if (localHash != null && localHash == remoteHash && last != "$localHash|$localHash")
                remember(bridge, path, localHash, localHash)
            FolderChange.MISSING -> {
                if (localHash != null) throw MissingOriginal(MissingCopy(true, localHash))
                if (remoteHash != null) throw MissingOriginal(MissingCopy(false, remoteHash))
                error(tr("Previous file missing. Check both locations."))
            }
            FolderChange.PULL -> {
                check(!skip(path)) { tr("Import paused while editing.") }
                receive()
            }
            FolderChange.PUSH -> {
                checkNotNull(localHash)
                publish(folder, existing, name, original, localHash, remoteHash)
                remember(bridge, path, localHash, localHash)
            }
            FolderChange.CONFLICT -> throw FolderConflict()
        }
        return null
    }

    /** The documents of an opened folder. A provider that fails at something does not allow it. */
    private val shelf = object : Shelf<Uri> {
        private val columns = arrayOf(Document.COLUMN_DOCUMENT_ID, Document.COLUMN_DISPLAY_NAME, Document.COLUMN_MIME_TYPE,
            Document.COLUMN_FLAGS)
        private fun doc(id: Uri, row: android.database.Cursor): Doc<Uri> {
            val folder = row.getString(2) == Document.MIME_TYPE_DIR
            val flags = row.getInt(3)
            fun has(flag: Int) = flags and flag != 0
            return Doc(id, checkNotNull(row.getString(1)), folder, buildSet {
                if (has(Document.FLAG_SUPPORTS_RENAME)) add(Deed.RENAME)
                if (has(Document.FLAG_SUPPORTS_MOVE)) add(Deed.MOVE)
                if (has(Document.FLAG_SUPPORTS_DELETE)) add(Deed.DELETE)
                if (folder && has(Document.FLAG_DIR_SUPPORTS_CREATE)) add(Deed.CREATE)
            })
        }
        private fun <T> attempt(work: () -> T): T? = try { work() }
            catch (denied: SecurityException) { throw denied }
            catch (_: Exception) { null }
        override fun look(id: Uri) = checkNotNull(resolver.query(id, columns, null, null, null)).use {
            check(it.moveToFirst()) { tr("Reconnect to the sync service.") }
            doc(id, it)
        }
        override fun inside(folder: Uri) = buildList {
            children(folder, columns) { add(doc(DocumentsContract.buildDocumentUriUsingTree(folder, it.getString(0)), it)) }
        }
        override fun rename(id: Uri, name: String) = attempt { DocumentsContract.renameDocument(resolver, id, name) }
        override fun move(id: Uri, from: Uri, to: Uri) = attempt { DocumentsContract.moveDocument(resolver, id, from, to) }
        override fun create(folder: Uri, name: String) =
            attempt { DocumentsContract.createDocument(resolver, folder, Document.MIME_TYPE_DIR, name) }
        override fun copy(id: Uri, to: Uri, name: String): Pair<Uri, String> {
            val temp = ".sanukite-" + UUID.randomUUID() + ".new"
            var made = attempt { DocumentsContract.createDocument(resolver, to, "application/octet-stream", temp) } ?: throw FolderRefused()
            try {
                val hash = verifiedCopy(-1, { checkNotNull(resolver.openInputStream(id)) },
                    { checkNotNull(resolver.openOutputStream(made, "w")) }, { checkNotNull(resolver.openInputStream(made)) })
                made = rename(made, name) ?: throw FolderRefused()
                if (look(made).name != name) throw FolderRefused()
                return made to hash
            } catch (error: Exception) {
                attempt { DocumentsContract.deleteDocument(resolver, made) }
                throw error
            }
        }
        override fun digest(id: Uri) =
            checkNotNull(resolver.openInputStream(id)).use { transferDigest(it, -1, limit = Long.MAX_VALUE) }
        override fun delete(id: Uri) = attempt { DocumentsContract.deleteDocument(resolver, id) } == true
    }
    private fun top(bridge: Bridge) = selected(linkedTree(bridge.name)).uri
    /** Makes a file the same on both sides before it gets another name or goes. One that is [leaving] can be gone from the
     *  opened folder already. */
    suspend fun settle(bridge: Bridge, path: String, leaving: Boolean = false) {
        try { reconcile(bridge, path) }
        catch (missing: MissingOriginal) { if (!leaving || !missing.copy.external) throw missing }
    }
    /** The same for every file of a folder that this app compares. It returns their paths, without those of a folder that is
     *  [leaving] and that are too large to be taken over. [step] hears how many are done, and of how many, and ends it by
     *  throwing. */
    suspend fun settleAll(bridge: Bridge, path: String, leaving: Boolean = false, step: (Int, Int) -> Unit): Set<String> {
        val paths = bridge.list("list", "includeAttachments" to true).strings().filter { it.startsWith("$path/") }
        // The way to a single file asks every folder on it. One look finds all of them.
        val tree = linkedTree(bridge.name)
        val top = shelf.find(selected(tree).uri, path)
        val there = if (top == null) emptyMap() else
            inventory(tree, DocumentsContract.getDocumentId(top), path) { step(0, paths.size) }.filter { !it.directory }.associateBy { it.path }
        val versions = baseline(bridge.name)
        val settled = HashSet(paths)
        for ((at, file) in paths.withIndex()) {
            currentCoroutineContext().ensureActive()
            step(at, paths.size)
            val here = digest(local(bridge, file), Long.MAX_VALUE)
            val outside = there[file]?.let { entry -> digest(entry.uri, entry.length.takeIf { it > 0 } ?: -1, Long.MAX_VALUE) }
            val last = versions.getString(file, null)
            if (here != outside) {
                if (folderChange(last, here, outside) == FolderChange.SAME) continue
                try { settle(bridge, file, leaving) }
                catch (large: FolderSizeException) { if (leaving) settled -= file else throw large }
            }
            else if (last != "$here|$here") remember(bridge, file, here, here)
        }
        step(paths.size, paths.size)
        return settled
    }
    /** Gives a file or a folder another path in the opened folder, and then does the same [here]. */
    fun <T> move(bridge: Bridge, from: String, to: String, folder: Boolean, here: () -> T): T {
        if (to.startsWith("$from/")) throw FolderRefused()
        val top = top(bridge)
        val (parent, name) = Entry(from).let { it.parent to it.name }
        val (next, title) = Entry(to).let { it.parent to it.name }
        // An empty folder can be on this device alone.
        val document = shelf.find(top, from) ?: return here()
        val old = checkNotNull(shelf.find(top, parent))
        val moved = shelf.relocate(document, old, shelf.folderAt(top, next), title)
        val result = try { here() } catch (error: Exception) {
            runCatching { shelf.relocate(moved, checkNotNull(shelf.find(top, next)), old, name) }
            throw error
        }
        for (known in listOf(baseline(bridge.name), stamps(bridge.name))) {
            val changes = known.edit()
            for ((path, value) in known.all) {
                val now = movedPath(path, from, to, folder)
                if (now != path && value is String) changes.remove(path).putString(now, value)
            }
            check(changes.commit())
        }
        return result
    }
    /** Deletes a file [here], where its last version stays in the history, and then in the opened folder. When that does not
     *  work, it comes [back]. */
    fun delete(bridge: Bridge, path: String, here: () -> Unit, back: () -> Unit) {
        val document = shelf.find(top(bridge), path)
        if (document == null) here()
        else {
            if (Deed.DELETE !in shelf.look(document).allows) throw FolderRefused()
            val known = baseline(bridge.name).getString(path, null)?.substringAfter('|')
            check(shelf.digest(document) == known) { tr("Files changed. Compare again.") }
            here()
            try {
                check(shelf.digest(document) == known) { tr("Files changed. Compare again.") }
                if (!shelf.delete(document)) throw FolderRefused()
            } catch (error: Exception) { back(); throw error }
        }
        // Without these, the file is a new one when it comes back.
        check(baseline(bridge.name).edit().remove(path).commit())
        stamps(bridge.name).edit().remove(path).apply()
    }
    fun createFolder(bridge: Bridge, path: String, here: () -> Unit) {
        val top = top(bridge)
        val before = shelf.find(top, path)
        val made = shelf.folderAt(top, path)
        try { here() } catch (error: Exception) {
            if (before == null) runCatching { if (shelf.inside(made).isEmpty()) shelf.delete(made) }
            throw error
        }
    }
    /** What is in a folder of the opened folder, also what this app does not show, or null when it is not there. */
    internal fun contents(bridge: Bridge, path: String): FolderContents? {
        val folder = shelf.find(top(bridge), path) ?: return null
        val seen = shelf.below(folder).filterNot { (name, _) -> name.split('/').any { it.startsWith('.') } }
        val (inner, files) = seen.partition { it.second.folder }
        val notes = files.count { it.first.endsWith(".md", ignoreCase = true) }
        return FolderContents(notes, files.size - notes, inner.size)
    }
    /** Deletes a folder [here], where all of it can come [back], and then in the opened folder. A provider deletes what is in a
     *  folder with it, so first everything that only the opened folder has comes here, also files that this app does not show.
     *  After a break in the middle, what is left there is still a file of that folder. */
    suspend fun <T> deleteFolder(bridge: Bridge, path: String, step: (Int, Int) -> Unit, here: () -> T, back: (T) -> Unit): T {
        val folder = shelf.find(top(bridge), path) ?: return here()
        val settled = settleAll(bridge, path, leaving = true, step)
        val inside = shelf.below(folder)
        if ((inside.map { it.second } + shelf.look(folder)).any { Deed.DELETE !in it.allows }) throw FolderRefused()
        val versions = baseline(bridge.name)
        val digests = HashMap<String, String>()
        for ((at, entry) in inside.withIndex()) {
            currentCoroutineContext().ensureActive()
            step(at, inside.size)
            val (name, doc) = entry
            val whole = "$path/$name"
            if (doc.folder) local(bridge, whole).mkdirs()
            else digests[name] = versions.getString(whole, null)?.takeIf { whole in settled }?.substringAfter('|') ?: bring(bridge, whole, doc.id)
        }
        val result = here()
        try { shelf.removeTree(folder, digests) } catch (error: Exception) { back(result); throw error }
        // Without these, the files are new ones when they come back, and so is one that had to stay there.
        for (known in listOf(baseline(bridge.name), stamps(bridge.name))) {
            val changes = known.edit()
            known.all.keys.filter { it.startsWith("$path/") }.forEach(changes::remove)
            check(changes.commit())
        }
        return result
    }
    /** Copies a file of the opened folder here and returns its digest. One that says something else here keeps another name. */
    private fun bring(bridge: Bridge, path: String, id: Uri): String {
        val place = local(bridge, path)
        if (place.exists()) {
            val there = shelf.digest(id)
            if (digest(place, Long.MAX_VALUE) == there) return there
            check(place.renameTo(local(bridge, conflictCopyName(path)))) { tr("Couldn’t read the file.") }
        }
        val parent = checkNotNull(place.parentFile)
        parent.mkdirs()
        val staged = File(parent, ".sanukite-" + UUID.randomUUID() + ".new")
        try {
            val hash = verifiedCopy(-1, { checkNotNull(resolver.openInputStream(id)) }, staged::outputStream, staged::inputStream)
            check(!place.exists() && staged.renameTo(place)) { tr("Couldn’t read the file.") }
            return hash
        } finally { staged.delete() }
    }
    /** Puts a folder that came back here into the opened folder, with everything in it. A file that is there by now stays. */
    suspend fun give(bridge: Bridge, path: String, step: (Int, Int) -> Unit) {
        val top = top(bridge)
        val files = local(bridge, path).walkTopDown().toList()
        val all = files.count { it.isFile }
        var done = 0
        var failed: Exception? = null
        val places = HashMap<String, Uri>()
        fun place(folder: String) = places.getOrPut(folder) { shelf.folderAt(top, folder) }
        for (file in files) {
            currentCoroutineContext().ensureActive()
            val at = file.relativeTo(bridge.vault).invariantSeparatorsPath
            if (file.isDirectory) { place(at); continue }
            step(done++, all)
            try {
                val folder = place(at.substringBeforeLast('/', ""))
                val there = child(folder, file.name)
                val here = digest(file, Long.MAX_VALUE)
                if (there == null) publish(folder, null, file.name, file, here, null)
                else if (shelf.digest(there) != here) continue
                remember(bridge, at, here, here)
            } catch (error: Exception) {
                if (error is CancellationException || error is SecurityException) throw error
                // One that cannot go there does not hold back the others.
                if (failed == null) failed = error
            }
        }
        failed?.let { throw it }
    }

    private fun publish(folder: Uri, old: DocumentFile?, name: String,
                        source: File, expected: String, previous: String?) {
        val rename = DocumentsContract.Document.FLAG_SUPPORTS_RENAME
        val warning = tr("This location doesn’t support safe replacement. Use a local copy.")
        check(old == null || flags(old) and rename != 0) { warning }
        val temp = ".sanukite-" + UUID.randomUUID().toString()
        var staged = document(checkNotNull(DocumentsContract.createDocument(resolver, folder, "application/octet-stream", "$temp.new")))
        var committed = false
        var backup: DocumentFile? = null
        try {
            check(staged.name == "$temp.new" && flags(staged) and rename != 0) { warning }
            checkNotNull(resolver.openOutputStream(staged.uri, "w")).use { output ->
                val sent = source.inputStream().use { transferDigest(it, source.length(), output, Long.MAX_VALUE) }
                check(sent == expected) { tr("Local file changed during upload.") }
            }
            check(shelf.digest(staged.uri) == expected)
            if (old != null) {
                check(shelf.digest(old.uri) == previous) { tr("Destination changed.") }
                backup = document(checkNotNull(DocumentsContract.renameDocument(resolver, old.uri, "$temp.old")) { warning })
                check(backup.name == "$temp.old" && shelf.digest(backup.uri) == previous) { tr("Destination changed.") }
            }
            check(child(folder, name) == null)
            staged = document(checkNotNull(DocumentsContract.renameDocument(resolver, staged.uri, name)) { warning })
            committed = true
            check(staged.name == name && shelf.digest(staged.uri) == expected) { tr("Check the saved file.") }
            if (backup != null && shelf.digest(backup.uri) == previous) {
                // Only remove our verified backup after the new file was read back.
                if (backup.delete()) backup = null
            }
        } finally {
            if (!committed && staged.name == "$temp.new") staged.delete()
            if (backup != null && child(folder, name) == null) DocumentsContract.renameDocument(resolver, backup.uri, name)
        }
    }

    /** Copies all files into a new folder and returns its name. Writing can go on meanwhile, as a save puts a whole new file in the
     *  place of the old one. [step] hears how many are done, and of how many. When it throws, the new folder goes again. */
    fun export(uri: Uri, bridge: Bridge, step: (Int, Int) -> Unit): String {
        val tree = selected(uri)
        check(tree.canWrite() && flags(tree) and Document.FLAG_DIR_SUPPORTS_CREATE != 0) { tr("No write permission.") }
        trees.getString("folder/" + bridge.name, null)?.let {
            check(!withinVault(Uri.parse(it), uri)) { tr("Choose a folder outside this vault.") }
        }
        val name = "Sanukite-" + UUID.randomUUID().toString().take(8)
        fun directory(parent: DocumentFile, child: String): DocumentFile {
            val created = checkNotNull(parent.createDirectory(child))
            check(created.name == child) { tr("The destination changed the file name or contents.") }
            return created
        }
        val folder = directory(tree, name)
        val places = hashMapOf("" to folder)
        fun above(path: String) = places.getValue(path.substringBeforeLast('/', ""))
        var count = 0 to 0
        try {
            eachFile(bridge.vault, { done, all -> count = done to all; step(done, all) },
                { path -> places[path] = directory(above(path), path.substringAfterLast('/')) }) { file, path ->
                // The file is open before it has a place there. It can be gone by now.
                var target: Uri? = null
                verifiedCopy(-1, { file.inputStream().watched { step(count.first, count.second) } }, {
                    val made = checkNotNull(above(path).createFile("application/octet-stream", file.name))
                    check(made.name == file.name) { tr("The destination changed the file name or contents.") }
                    target = made.uri
                    checkNotNull(resolver.openOutputStream(made.uri, "w"))
                }, { checkNotNull(resolver.openInputStream(checkNotNull(target))) })
            }
        } catch (stop: CancellationException) {
            check(runCatching { folder.delete() }.getOrDefault(false)) { tr("Export incomplete. Check {0}.", name) }
            throw stop
        } catch (error: Exception) {
            throw IllegalStateException(tr("Export incomplete. Check {0}.", name), error)
        }
        return name
    }
}
