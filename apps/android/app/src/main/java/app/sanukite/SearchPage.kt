package app.sanukite

data class SearchResults(val items: List<Hit>, val next: String?)

/** A sentence of another note, split around the words of its link to the open note. */
data class LinkingSentence(val hit: Hit, val lead: String, val name: String, val tail: String)
data class LinkedMentions(val items: List<LinkingSentence> = emptyList(), val next: String? = null, val notes: Int = 0) {
    /** The sentences by note, in the order of the pages. */
    val byNote get() = items.groupBy { it.hit.path }
    fun with(more: LinkedMentions) = LinkedMentions(items + more.items, more.next, more.notes)
}

// Keep only the cursor chain in navigation history. No note text or past result pages.
class SearchPage private constructor(val cursor: String, private val skipped: Int, val previous: SearchPage?) {
    companion object { val first = SearchPage("", 0, null) }

    fun following(results: SearchResults): SearchPage? {
        val token = results.next?.takeIf { it.isNotEmpty() } ?: return null
        check(token != cursor && results.items.isNotEmpty()) { tr("Couldn’t load the next results.") }
        return SearchPage(token, skipped + results.items.size, this)
    }

    /** The heading of the results. A plus says that more pages wait. */
    fun found(count: Int, more: Boolean) = tr("Results ({0})", "${skipped + count}" + if (more) "+" else "")

    fun range(count: Int) = if (count == 0) tr("No results") else tr("{0}–{1}", skipped + 1, skipped + count)
}

data class SearchPosition(val query: String, val page: SearchPage, val top: Int, val offset: Int,
                          val sheet: Boolean, val anchor: String?) {
    fun restoredIndex(hits: List<Hit>): Int {
        // Only search a bounded page. The unfiltered library can contain thousands of entries.
        if (query.isNotBlank() && anchor != null) {
            val index = hits.indexOfFirst { it.path == anchor }
            if (index >= 0) return index
        }
        return top.coerceIn(0, hits.lastIndex.coerceAtLeast(0))
    }
}
