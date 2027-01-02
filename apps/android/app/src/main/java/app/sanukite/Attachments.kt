package app.sanukite

import android.content.ActivityNotFoundException
import android.content.ClipData
import android.content.ContentResolver
import android.content.Context
import android.content.pm.PackageManager
import android.net.Uri
import android.provider.OpenableColumns
import android.view.DragAndDropPermissions
import android.webkit.MimeTypeMap
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.PickVisualMediaRequest
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.window.PopupProperties
import androidx.core.content.FileProvider
import java.io.File
import java.io.InputStream
import java.time.LocalDateTime
import java.time.format.DateTimeFormatter
import java.util.UUID

/** Files that the person chose, pasted or dropped. The right to read them lasts as long as [hold]. */
internal class Picked(val uris: List<Uri>, val photo: File? = null, private val hold: Any? = null) {
    fun release() {
        photo?.delete()
        (hold as? DragAndDropPermissions)?.release()
    }
}

/** What the giver of a file says about it. */
internal class Offer(val name: String?, val type: String?, val length: Long, val open: () -> InputStream?)

/** Asks the app that gives a file. The caller runs on a worker. */
internal fun Context.offer(uri: Uri): Offer {
    // Another app must not make this one read its own private files.
    check(uri.scheme == ContentResolver.SCHEME_CONTENT && uri.authority?.startsWith(packageName) == false) {
        tr("Couldn’t read the shared content.")
    }
    val columns = arrayOf(OpenableColumns.DISPLAY_NAME, OpenableColumns.SIZE)
    val (name, length) = contentResolver.query(uri, columns, null, null, null)?.use { row ->
        if (!row.moveToFirst()) return@use null
        fun <T> value(column: String, read: (Int) -> T) =
            row.getColumnIndex(column).takeIf { it >= 0 && !row.isNull(it) }?.let(read)
        value(OpenableColumns.DISPLAY_NAME, row::getString) to value(OpenableColumns.SIZE, row::getLong)
    } ?: (null to null)
    return Offer(name, contentResolver.getType(uri), length ?: -1) { contentResolver.openInputStream(uri) }
}

/** The extension that a file keeps, or null for a type that notes cannot hold. */
internal fun attachmentType(name: String?, type: String?): String? =
    name?.let(::linkExtension)?.takeIf { mediaType(it) != null }
        ?: type?.let { extensionOf(it) ?: MimeTypeMap.getSingleton().getExtensionFromMimeType(it) }
            ?.takeIf { mediaType(it) != null }

/** The name of a file without its extension, in characters that every system can store and a link can hold. */
internal fun fileStem(name: String?) =
    name.orEmpty().substringBeforeLast('.').replace(Regex("[\\\\/:*?\"<>|#^\\[\\]\\p{Cntrl}]"), "-")
        .trim(' ', '.').take(60).trim(' ', '.')

/** A picture without a name, or with the number that a photo picker gives, is named by its time. */
internal fun attachmentName(name: String?, extension: String, stamp: String): String {
    val stem = fileStem(name)
    val picture = mediaType(extension)?.startsWith("image/") == true
    val base = if (stem.isEmpty() || picture && stem.all(Char::isDigit))
        tr(if (picture) "Picture {0}" else "File {0}", stamp) else stem
    return "$base.$extension"
}

/** Copies a file into the vault and returns the path that its link names. */
internal fun Bridge.attach(offer: Offer, folder: String): String {
    val kind = checkNotNull(attachmentType(offer.name, offer.type)) { tr("This file type can’t be attached.") }
    val stamp = LocalDateTime.now().format(DateTimeFormatter.ofPattern("yyyy-MM-dd HHmmss"))
    val path = childPath(folder, attachmentName(offer.name, kind, stamp))
    return checkNotNull(offer.open()) { tr("Couldn’t read the file.") }.use { attach(path, it, offer.length) }
}

/** The files of a clip that has no text of its own. Text goes into the note as text. */
internal fun files(clip: ClipData?): List<Uri> {
    val items = clip?.let { List(it.itemCount, it::getItemAt) }.orEmpty()
    if (items.any { !it.text.isNullOrBlank() }) return emptyList()
    return items.mapNotNull { it.uri }.filter { it.scheme == ContentResolver.SCHEME_CONTENT }
}

/** The words of a clip. */
internal fun wordsOf(clip: ClipData?): String =
    clip?.let { List(it.itemCount, it::getItemAt) }.orEmpty().firstNotNullOfOrNull { it.text }?.toString().orEmpty()
/** What was copied from a page or a document, as HTML. A picture that is there as well is what such a program makes of its
 *  words, and a picture alone goes into the vault. */
internal fun pageOf(clip: ClipData?): String? {
    val items = clip?.let { List(it.itemCount, it::getItemAt) }.orEmpty()
    val html = items.firstNotNullOfOrNull { item -> item.htmlText?.takeIf { it.isNotBlank() } } ?: return null
    return html.takeIf { files(clip).isEmpty() }
}

/** The ways to choose a file. [photo] is null on a device without a camera. */
internal class Pickers(val file: () -> Unit, val picture: () -> Unit, val photo: (() -> Unit)?)

/** Neither the photo picker, the camera app nor the file picker needs a permission of this app. */
@Composable
internal fun rememberPickers(d: Desk): Pickers {
    val context = LocalContext.current
    // The camera may take so much memory that this app has to start again before the photo is there.
    var shot by rememberSaveable { mutableStateOf<String?>(null) }
    val files = rememberLauncherForActivityResult(ActivityResultContracts.OpenMultipleDocuments()) { d.pick(Picked(it)) }
    val pictures = rememberLauncherForActivityResult(ActivityResultContracts.PickMultipleVisualMedia()) { d.pick(Picked(it)) }
    val camera = rememberLauncherForActivityResult(ActivityResultContracts.TakePicture()) { taken ->
        shot?.let(::File)?.let { if (taken) d.pick(Picked(emptyList(), it)) else it.delete() }
        shot = null
    }
    return remember(context, files, pictures, camera) {
        Pickers({ files.launch(arrayOf("*/*")) },
            { pictures.launch(PickVisualMediaRequest(ActivityResultContracts.PickVisualMedia.ImageOnly)) },
            {
                val file = cameraFile(context)
                shot = file.path
                try { camera.launch(FileProvider.getUriForFile(context, context.packageName + ".attachments", file)) }
                catch (_: ActivityNotFoundException) { d.problem = tr("No camera app found.") }
            }.takeIf { context.packageManager.hasSystemFeature(PackageManager.FEATURE_CAMERA_ANY) })
    }
}

private fun cameraFile(context: Context): File {
    val folder = File(context.cacheDir, "camera").apply { mkdirs() }
    return File(folder, "${UUID.randomUUID()}.jpg")
}

/** The button above the keyboard. Its menu does not take the focus, so the keyboard stays open. */
@Composable
internal fun AttachButton(pickers: Pickers) {
    var open by remember { mutableStateOf(false) }
    IconButton({ open = true }) { Icon(painterResource(R.drawable.attach), tr("Attach file…")) }
    DropdownMenu(open, { open = false }, properties = PopupProperties(focusable = false)) {
        fun choose(run: () -> Unit) { open = false; run() }
        DropdownMenuItem({ Text(tr("Add photo…")) }, { choose(pickers.picture) })
        pickers.photo?.let { DropdownMenuItem({ Text(tr("Take a photo…")) }, { choose(it) }) }
        DropdownMenuItem({ Text(tr("Attach file…")) }, { choose(pickers.file) })
    }
}
