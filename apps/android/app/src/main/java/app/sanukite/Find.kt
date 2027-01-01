package app.sanukite

import java.util.concurrent.Executors
import java.util.regex.Matcher
import java.util.regex.Pattern
import java.util.regex.PatternSyntaxException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.asCoroutineDispatcher
import kotlinx.coroutines.async
import kotlinx.coroutines.withTimeoutOrNull

/** What to look for in the open note. */
internal data class TextQuery(val term: String, val matchCase: Boolean = false, val words: Boolean = false,
                              val regex: Boolean = false)

/** A match with its place among all of them. [previous] and [next] are where its neighbours start. */
internal data class TextMatch(val start: Int, val number: Int, val count: Int, val previous: Int, val next: Int, val end: Int)

/** The result of a search, or why there is none. */
internal class Found<T>(val value: T? = null, val problem: String = "")

/** A combining mark belongs to the letter before it. */
private fun wordAt(text: String, at: Int): Boolean {
    if (at !in text.indices) return false
    val point = if (text[at].isLowSurrogate() && at > 0) text.codePointAt(at - 1) else text.codePointAt(at)
    return Character.isLetterOrDigit(point) || when (Character.getType(point).toByte()) {
        Character.CONNECTOR_PUNCTUATION, Character.NON_SPACING_MARK, Character.COMBINING_SPACING_MARK -> true
        else -> false
    }
}

/** Visits every match in order until [visit] returns false. The matcher is there for a regular expression only. */
private fun scan(text: String, query: TextQuery, visit: (Int, Int, Matcher?) -> Boolean) {
    if (query.term.isEmpty()) return
    // Half a character is no match, and neither is a part of a word when whole words are wanted.
    fun edge(at: Int) = at == 0 || at == text.length || !text[at].isLowSurrogate()
    fun fits(start: Int, end: Int) = edge(start) && edge(end) &&
        (!query.words || !wordAt(text, start - 1) && !wordAt(text, end))
    if (query.regex) {
        val flags = if (query.matchCase) 0 else Pattern.CASE_INSENSITIVE or Pattern.UNICODE_CASE
        val matcher = Pattern.compile(query.term, Pattern.MULTILINE or flags).matcher(text)
        while (matcher.find()) if (fits(matcher.start(), matcher.end()) && !visit(matcher.start(), matcher.end(), matcher)) return
        return
    }
    var at = text.indexOf(query.term, 0, !query.matchCase)
    while (at >= 0) {
        val end = at + query.term.length
        if (fits(at, end) && !visit(at, end, null)) return
        at = text.indexOf(query.term, end, !query.matchCase)
    }
}

/** Keep only the two neighbouring offsets even when a large note has millions of matches. */
internal fun findText(text: String, query: TextQuery, from: Int): TextMatch? {
    var first = -1
    var firstEnd = -1
    var second = -1
    var last = -1
    var start = -1
    var end = -1
    var previous = -1
    var next = -1
    var count = 0
    var number = 0
    scan(text, query) { at, to, _ ->
        count++
        if (count == 1) { first = at; firstEnd = to } else if (count == 2) second = at
        if (start < 0 && at >= from) {
            start = at
            end = to
            number = count
            previous = last
        } else if (start >= 0 && next < 0) next = at
        last = at
        true
    }
    if (count == 0) return null
    if (start < 0) return TextMatch(first, 1, count, last, if (second < 0) first else second, firstEnd)
    return TextMatch(start, number, count, if (previous < 0) last else previous, if (next < 0) first else next, end)
}

/** Puts the groups of a match in the place of `$1`, `${name}` and `$&`. Everything else stays as it was typed. */
private fun expand(value: String, match: Matcher?): String {
    if (match == null || '$' !in value) return value
    return Regex("\\$(?:(\\$)|(&)|(\\d{1,2})|\\{(\\w+)\\})").replace(value) { part ->
        val (dollar, whole, number, name) = part.destructured
        val group = number.ifEmpty { name }
        when {
            dollar.isNotEmpty() -> "$"
            whole.isNotEmpty() -> match.group()
            group.all { it in '0'..'9' } -> if (group.toInt() <= match.groupCount()) match.group(group.toInt()).orEmpty() else part.value
            else -> try { match.group(group).orEmpty() } catch (_: IllegalArgumentException) { part.value }
        }
    }
}

/** What takes the place of the match that begins at [start]. */
internal fun replacementAt(text: String, query: TextQuery, start: Int, value: String): String? {
    var result: String? = null
    scan(text, query) { at, _, match ->
        if (at == start) result = expand(value, match)
        at < start
    }
    return result
}

/** The text with every match replaced, or null when it has more than [limit] characters. */
internal fun replaceEvery(text: String, query: TextQuery, value: String, limit: Int): String? =
    replaceEvery(text, query, value, limit, emptyList())?.first

/** The same, and where the [places] of the text are in the new one. */
internal fun replaceEvery(text: String, query: TextQuery, value: String, limit: Int, places: List<Int>): Pair<String, List<Int>>? {
    val result = StringBuilder()
    val moved = places.toMutableList()
    var copied = 0
    var fits = true
    scan(text, query) { start, end, match ->
        val inserted = expand(value, match)
        fits = result.length + (start - copied).toLong() + inserted.length <= limit
        if (fits) {
            for ((i, place) in places.withIndex()) if (place > start) {
                // A place inside a match stays inside what takes its place.
                moved[i] = if (place >= end) moved[i] + inserted.length - (end - start)
                    else result.length + start - copied + minOf(place - start, inserted.length)
            }
            result.append(text, copied, start).append(inserted)
            copied = end
        }
        fits
    }
    if (!fits || result.length + (text.length - copied).toLong() > limit) return null
    return result.append(text, copied, text.length).toString() to moved
}

/** One thread for all searches. Nothing can stop a regular expression that takes too long, so the app goes on
 *  without its result, and the next search waits for the thread no longer than for its own work. */
private val searches by lazy {
    CoroutineScope(SupervisorJob() + Executors.newSingleThreadExecutor { work ->
        Thread(work, "find").apply { isDaemon = true }
    }.asCoroutineDispatcher())
}

internal suspend fun <T> searchText(work: () -> T): Found<T> {
    val search = searches.async {
        try { Found(work()) }
        catch (_: PatternSyntaxException) { Found(problem = tr("Invalid regex")) }
        catch (_: StackOverflowError) { Found(problem = tr("Search timed out")) }
    }
    // A search that has not begun yet is left out.
    try { return withTimeoutOrNull(3_000) { search.await() } ?: Found(problem = tr("Search timed out")) }
    finally { search.cancel() }
}
