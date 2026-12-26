package app.sanukite

internal fun childPath(parent: String, name: String) = if (parent.isEmpty()) name else "$parent/$name"
internal fun notePath(name: String) = if (name.endsWith(".md", ignoreCase = true)) name else "$name.md"
internal fun movedPath(path: String, from: String, to: String, folder: Boolean) = when {
    path == from -> to
    folder && path.startsWith("$from/") -> to + path.removePrefix(from)
    else -> path
}

internal data class Entry(val path: String, val folder: Boolean = false, val snippet: String = "") {
    val parent get() = path.substringBeforeLast('/', "")
    val name get() = path.substringAfterLast('/')
    val title get() = if (folder) name else name.dropLast(3)
}

/** A path-sorted list alone would interleave the children of "A" and "A notes". */
internal class Library(notes: List<Hit>, folders: List<String>, reverse: Boolean) {
    private val children = buildList<Entry> {
        folders.forEach { add(Entry(it, folder = true)) }
        notes.forEach { add(Entry(it.path)) }
    }.groupBy { it.parent }.mapValues { (_, group) ->
        val order = compareByDescending<Entry> { it.folder }
        group.sortedWith(if (reverse) order.thenByDescending { it.name.lowercase() }
            else order.thenBy { it.name.lowercase() })
    }

    fun visible(collapsed: Set<String>): List<Entry> {
        val visible = mutableListOf<Entry>()
        fun addChildren(path: String) {
            for (entry in children[path].orEmpty()) {
                visible += entry
                if (entry.folder && entry.path !in collapsed) addChildren(entry.path)
            }
        }
        addChildren("")
        return visible
    }
}
