package app.sanukite

import java.io.File
import org.json.JSONArray
import org.json.JSONObject

/** Source that was not saved when the app went out of sight, where Android can end it without a word. The changes were made
 *  in the [version] of the file with the text [base]. */
internal data class KeptSource(val vault: String, val path: String, val version: String, val base: String, val text: String)

/** All of them, in one file of this device. */
internal class KeptSources(private val file: File) {
    private fun all(): List<KeptSource> = if (!file.isFile) emptyList() else runCatching {
        JSONArray(file.readText()).objects().map {
            KeptSource(it.getString("vault"), it.getString("path"), it.getString("version"), it.getString("base"), it.getString("text"))
        }
    }.getOrDefault(emptyList())
    private fun write(items: List<KeptSource>) {
        if (items.isEmpty()) { file.delete(); return }
        checkNotNull(file.parentFile).mkdirs()
        val list = JSONArray()
        for (item in items) list.put(JSONObject().put("vault", item.vault).put("path", item.path).put("version", item.version)
            .put("base", item.base).put("text", item.text))
        val next = File(file.path + ".new")
        next.writeText(list.toString())
        check(next.renameTo(file))
    }
    private fun others(vault: String, path: String) = all().filter { it.vault != vault || it.path != path }
    fun find(vault: String, path: String) = all().firstOrNull { it.vault == vault && it.path == path }
    /** A vault that never opens again leaves no more than a few behind. */
    fun keep(source: KeptSource) = write(others(source.vault, source.path).takeLast(19) + source)
    fun forget(vault: String, path: String) = write(others(vault, path))
}
