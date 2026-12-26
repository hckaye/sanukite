package app.sanukite

import java.io.File
import java.io.InputStream
import java.io.OutputStream
import java.math.BigInteger
import java.security.MessageDigest
import java.util.UUID

enum class FolderChange { SAME, PULL, PUSH, MISSING, CONFLICT }
data class FolderIssue(val path: String, val conflict: Boolean, val reason: String? = null)
class FolderConflict : Exception(tr("Both files changed. Choose Keep both in Sync to save both copies."))
const val MAX_FOLDER_FILE = 50L * 1024 * 1024
const val MAX_PICKED_ATTACHMENT = 20L * 1024 * 1024
class FolderSizeException(limit: Long) : Exception(tr("File size limit: {0} MiB", limit / (1024 * 1024)))

fun managedPath(path: String, attachmentTypes: Set<String>): Boolean {
    val ext = path.substringAfterLast('/').substringAfterLast('.', "").lowercase()
    return ext == "md" || ext in attachmentTypes
}

fun conflictCopyName(path: String): String {
    val parent = path.substringBeforeLast('/', "")
    return (if (parent.isEmpty()) "" else "$parent/") +
        tr("Local copy-") + UUID.randomUUID().toString().take(12) + "." + path.substringAfterLast('.')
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
fun folderChange(last: String?, local: String?, remote: String?): FolderChange {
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
