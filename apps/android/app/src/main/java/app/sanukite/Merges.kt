package app.sanukite

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import java.io.File
import org.json.JSONObject

/** What someone typed under "Merge by hand" for the file at [path]. */
internal data class Merged(val path: String, val text: String)

/** Gives each [open] conflict, by its id and its path, what was typed for it. One that came anew for a file takes over
 *  the text of the one before it. The texts of conflicts that are resolved leave. */
internal fun Map<String, Merged>.forConflicts(open: List<Pair<String, String>>): Map<String, Merged> {
    val known = open.map { it.first }.toSet()
    val left = filterKeys { it !in known }.values.toMutableList()
    return buildMap {
        for ((id, path) in open) {
            val text = this@forConflicts[id] ?: left.firstOrNull { it.path == path }?.also { left.remove(it) } ?: continue
            put(id, text)
        }
    }
}

/** The merged texts of a vault. They stay until their conflicts are resolved, also when Android ends the app meanwhile. */
internal class Merges(private val file: File) {
    private var texts by mutableStateOf<Map<String, Merged>>(emptyMap())
    private var kept: Map<String, Merged>? = null
    operator fun get(id: String) = texts[id]?.text
    fun put(id: String, path: String, text: String) { texts = texts + (id to Merged(path, text)) }
    fun remove(id: String) { texts = texts - id }
    fun clear() { texts = emptyMap() }
    /** Reads what an earlier start kept. This and [write] belong on a worker. */
    fun read(): Map<String, Merged> = if (!file.isFile) emptyMap() else runCatching {
        val saved = JSONObject(file.readText())
        saved.keys().asSequence().associateWith { id ->
            saved.getJSONObject(id).let { Merged(it.getString("path"), it.getString("text")) }
        }
    }.getOrDefault(emptyMap())
    /** Takes the conflicts that are open now. [saved] is what [read] found, for the first time only. */
    fun show(open: List<Pair<String, String>>, saved: Map<String, Merged>) {
        if (kept == null) kept = saved
        texts = (saved + texts).forConflicts(open)
    }
    val changed get() = kept != null && kept != texts
    /** The texts for [write], which count as kept from here on. */
    fun take(): Map<String, Merged> = texts.also { kept = it }
    fun write(now: Map<String, Merged>) {
        if (now.isEmpty()) { file.delete(); return }
        checkNotNull(file.parentFile).mkdirs()
        val all = JSONObject()
        for ((id, merged) in now) all.put(id, JSONObject().put("path", merged.path).put("text", merged.text))
        val next = File(file.path + ".new")
        next.writeText(all.toString())
        check(next.renameTo(file))
    }
}
