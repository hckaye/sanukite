package app.sanukite

internal fun childPath(parent: String, name: String) = if (parent.isEmpty()) name else "$parent/$name"
internal fun notePath(name: String) = if (name.endsWith(".md", ignoreCase = true)) name else "$name.md"
/** Whether a typed text can be the path of a folder inside the vault. */
internal fun folderName(path: String) = path.split('/').all { part ->
    part.isNotBlank() && !part.startsWith('.') && part.none { it in "\\:*?\"<>|#^[]" || it.isISOControl() }
}
/** The place of a copy: beside the note, with a number when the name is taken. [taken] are the names there in lower case. */
internal fun copyPath(path: String, taken: Set<String>): String {
    val note = Entry(path)
    val name = tr("{0} copy", note.title)
    val free = generateSequence(1) { it + 1 }.map { "$name $it.md" }
    return childPath(note.parent, (sequenceOf("$name.md") + free).first { it.lowercase() !in taken })
}
internal fun movedPath(path: String, from: String, to: String, folder: Boolean) = when {
    path == from -> to
    folder && path.startsWith("$from/") -> to + path.removePrefix(from)
    else -> path
}

/** What a person calls a note: its path without the ending that every note has. */
internal fun noteName(path: String) = if (path.endsWith(".md", ignoreCase = true)) path.dropLast(3) else path
/** The same for the target of a link, which can also name a heading. */
internal fun linkName(target: String) = target.substringBefore('#').let { noteName(it).removePrefix("./") + target.removePrefix(it) }

/** A row of a list. A search gives it the words around what it found. */
internal data class Entry(val path: String, val folder: Boolean = false, val hit: Hit? = null) {
    val parent get() = path.substringBeforeLast('/', "")
    val name get() = path.substringAfterLast('/')
    val title get() = if (folder) name else name.dropLast(3)
}

/** Whether a note or a folder can go into [folder]. It is not there yet, and no folder goes into itself. */
internal fun movable(entry: Entry, folder: String) = folder != entry.parent &&
    (!entry.folder || folder != entry.path && !folder.startsWith(entry.path + "/"))

/** The orders of the list. The core sorts, so that every client agrees. [id] is the name there. */
internal enum class SortOrder(val id: String, private val label: String) {
    NAME("name", "Name (A to Z)"),
    NAME_DESCENDING("nameDescending", "Name (Z to A)"),
    CHANGED("changed", "Latest change first");
    val title get() = tr(label)
}

/** Notes for a typed name or alias. Without one the notes opened last come first, and with one the best match. */
internal fun openChoices(typed: String, recent: List<String>, notes: List<String>, aliases: Map<String, List<String>>): List<String> {
    val name = typed.trim()
    val known = notes.toHashSet()
    val paths = (recent.filter { it in known } + notes).distinct()
    if (name.isEmpty()) return paths.take(100)
    fun rank(path: String): Int {
        val title = Entry(path).title
        val others = aliases[path].orEmpty()
        return when {
            title.equals(name, ignoreCase = true) -> 0
            title.startsWith(name, ignoreCase = true) -> 1
            others.any { it.startsWith(name, ignoreCase = true) } -> 2
            title.contains(name, ignoreCase = true) -> 3
            path.contains(name, ignoreCase = true) || others.any { it.contains(name, ignoreCase = true) } -> 4
            else -> 5
        }
    }
    return paths.map { it to rank(it) }.filter { it.second < 5 }.sortedBy { it.second }.take(100).map { it.first }
}

/** The name of a note that can be made of what was typed. A link could not hold the other characters. */
internal fun newNoteName(typed: String) = typed.trim().takeIf { name -> name.isNotEmpty() && name.none { it in "#|[]" } }

/** Offered where no note answers to the name of a link. The note can come later. */
internal fun newLink(typed: String): Candidate? = newNoteName(typed)?.takeUnless(::attachmentLink)
    ?.let { Candidate(it, tr("Link to a new note: {0}", it), "") }

/** Folders first, each with what it holds. Notes and folders keep the order in which they come. */
internal class Library(notes: List<Hit>, folders: List<String>) {
    private val children = buildList<Entry> {
        folders.forEach { add(Entry(it, folder = true)) }
        notes.forEach { add(Entry(it.path)) }
    }.groupBy { it.parent }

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
