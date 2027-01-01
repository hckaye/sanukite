package app.sanukite

/* Live preview draws tables, formulas, pictures and notes in the place of their source, with the spans of the reading
 * view. It does so only near the part that can be seen, and the source comes back where the caret is. */

/** More cells than this take too long to measure, so such a table stays source. */
const val MOST_CELLS = 3000

/** A part of the source that live preview draws: a table, a formula, or a link to a picture or a [note]. The drawing
 *  covers it from [start] to [end]. The source shows while the selection touches a place from [from] to [to]. Those are
 *  whole lines for a block that stands [alone] on them. [width] is the one that a picture asks for. */
class LiveBlock(val item: MarkRange, override val start: Int, override val end: Int, val from: Int, val to: Int,
                val alone: Boolean, val note: Boolean = false, val width: Int? = null) : MarkRange {
    fun opens(first: Int, last: Int) = first <= to && last >= from
    /** Whether both say the same, wherever they stand. */
    fun same(other: LiveBlock): Boolean {
        val (one, two) = item to other.item
        return end - start == other.end - other.start && when {
            one is NoteTable && two is NoteTable -> one.align == two.align && one.rows == two.rows
            one is Formula && two is Formula -> one.tex == two.tex && one.display == two.display &&
                one.alone == two.alone && one.heading == two.heading
            one is NoteLink && two is NoteLink -> one.target == two.target && note == other.note && width == other.width
            else -> false
        }
    }
    /** Where a tap brings the caret, counted from [start]: to the end of the cell that was hit, or else of the source. */
    fun caretFor(row: Int? = null, column: Int = 0): Int {
        val cells = row?.let { (item as? NoteTable)?.ends?.getOrNull(it) }
        return (cells?.getOrNull(column) ?: cells?.lastOrNull() ?: item.end) - start
    }
}

/** A link that shows a part of another note. An example inside code or escaped markup never gets here. */
internal fun embedsNote(text: String, link: NoteLink) = text.startsWith("![[", link.start) &&
    text.startsWith("]]", link.end - 2) && !attachmentLink(link.target) && linkExtension(link.target) !in SOURCE_TYPES

/** Behind the last letter of a cell, whose place in the source has spaces around its text. */
fun endOfCell(text: String, start: Int, end: Int): Int {
    var last = end
    while (last > start && (text[last - 1] == ' ' || text[last - 1] == '\t')) last--
    return if (last > start) last else end
}

/** What live preview can draw of a note. */
fun liveBlocks(text: String, tables: List<NoteTable>, math: List<Formula>, links: List<NoteLink>): List<LiveBlock> {
    val result = ArrayList<LiveBlock>()
    val covered = MarkIndex(tables)
    // Nothing but spaces and the marks of a quote.
    fun blank(start: Int, end: Int) = (start until end).all { text[it] == ' ' || text[it] == '\t' || text[it] == '>' }
    fun alone(item: MarkRange) = blank(text.lineStart(item.start), item.start) && blank(item.end, text.lineEnd(item.end - 1))
    // The marks of a quote before it belong to what the drawing covers, as those of its other lines do.
    fun whole(item: MarkRange, note: Boolean = false, width: Int? = null) = text.lineStart(item.start).let {
        LiveBlock(item, it, item.end, it, text.lineEnd(item.end - 1), true, note, width)
    }
    fun inside(item: MarkRange, width: Int? = null) =
        LiveBlock(item, item.start, item.end, item.start, item.end, false, width = width)
    for (table in tables) {
        // A table that begins behind the bullet of a list has no straight edge.
        if (table.start < table.end && table.rows.size * table.align.size <= MOST_CELLS &&
            blank(text.lineStart(table.start), table.start)) result.add(whole(table))
    }
    for (formula in math) if (covered.at(formula.start) == null)
        result.add(if (formula.alone) whole(formula) else inside(formula))
    for (link in links) {
        if (!text.startsWith("!", link.start) || covered.at(link.start) != null) continue
        if (linkExtension(link.target) in PREVIEW_IMAGES) {
            val width = pictureWidth(text.substring(link.start, link.end))
            result.add(if (alone(link)) whole(link, width = width) else inside(link, width))
        } else if (alone(link) && embedsNote(text, link)) result.add(whole(link, note = true))
    }
    return result
}

/** The links in whose place the reading view shows a picture or a note. The cells of [tables] have names instead. */
internal fun readingBlocks(text: String, links: List<NoteLink>, tables: List<NoteTable>): List<LiveBlock> {
    val covered = MarkIndex(tables)
    return links.mapNotNull { link ->
        val picture = linkExtension(link.target) in PREVIEW_IMAGES
        if (!text.startsWith("!", link.start) || covered.at(link.start) != null || !picture && !embedsNote(text, link)) null
        else LiveBlock(link, link.start, link.end, link.start, link.end, false, note = !picture,
            width = if (picture) pictureWidth(text.substring(link.start, link.end)) else null)
    }
}

/** The part of a note that another one shows. The [excerpt] follows from the text. */
internal data class NoteText(val path: String, val text: String, val truncated: Boolean) {
    var excerpt: Excerpt? = null
}

/** What was read from the vault for a page, or null in [item] where the source has to stay. It is read
 *  again once the vault has another [age]. */
internal class Loaded<T>(val item: T?, val age: Int)

/** The size of a picture and the [bytes] that it takes in memory. */
internal data class PictureSize(val across: Int, val down: Int, val bytes: Int)

/** What a page needs for the part that can be seen and does not have yet. For drawings out of sight nothing
 *  [loads]. All pictures together take no more than [memory]. */
internal class Wanted(val loads: Boolean = true, val memory: Long = Long.MAX_VALUE) {
    val formulas = LinkedHashSet<Pair<FormulaLook, Int>>()
    val pictures = LinkedHashSet<String>()
    val notes = LinkedHashSet<String>()
    /** Every picture in this part, also those that are there. */
    val seen = HashSet<String>()
    val empty get() = formulas.isEmpty() && pictures.isEmpty() && notes.isEmpty()
}

/** Pictures need a lot of memory. Beside those near the part that can be seen, a page keeps no more of them at a time. */
internal const val MOST_PICTURES = 24
/** The reading view shows no more pictures near the part that can be seen, and has the names of the others. */
internal const val NEAR_PICTURES = 60
/** The memory that its pictures may take together. */
internal val PICTURE_MEMORY = minOf(64L * 1024 * 1024, Runtime.getRuntime().maxMemory() / 8)

/** Those of the [targets] that fit into the [memory], the first ones first. One whose [size] is not known yet is tried. */
internal fun fitting(targets: List<String>, memory: Long, size: (String) -> Int?): Set<String> {
    val chosen = LinkedHashSet<String>()
    var left = memory
    for (target in targets) {
        val bytes = size(target) ?: 0
        if (bytes > left || !chosen.add(target)) continue
        left -= bytes
    }
    return chosen
}

/** The pictures to let go of, so that the others fit into the [memory]. Those that are not [near] go first. If that is not
 *  enough, the [last] one that was read has to wait. */
internal fun surplus(held: Map<String, Int>, near: Set<String>, last: String?, memory: Long): Set<String> {
    val gone = HashSet<String>()
    var over = held.values.sumOf { it.toLong() } - memory
    for (target in held.keys.filter { it !in near && it != last } + listOfNotNull(last)) {
        if (over <= 0) break
        over -= held[target] ?: continue
        gone.add(target)
    }
    return gone
}
