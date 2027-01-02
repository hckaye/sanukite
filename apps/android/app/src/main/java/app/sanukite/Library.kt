package app.sanukite

internal fun childPath(parent: String, name: String) = if (parent.isEmpty()) name else "$parent/$name"
internal fun notePath(name: String) = if (name.endsWith(".md", ignoreCase = true)) name else "$name.md"
/** Pictures, sounds, films and PDF files, which stand in the list when someone wants to see them there. */
internal fun isAttachment(path: String) = mediaType(endingOf(path)) != null
internal fun endingOf(path: String) = path.substringAfterLast('/').substringAfterLast('.', "").lowercase()
/** The path for a name that was typed for the file at [from]. It keeps its ending, which nobody has to type. */
internal fun filePath(typed: String, from: String) = when {
    !isAttachment(from) -> notePath(typed)
    endingOf(typed) == endingOf(from) -> typed
    else -> typed + "." + from.substringAfterLast('.')
}
/** Whether a typed text can be the path of a folder inside the vault. */
internal fun folderName(path: String) = path.split('/').all { part ->
    part.isNotBlank() && !part.startsWith('.') && part.none { it in "\\:*?\"<>|#^[]" || it.isISOControl() }
}
/** Why the last note did not open, and what is there instead: [other], or a new one. */
internal fun unreadable(path: String, reason: String, other: String?) =
    tr("“{0}” couldn’t be opened: {1}", Entry(path).title, reason) + "\n" +
        if (other == null) tr("A new note is open instead.") else tr("“{0}” is open instead.", Entry(other).title)
/** The tabs that the keys go through from the [open] one, [step] by step. Without an open one they begin with the last. */
internal fun List<String>.tabsFrom(open: String, step: Int): List<String> {
    val at = indexOf(open)
    val start = if (at < 0) lastIndex else at + step
    return indices.map { this[(start + it * step).mod(size)] }.filter { it != open }
}
/** The place of a copy: beside the note or the source file, with a number when the name is taken. [taken] are the names there
 *  in lower case. */
internal fun copyPath(path: String, taken: Set<String>): String {
    val file = Entry(path)
    val note = noteName(path) != path
    val ending = if (note) ".md" else "." + file.name.substringAfterLast('.')
    val name = tr("{0} copy", if (note) file.title else file.name.substringBeforeLast('.'))
    val free = generateSequence(1) { it + 1 }.map { "$name $it$ending" }
    return childPath(file.parent, (sequenceOf("$name$ending") + free).first { it.lowercase() !in taken })
}
internal fun movedPath(path: String, from: String, to: String, folder: Boolean) = when {
    path == from -> to
    folder && path.startsWith("$from/") -> to + path.removePrefix(from)
    else -> path
}

/** Where notes are by now that got a name or that another program moved, by the path that a menu or a dialog can still hold.
 *  A path that a file has again means that file and no other one. */
internal class EarlierPaths {
    private val now = HashMap<String, String>()
    fun knows(path: String) = path in now
    fun of(path: String) = now[path] ?: path
    fun add(from: String, to: String) {
        changed { if (it == from) to else it }
        now[from] = to
        now.remove(to)
    }
    /** The notes themselves went on to other paths. */
    fun changed(path: (String) -> String) { for (entry in now) entry.setValue(path(entry.value)) }
    /** There is a file at this path. */
    fun taken(path: String) { now.remove(path) }
    /** The note is gone or closed, so nothing leads to what may have its path later. */
    fun forget(path: String) {
        now.remove(path)
        now.values.removeAll { it == path }
    }
    fun clear() = now.clear()
}

/** Says that a note, a file or a folder has another path, and in how many notes the [links] changed with it. */
internal fun movedNotice(from: String, to: String, folder: Boolean, links: Int): String {
    val (before, after) = Entry(from, folder) to Entry(to, folder)
    val renamed = before.parent == after.parent
    return when {
        links == 1 -> tr(if (renamed) "Renamed “{0}” and updated links in 1 note." else "Moved “{0}” and updated links in 1 note.", after.title)
        links > 1 -> tr(if (renamed) "Renamed “{0}” and updated links in {1} notes." else "Moved “{0}” and updated links in {1} notes.",
            after.title, links)
        renamed -> tr("Renamed to {0}.", after.title)
        after.parent.isEmpty() -> tr("Moved to the top of the vault.")
        else -> tr("Moved to {0}.", after.parent)
    }
}

/** Whether a link may lead to another note, and not to a file or to a heading of its own note. */
internal fun opensNote(target: String) = !target.startsWith("#") && !attachmentLink(target) && linkExtension(target) !in SOURCE_TYPES

/** What is in a folder that someone is about to delete. */
internal data class FolderContents(val notes: Int, val files: Int, val folders: Int) {
    val empty get() = notes + files + folders == 0
    /** Says what goes with the folder and how it comes back. */
    fun warning(): String {
        fun part(count: Int, one: String, more: String) = when (count) { 0 -> null; 1 -> tr(one); else -> tr(more, count) }
        val parts = listOfNotNull(part(notes, "1 note", "{0} notes"), part(files, "1 other file", "{0} other files"),
            part(folders, "1 folder", "{0} folders"))
        val all = when (parts.size) {
            3 -> tr("{0}, {1} and {2}", parts[0], parts[1], parts[2])
            2 -> tr("{0} and {1}", parts[0], parts[1])
            else -> parts.firstOrNull() ?: return ""
        }
        return tr(if (notes + files + folders == 1) "{0} inside goes with it. You can bring it back with “Restore deleted notes”."
            else "{0} inside go with it. You can bring it back with “Restore deleted notes”.", all)
    }
}
/** A folder that can come back in one step. [files] says how many are in it, and [deleted] when it went, in seconds. */
internal data class DeletedFolder(val id: String, val path: String, val files: Int, val deleted: Long)
/** The deleted files by the folder that brings them back: the closest one that went, and the last of these. Null has the others. */
internal fun List<String>.byFolder(folders: List<DeletedFolder>): Map<DeletedFolder?, List<String>> =
    groupBy { path -> folders.filter { path.startsWith(it.path + "/") }.maxByOrNull { it.path.length } }

/** What a person calls a note: its path without the ending that every note has. */
internal fun noteName(path: String) = if (path.endsWith(".md", ignoreCase = true)) path.dropLast(3) else path
/** The same for the target of a link, which can also name a heading. */
internal fun linkName(target: String) = target.substringBefore('#').let { noteName(it).removePrefix("./") + target.removePrefix(it) }

/** A row of a list. A search gives it the words around what it found. A row that stands for the attachments of the folder
 *  [parent] that are not shown tells how many are [hidden]. */
internal data class Entry(val path: String, val folder: Boolean = false, val hit: Hit? = null, val hidden: Int = 0) {
    val parent get() = path.substringBeforeLast('/', "")
    val name get() = path.substringAfterLast('/')
    val attachment get() = !folder && isAttachment(path)
    val title get() = when {
        hidden == 1 -> tr("1 attachment")
        hidden > 1 -> tr("{0} attachments", hidden)
        folder || attachment -> name
        else -> noteName(name)
    }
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

/** The words of what was typed, which can be found in any order. A space of either width parts them. */
internal fun typedWords(typed: String) = typed.split(' ', '\u3000').filter { it.isNotEmpty() }
internal fun String.hasAll(words: List<String>) = words.all { contains(it, ignoreCase = true) }
/** What has the typed text in its name, and after it what has all of its words there. */
internal fun <T> List<T>.namedLike(typed: String, name: (T) -> String): List<T> {
    val whole = typed.trim()
    if (whole.isEmpty()) return this
    val words = typedWords(whole)
    val (first, others) = partition { name(it).contains(whole, ignoreCase = true) }
    return first + others.filter { name(it).hasAll(words) }
}
/** The same, with what comes [last] after all others that fit. Before anything is typed the order is the usual one. */
internal fun <T> List<T>.namedLike(typed: String, last: (T) -> Boolean, name: (T) -> String): List<T> =
    namedLike(typed, name).let { found -> if (typed.isBlank()) found else found.sortedBy { last(it) } }

/** The templates among what the core offers. Without a [folder] that was chosen and one of the usual name, it offers
 *  every note. */
internal fun templatesIn(paths: List<String>, folder: String) = if (folder.isNotEmpty()) paths else paths.filter {
    val top = it.substringBefore('/', "")
    top.equals("Templates", ignoreCase = true) || top == "テンプレート"
}

/** Notes for a typed name or alias. Without one the notes opened last come first, and with one the best match. */
internal fun openChoices(typed: String, recent: List<String>, notes: List<String>, aliases: Map<String, List<String>>): List<String> {
    val name = noteName(typed.trim())
    val known = notes.toHashSet()
    val paths = (recent.filter { it in known } + notes).distinct()
    if (name.isEmpty()) return paths.take(100)
    val words = typedWords(name)
    fun rank(path: String): Int {
        val title = Entry(path).title
        val others = aliases[path].orEmpty()
        return when {
            title.equals(name, ignoreCase = true) -> 0
            title.startsWith(name, ignoreCase = true) -> 1
            others.any { it.startsWith(name, ignoreCase = true) } -> 2
            title.contains(name, ignoreCase = true) -> 3
            noteName(path).contains(name, ignoreCase = true) || others.any { it.contains(name, ignoreCase = true) } -> 4
            title.hasAll(words) -> 5
            (others + noteName(path)).joinToString(" ").hasAll(words) -> 6
            else -> 7
        }
    }
    return paths.map { it to rank(it) }.filter { it.second < 7 }.sortedBy { it.second }.take(100).map { it.first }
}

/** The name of the note that can be made in "Open note", unless a note has this very name already. */
internal fun nameToCreate(typed: String, notes: List<String>, aliases: Map<String, List<String>>): String? {
    val name = newNoteName(noteName(typed.trim())) ?: return null
    fun same(other: String) = other.equals(name, ignoreCase = true)
    return name.takeIf { notes.none { same(Entry(it).title) || same(noteName(it)) } && aliases.values.none { it.any(::same) } }
}

/** The name of a note that can be made of what was typed. A link could not hold the other characters. */
internal fun newNoteName(typed: String) = typed.trim().takeIf { name -> name.isNotEmpty() && name.none { it in "#|[]" } }

/** Offered where no note answers to the name of a link. The note can come later. */
internal fun newLink(typed: String): Candidate? = newNoteName(typed)?.takeUnless(::attachmentLink)
    ?.let { Candidate(it, tr("Link to a new note: {0}", it), "") }

/** Folders first, each with what it holds. Files and folders keep the order in which they come. Without [attachments], a
 *  folder with nothing else in it tells how many it has. */
internal class Library(files: List<Hit>, folders: List<String>, attachments: Boolean = false) {
    private val children: Map<String, List<Entry>>
    init {
        val (shown, hidden) = files.map { Entry(it.path) }.partition { attachments || !it.attachment }
        val rows = (folders.map { Entry(it, folder = true) } + shown).groupBy { it.parent }
        val counts = hidden.groupingBy { it.parent }.eachCount().filterKeys { it.isNotEmpty() && it !in rows }
        children = rows + counts.map { (folder, count) -> folder to listOf(Entry("$folder/", hidden = count)) }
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
