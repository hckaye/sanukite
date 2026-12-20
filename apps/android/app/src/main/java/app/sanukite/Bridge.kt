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
enum class BundledCommand(val id: String, val title: String) {
    MARKDOWN_LIST("markdownList", "中黒の箇条書き → Markdown"),
    TASK_LIST("taskList", "選択した未完了タスクの一覧")
}

class CommandList(data: JSONObject) {
    val source = data.getString("source")
    class Item(val title: String, val description: String?)
    val items = data.getJSONArray("items").also {
        check(it.length() <= 100) { "一覧は 100 件までです。" }
    }.objects().map { Item(it.getString("title"), it.opt("description") as? String) }
}
class Unauthorized : Exception("認証情報を確認してください")
data class Hit(val path: String, val snippet: String = "")
data class Span(val kind: String, override val start: Int, override val end: Int) : MarkRange
data class NoteLink(val target: String, override val start: Int, override val end: Int) : MarkRange
data class Structure(val spans: List<Span>, val links: List<String>, val outline: List<Pair<String, Int>>,
                     val targets: List<NoteLink> = emptyList()) {
    val styles = MarkIndex(spans)
    val destinations = MarkIndex(targets)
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

fun JSONObject.note() = Note(getString("path"), getString("text"), getString("version"))
fun JSONArray.objects() = List(length()) { getJSONObject(it) }
fun JSONArray.strings() = List(length()) { getString(it) }

/** The caller runs on a worker. No invitation, credential, or note leaves the bridge in logs. */
class Bridge(context: Context, val name: String) {
    private val state = File(context.noBackupFilesDir, "core").apply { mkdirs() }
    val vault = File(context.filesDir, "vaults/$name").apply { mkdirs() }

    fun run(op: String, vararg input: Pair<String, Any>): Any {
        val request = JSONObject().put("op", op).put("stateDir", state.path).put("root", vault.path)
        input.forEach { (key, value) -> request.put(key, value) }
        val res = JSONObject(call(request.toString()))
        if (res.optString("code") == "unauthorized") throw Unauthorized()
        check(res.optBoolean("ok")) { res.optString("error", "操作を完了できませんでした") }
        return res.get("data")
    }
    fun obj(op: String, vararg input: Pair<String, Any>) = run(op, *input) as JSONObject
    fun list(op: String, vararg input: Pair<String, Any>) = run(op, *input) as JSONArray

    fun command(note: Note, command: BundledCommand, start: Int, end: Int): JSONObject {
        check(start in 0 until end && end <= note.text.length) { "本文を選択してください" }
        return obj("command", "path" to note.path, "version" to note.version, "command" to command.id,
            "start" to utf8Index(note.text, start), "end" to utf8Index(note.text, end))
    }

    fun searchPage(query: String, searchId: String, cursor: String = "", limit: Int = 50): SearchResults {
        val response = obj("searchPage", "query" to query, "searchId" to searchId, "cursor" to cursor, "limit" to limit)
        val items = response.getJSONArray("items").objects().map { Hit(it.getString("path"), it.optString("snippet")) }
        return SearchResults(items, if (response.isNull("next")) null else response.getString("next"))
    }

    fun saveAttachment(path: String, version: String, input: InputStream,
                       length: Long, expected: String?, limit: Long = MAX_FOLDER_FILE) =
        stageAttachment(vault, input, length, expected, limit) { staged, hash ->
            val saved = obj("attachStaged", "path" to path, "version" to version,
                "staged" to staged, "expected" to hash)
            check(saved.getString("version") == hash && saved.getString("path") == path)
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
        val headings = parsed.getJSONArray("headings").objects().map {
            it.getString("title") to offsets[it.getInt("start")]
        }
        return Structure(spans, links.map { it.target }.distinct(), headings, links)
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
