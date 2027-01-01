package app.sanukite

import android.app.PendingIntent
import android.appwidget.AppWidgetManager
import android.appwidget.AppWidgetProvider
import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.content.pm.ShortcutInfo
import android.content.pm.ShortcutManager
import android.graphics.drawable.Icon
import android.net.Uri
import android.os.Bundle
import android.widget.RemoteViews
import android.widget.Toast
import androidx.activity.ComponentActivity
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.lifecycle.lifecycleScope
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import java.io.File
import java.util.UUID

/** What a share, the widget or a shortcut asked for. It waits here until the editor can take it. */
internal object Inbox {
    sealed interface Request
    data object Blank : Request
    data object Daily : Request
    /** Every one of the [texts] becomes a note. The [files] go into the first one. [failed] says what could not be read, and why. */
    class Shared(val texts: List<String>, val files: List<File>, val failed: List<String> = emptyList()) : Request

    var waiting by mutableStateOf(emptyList<Request>())
        private set
    fun add(request: Request) { waiting = waiting + request }
    fun take(): Request? = waiting.firstOrNull()?.also { waiting = waiting.drop(1) }
}

internal const val NEW_NOTE = "app.sanukite.action.NEW_NOTE"
internal const val DAILY_NOTE = "app.sanukite.action.DAILY_NOTE"
private const val MAX_SHARED_FILES = 20

/** The body of a note for shared text. Browsers send the title of a page beside its address. */
internal fun sharedNote(subject: String?, text: String?): String {
    val body = text.orEmpty().replace("\r\n", "\n").trim()
    val title = subject.orEmpty().replace(Regex("\\s+"), " ").trim()
    if (title.isEmpty() || body.startsWith(title)) return body
    if (Regex("https?://\\S+").matches(body)) {
        val label = title.replace(Regex("[\\\\\\[\\]]")) { "\\" + it.value }
        return "[$label](<${body.replace("<", "%3C").replace(">", "%3E")}>)"
    }
    return if (body.isEmpty()) title else "$title\n\n$body"
}

/** The notes for what was shared: one for the words of each file. What came [along] stays with the first. */
internal fun sharedTexts(along: String, words: List<String>): List<String> {
    val texts = words.filter { it.isNotBlank() }
    val first = listOf(along, texts.firstOrNull().orEmpty()).filter { it.isNotBlank() }.joinToString("\n\n")
    return (listOf(first) + texts.drop(1)).filter { it.isNotEmpty() }
}

/** A name for a shared file that every system can store. The time keeps two files with one name apart. */
internal fun sharedFileName(name: String?, extension: String, stamp: String): String {
    val base = fileStem(name)
    return (if (base.isEmpty()) stamp else "$base $stamp") + "." + extension
}

/** Whether the words of a file become the note. Some apps do not know the type of Markdown. */
internal fun holdsWords(name: String?, type: String?): Boolean {
    val extension = name?.let(::linkExtension).orEmpty()
    return mediaType(extension) == null && (type?.startsWith("text/") == true || extension in setOf("txt", "md", "markdown"))
}

/** The words of a file, as a note holds them. */
internal fun sharedWords(bytes: ByteArray): String {
    val text = try { bytes.decodeToString(throwOnInvalidSequence = true) }
        catch (_: java.nio.charset.CharacterCodingException) { error(tr("This file is not UTF-8 text.")) }
    return text.removePrefix("\uFEFF").replace("\r\n", "\n").replace('\r', '\n').trim('\n')
}

/** Takes text, pictures, PDF files and files with text from the share sheet, then hands over to the editor in its own task. */
class ShareActivity : ComponentActivity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        lifecycleScope.launch {
            try {
                val files = mutableListOf<File>()
                val words = mutableListOf<String>()
                // A file that cannot be taken does not hold back what came with it.
                val failed = mutableListOf<String>()
                // Some apps give the name of the file as the subject. That is no title beside its words.
                var subject = intent.getStringExtra(Intent.EXTRA_SUBJECT)
                withContext(Dispatchers.IO) {
                    for (uri in streams()) {
                        var name: String? = null
                        try {
                            val offer = offer(uri)
                            name = offer.name
                            if (!holdsWords(offer.name, offer.type)) { files += copy(offer); continue }
                            words += sharedWords(read(offer))
                        } catch (e: Exception) {
                            val reason = e.forDisplay("Couldn’t read the file.")
                            failed += name?.let { tr("{0}: {1}", it, reason) } ?: reason
                        }
                        if (subject == name || subject == name?.substringBeforeLast('.')) subject = null
                    }
                }
                val texts = sharedTexts(sharedNote(subject, intent.getCharSequenceExtra(Intent.EXTRA_TEXT)?.toString()), words)
                check(texts.isNotEmpty() || files.isNotEmpty()) {
                    failed.distinct().joinToString("\n").ifEmpty { tr("There is nothing to add.") }
                }
                Inbox.add(Inbox.Shared(texts, files, failed))
                startActivity(Intent(this@ShareActivity, MainActivity::class.java)
                    .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_CLEAR_TOP or Intent.FLAG_ACTIVITY_SINGLE_TOP))
            } catch (cancel: CancellationException) { throw cancel }
            catch (e: Exception) {
                Toast.makeText(applicationContext, e.forDisplay("Couldn’t read the shared content."), Toast.LENGTH_LONG).show()
            }
            finish()
        }
    }

    @Suppress("DEPRECATION")
    private fun streams(): List<Uri> {
        val found = if (intent.action == Intent.ACTION_SEND_MULTIPLE)
            intent.getParcelableArrayListExtra<Uri>(Intent.EXTRA_STREAM).orEmpty().filterNotNull()
        else listOfNotNull(intent.getParcelableExtra<Uri>(Intent.EXTRA_STREAM))
        check(found.size <= MAX_SHARED_FILES) { tr("Share up to {0} files at a time.", MAX_SHARED_FILES) }
        return found
    }

    private fun read(offer: Offer): ByteArray = java.io.ByteArrayOutputStream().also { to ->
        // As large as a note can be.
        checkNotNull(offer.open()).use { transferDigest(it, -1, to, MAX_FOLDER_FILE) }
    }.toByteArray()

    private fun copy(offer: Offer): File {
        val kind = checkNotNull(attachmentType(offer.name, offer.type)) { tr("This file type can’t be attached.") }
        val stamp = java.time.LocalDateTime.now().format(java.time.format.DateTimeFormatter.ofPattern("yyyy-MM-dd HHmmss-SSS"))
        val folder = File(cacheDir, "shared/" + UUID.randomUUID()).apply { check(mkdirs()) }
        val file = File(folder, sharedFileName(offer.name, kind, stamp))
        checkNotNull(offer.open()).use { input ->
            file.outputStream().use { output ->
                val buffer = ByteArray(64 * 1024)
                var total = 0L
                while (true) {
                    val n = input.read(buffer)
                    if (n < 0) break
                    total += n
                    check(total <= MAX_PICKED_ATTACHMENT) { tr("Attachments cannot exceed 20 MiB.") }
                    output.write(buffer, 0, n)
                }
            }
        }
        return file
    }
}

private fun open(context: Context, action: String) = Intent(context, MainActivity::class.java).setAction(action)
    .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_CLEAR_TOP or Intent.FLAG_ACTIVITY_SINGLE_TOP)

/** Two buttons for the home screen. They hold no note text, so nothing private is shown there. */
class QuickNoteWidget : AppWidgetProvider() {
    override fun onUpdate(context: Context, manager: AppWidgetManager, ids: IntArray) = draw(context, manager, ids)

    companion object {
        private fun draw(context: Context, manager: AppWidgetManager, ids: IntArray) {
            val views = RemoteViews(context.packageName, R.layout.quick_note)
            for ((button, label, action) in listOf(
                Triple(R.id.widget_new, "New note", NEW_NOTE), Triple(R.id.widget_daily, "Today’s note", DAILY_NOTE))) {
                views.setTextViewText(button, tr(label))
                views.setOnClickPendingIntent(button, PendingIntent.getActivity(context, 0, open(context, action),
                    PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT))
            }
            manager.updateAppWidget(ids, views)
        }

        /** The labels follow the language of the app. A long press on its icon offers the same two entries. */
        fun refresh(context: Context) {
            val manager = AppWidgetManager.getInstance(context) ?: return
            val ids = manager.getAppWidgetIds(ComponentName(context, QuickNoteWidget::class.java))
            if (ids.isNotEmpty()) draw(context, manager, ids)
            val shortcuts = context.getSystemService(ShortcutManager::class.java) ?: return
            val icon = Icon.createWithResource(context, R.drawable.mark)
            runCatching {
                shortcuts.dynamicShortcuts = listOf("New note" to NEW_NOTE, "Today’s note" to DAILY_NOTE).map { (label, action) ->
                    ShortcutInfo.Builder(context, action).setShortLabel(tr(label)).setIcon(icon)
                        .setIntent(open(context, action)).build()
                }
            }
        }
    }
}
