package app.sanukite

import java.util.UUID

/* Names and places in an opened folder. Other programs own it as well, and its provider decides what it allows. Nothing
 * goes there before the same bytes were read somewhere else. */

/** The provider of the folder does not do this. */
internal class FolderRefused : IllegalStateException(tr("This folder does not allow it."))

/** What a provider says that it does with a document. */
internal enum class Deed { RENAME, MOVE, DELETE, CREATE }
internal class Doc<D>(val id: D, val name: String, val folder: Boolean, val allows: Set<Deed>)

/** The documents of a provider. Each has an [D] that says nothing about its path. */
internal interface Shelf<D> {
    fun look(id: D): Doc<D>
    /** Everything in a folder, also what this app does not show. */
    fun inside(folder: D): List<Doc<D>>
    /** The document after the change, or null where the provider did not make it. */
    fun rename(id: D, name: String): D?
    fun move(id: D, from: D, to: D): D?
    fun create(folder: D, name: String): D?
    /** A copy of a file and the digest that both had when they were read. */
    fun copy(id: D, to: D, name: String): Pair<D, String>
    fun digest(id: D): String
    fun delete(id: D): Boolean
}

/** The document below a folder, or null. Names that differ only by case are one name in many folders. */
internal fun <D> Shelf<D>.find(top: D, path: String): D? {
    var at = top
    for (part in path.split('/')) {
        if (part.isEmpty()) continue
        val found = inside(at).filter { it.name.equals(part, ignoreCase = true) }
        check(found.size < 2 && found.all { it.name == part }) { tr("Multiple items have the same name.") }
        at = (found.firstOrNull() ?: return null).id
    }
    return at
}
/** The folder at a path. Those that are not there yet are made. */
internal fun <D> Shelf<D>.folderAt(top: D, path: String): D {
    var at = top
    for (part in path.split('/')) if (part.isNotEmpty()) {
        val found = find(at, part)
        check(found == null || look(found).folder) { tr("That name is already in use.") }
        at = found ?: newFolder(at, part)
    }
    return at
}
private fun <D> Shelf<D>.newFolder(parent: D, name: String): D {
    if (Deed.CREATE !in look(parent).allows) throw FolderRefused()
    val made = create(parent, name) ?: throw FolderRefused()
    if (look(made).name == name) return made
    removeEmpty(made)
    throw FolderRefused()
}
/** Providers delete a folder with all that is in it. */
private fun <D> Shelf<D>.removeEmpty(folder: D) = inside(folder).isEmpty() && delete(folder)

/** Gives a document another [name] or another folder and returns it. It is in the folder [from] and goes to [to]. */
internal fun <D> Shelf<D>.relocate(id: D, from: D, to: D, name: String): D {
    val doc = look(id)
    check(inside(to).none { it.id != id && it.name.equals(name, ignoreCase = true) }) { tr("That name is already in use.") }
    val moved = if (from == to) id else if (Deed.MOVE in doc.allows) move(id, from, to) else null
    if (moved != null) {
        if (look(moved).name == name) return moved
        val renames = Deed.RENAME in look(moved).allows
        // Many folders take names that differ only by case for the same one.
        val free = if (renames && name.equals(doc.name, ignoreCase = true)) rename(moved, ".sanukite-" + UUID.randomUUID()) ?: moved else moved
        val named = if (renames) rename(free, name) else null
        if (named != null && look(named).name == name) return named
        // A provider may choose another name. Then everything is as before.
        var back = named ?: free
        if (look(back).name != doc.name) back = rename(back, doc.name) ?: back
        if (from != to) move(back, to, from)
        if (named != null || from != to) throw FolderRefused()
    }
    return replaceByCopy(doc, to, name)
}

/** Copies a document with all that is in it, and removes the original once every copy was read back. */
private fun <D> Shelf<D>.replaceByCopy(doc: Doc<D>, to: D, name: String): D {
    // Folders come before what is in them. A folder has no digest.
    val originals = ArrayList<Pair<D, String?>>()
    val copies = ArrayList<D>()
    fun drop() { for (copy in copies.asReversed()) runCatching { if (look(copy).folder) removeEmpty(copy) else delete(copy) } }
    fun copy(doc: Doc<D>, to: D, name: String): D {
        if (Deed.DELETE !in doc.allows) throw FolderRefused()
        if (!doc.folder) {
            val (made, digest) = copy(doc.id, to, name)
            copies += made
            originals += doc.id to digest
            return made
        }
        val made = newFolder(to, name)
        copies += made
        originals += doc.id to null
        for (child in inside(doc.id)) copy(child, made, child.name)
        return made
    }
    val made = try { copy(doc, to, name) } catch (error: Exception) { drop(); throw error }
    fun there(id: D, digest: String?) = runCatching { if (digest == null) inside(id) else digest(id) }.isSuccess
    var begun = false
    for ((id, digest) in originals.asReversed()) {
        // What changed since it was copied stays, and so does a folder with something new in it.
        val gone = runCatching { if (digest == null) removeEmpty(id) else digest(id) == digest && delete(id) }.getOrDefault(false)
        if (gone || !there(id, digest)) begun = true
        else if (!begun) { drop(); throw FolderRefused() }
    }
    return made
}

/** Everything below a folder by its path in there, each folder before what is in it. */
internal fun <D> Shelf<D>.below(folder: D): List<Pair<String, Doc<D>>> {
    val found = ArrayList<Pair<String, Doc<D>>>()
    fun visit(at: D, path: String, depth: Int) {
        check(depth <= 64) { tr("Check the folder structure.") }
        val names = HashSet<String>()
        for (doc in inside(at)) {
            check(doc.name.isNotBlank() && doc.name != "." && doc.name != ".." && doc.name.none { it == '/' || it == '\\' || it == '\u0000' })
            check(names.add(doc.name.lowercase())) { tr("Multiple files have the same name.") }
            found += path + doc.name to doc
            if (doc.folder) visit(doc.id, path + doc.name + "/", depth + 1)
        }
    }
    visit(folder, "", 0)
    return found
}

/** Takes a folder away with all that is in it. Each file goes only while it has the digest in [copies], which has its path in
 *  the folder: that of the copy on this device. What is another one by now or cannot go stays, and so do the folders around
 *  it. False when something stayed. It fails when nothing at all could go. */
internal fun <D> Shelf<D>.removeTree(folder: D, copies: Map<String, String>): Boolean {
    var begun = false
    var whole = true
    for ((path, doc) in below(folder).asReversed() + ("" to look(folder))) {
        fun same() = copies[path]?.let { it == digest(doc.id) } == true
        val gone = runCatching { if (doc.folder) removeEmpty(doc.id) else same() && delete(doc.id) }.getOrDefault(false)
        if (gone) begun = true else whole = false
    }
    if (!begun) throw FolderRefused()
    return whole
}
