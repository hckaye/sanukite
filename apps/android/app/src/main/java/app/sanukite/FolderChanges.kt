package app.sanukite

import java.io.ByteArrayOutputStream
import java.io.File
import java.io.FileNotFoundException
import java.io.FilterInputStream
import java.io.InputStream
import java.io.OutputStream
import java.math.BigInteger
import java.security.MessageDigest
import java.util.Base64
import java.util.UUID

enum class FolderChange { SAME, PULL, PUSH, MISSING, CONFLICT }
data class FolderIssue(val path: String, val conflict: Boolean, val reason: String? = null,
                       val missing: MissingCopy? = null)
data class MissingCopy(val external: Boolean, val version: String)
class MissingOriginal(val copy: MissingCopy) :
    IllegalStateException(tr("Previous file missing. Check both locations."))
class FolderConflict : Exception(tr("Both files changed. Choose Keep both in Sync to save both copies."))
/** What the listing of a folder says of a file: its size, and when it changed, which not every provider knows. */
internal fun folderStamp(length: Long, changed: Long) = if (changed > 0) "$length|$changed" else null
/** Whether a file has to be read to tell if another program added or changed it. One that is [known] is not read when its
 *  stamp is the one from [before], and neither when there is none: comparing the whole folder reads it. */
internal fun worthReading(known: Boolean, before: String?, now: String?) = !known || now != null && now != before

const val MAX_FOLDER_FILE = 50L * 1024 * 1024
const val MAX_PICKED_ATTACHMENT = 20L * 1024 * 1024
class FolderSizeException(limit: Long) : Exception(tr("File size limit: {0} MiB", limit / (1024 * 1024)))

/** The mark that the opened folder of a vault could not be reached. What is written meanwhile stays in this app and no later
 *  look finds it, so the mark stays as well until all of the folder was compared, also after a restart. */
internal class FolderAway(private val read: () -> Boolean, private val write: (Boolean) -> Unit) {
    val noted get() = read()
    fun note() = write(true)
    fun forget() = write(false)
    /** Compares all of the folder. Only a comparison that comes to its end takes the mark away. Each file that could not be
     *  read is one of its results, so the folder must be there at the end too: the [fault] says why it is not. */
    suspend fun <T> compared(comparison: suspend () -> T, fault: suspend () -> Exception?): Pair<T, Exception?> {
        val found = comparison()
        val gone = fault()
        if (gone == null) forget()
        return found to gone
    }
}

fun managedPath(path: String, attachmentTypes: Set<String>): Boolean {
    val ext = path.substringAfterLast('/').substringAfterLast('.', "").lowercase()
    return ext == "md" || ext in attachmentTypes
}

fun conflictCopyName(path: String): String {
    val parent = path.substringBeforeLast('/', "")
    return (if (parent.isEmpty()) "" else "$parent/") +
        tr("Local copy-") + UUID.randomUUID().toString().take(12) + "." + path.substringAfterLast('.')
}

private fun String.cut(length: Int) = take(length).trimEnd { it.isHighSurrogate() || it == ' ' }
/** The first of "name", "name 2", "name 3" that nothing else uses. */
private fun unused(name: String, taken: Collection<String>): String {
    val used = taken.map { it.lowercase() }.toSet()
    if (name.lowercase() !in used) return name
    return generateSequence(2) { it + 1 }.map { "${name.cut(58)} $it" }.first { it.lowercase() !in used }
}
/** What an opened folder is called on screen: its own name. A provider may give none. */
internal fun folderTitle(name: String?, taken: Collection<String>): String {
    val line = java.text.Normalizer.normalize(name.orEmpty(), java.text.Normalizer.Form.NFC)
        .replace(Regex("[\\p{C}\\s]+"), " ").trim()
    return unused(line.cut(64).ifEmpty { tr("Opened folder") }, taken)
}
/** The directory for its working copy, limited to what a vault may be called. */
internal fun folderVault(title: String, taken: Collection<String>) =
    unused(title.replace(Regex("[^\\p{L}\\p{N}_ -]+"), " ").replace(Regex(" +"), " ").trim()
        .ifEmpty { tr("Opened folder") }, taken)
/** Earlier releases named the vault of an opened folder by a random code. */
internal fun codedVault(name: String) = name.matches(Regex("(Import|取込)-[0-9a-f]{8}"))

// The vault picker ignores dot directories. Publish only a complete import.
internal fun importVault(target: File, copy: (File) -> Unit) {
    check(!target.exists()) { tr("A vault with this name already exists.") }
    val staged = File(checkNotNull(target.parentFile), ".import-" + UUID.randomUUID())
    check(staged.mkdir())
    try {
        copy(staged)
        check(!target.exists() && staged.renameTo(target)) { tr("Couldn’t import the folder.") }
    } finally {
        if (staged.exists()) staged.deleteRecursively()
    }
}

/** Calls [look] before every part that is read, which can end a long copy by throwing. */
internal fun InputStream.watched(look: () -> Unit): InputStream = object : FilterInputStream(this) {
    override fun read(bytes: ByteArray, from: Int, length: Int): Int {
        look()
        return super.read(bytes, from, length)
    }
}

/** Hands out every file below [root] once, after the folders it is in, and also one that comes or gets another name while the
 *  others are copied. One that is gone by its turn is no fault. [step] hears how many are done, and of how many. */
internal fun eachFile(root: File, step: (Int, Int) -> Unit, folder: (String) -> Unit, copy: (File, String) -> Unit) {
    fun own(file: File): Boolean {
        if (file.name.startsWith('.')) return false
        check(file.canonicalFile == file.absoluteFile)
        return true
    }
    val seen = HashSet<String>()
    var done = 0
    do {
        val next = root.walkTopDown().onEnter { it == root || own(it) }.filter { it != root && own(it) }
            .map { it to it.relativeTo(root).invariantSeparatorsPath }.filter { it.second !in seen }.toList()
        val all = done + next.count { !it.first.isDirectory }
        for ((file, path) in next) {
            step(done, all)
            seen += path
            if (file.isDirectory) { folder(path); continue }
            try { copy(file, path) }
            catch (gone: FileNotFoundException) { if (file.exists()) throw gone else seen -= path }
            done++
        }
    } while (next.isNotEmpty())
}

internal fun verifiedCopy(length: Long, read: () -> InputStream, write: () -> OutputStream,
                         readBack: () -> InputStream): String {
    val sent = read().use { input -> write().use { transferDigest(input, length, it, Long.MAX_VALUE) } }
    val actual = readBack().use { transferDigest(it, length, limit = Long.MAX_VALUE) }
    check(sent == actual) { tr("The destination changed the file name or contents.") }
    return actual
}

// SAF sizes may be unknown, or change between the listing and the read.
// Always check the number of bytes actually read, including on the verification pass.
fun transferDigest(input: InputStream, length: Long, output: OutputStream? = null,
                   limit: Long = MAX_FOLDER_FILE): String {
    if (length > limit) throw FolderSizeException(limit)
    val digest = MessageDigest.getInstance("SHA-256")
    val buffer = ByteArray(if (length in 0..65535) maxOf(1, length.toInt()) else 65536)
    var count = 0L
    while (true) {
        val n = input.read(buffer)
        if (n < 0) break
        count += n
        if (count > limit) throw FolderSizeException(limit)
        digest.update(buffer, 0, n)
        output?.write(buffer, 0, n)
    }
    check(length < 0 || count == length) { tr("Destination changed while reading.") }
    return BigInteger(1, digest.digest()).toString(16).padStart(64, '0')
}

// The caller owns the stream. Rust validates the staging file and performs the
// versioned commit, including updating the history and replacing pending bytes.
fun stageAttachment(vault: File, input: InputStream, length: Long, expected: String?, limit: Long,
                    commit: (String, String) -> Unit): String {
    val staged = File(vault, ".sanukite-" + UUID.randomUUID() + ".new")
    check(staged.createNewFile()) { tr("Couldn’t cache the attachment.") }
    try {
        val hash = staged.outputStream().use { transferDigest(input, length, it, limit) }
        check(expected == null || hash == expected) { tr("Attachment changed while reading. Compare again.") }
        commit(staged.name, hash)
        return hash
    } finally { staged.delete() }
}

// Rust preserves the local BOM and line endings, so the two verified hashes may differ.
fun folderChange(last: String?, local: String?, remote: String?, restore: MissingCopy? = null): FolderChange {
    // Only an explicit choice can recreate a missing copy. Neither side may have
    // changed between displaying the choice and confirming it.
    if (restore != null) {
        val valid = if (restore.external) remote == null && local == restore.version
            else local == null && remote == restore.version
        check(last != null && valid) { tr("Files changed. Compare again.") }
        return if (restore.external) FolderChange.PUSH else FolderChange.PULL
    }
    if (local == null && remote == null) return FolderChange.MISSING
    if (local == remote) return FolderChange.SAME
    if (last == null) return when {
        local == null -> FolderChange.PULL
        remote == null -> FolderChange.PUSH
        else -> FolderChange.CONFLICT
    }
    if (local == null || remote == null) return FolderChange.MISSING
    val here = last.substringBefore('|') != local
    val there = last.substringAfter('|') != remote
    return when {
        here && there -> FolderChange.CONFLICT
        here -> FolderChange.PUSH
        there -> FolderChange.PULL
        else -> FolderChange.SAME
    }
}

/** [json] with one more value, the content of [input]. The file is read straight into the text, and the text
 *  stays ASCII, so that a large picture is in memory as few times as possible. */
fun withBase64(json: String, key: String, input: InputStream, length: Long, limit: Long): String {
    if (length > limit) throw FolderSizeException(limit)
    val out = ByteArrayOutputStream((length.coerceAtLeast(0) * 4 / 3).toInt() + json.length + 1024)
    val head = StringBuilder()
    for (char in json.dropLast(1))
        if (char.code < 128) head.append(char) else head.append("\\u").append(char.code.toString(16).padStart(4, '0'))
    out.write("$head,\"$key\":\"".toByteArray())
    val encoded = Base64.getEncoder().wrap(out)
    val buffer = ByteArray(64 * 1024)
    var total = 0L
    while (true) {
        val n = input.read(buffer)
        if (n < 0) break
        total += n
        if (total > limit) throw FolderSizeException(limit)
        encoded.write(buffer, 0, n)
    }
    encoded.close()
    out.write("\"}".toByteArray())
    return out.toString("US-ASCII")
}
