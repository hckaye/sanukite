package app.sanukite

import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Close
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.layout.layout
import androidx.compose.ui.platform.LocalAccessibilityManager
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.delay

/** A line that says what happened, with a button for what can follow, and [other] when there is a choice. */
class Notice(val text: String, val action: String? = null, val other: Pair<String, () -> Unit>? = null, val run: () -> Unit = {})

/** A problem stays until someone closes it. It has a place of its own above or below the page. */
@Composable
internal fun Problems(d: Desk) {
    val color = MaterialTheme.colorScheme
    if (d.problem.isNotEmpty()) Surface(color = color.errorContainer, contentColor = color.onErrorContainer) {
        NoticeLine(d.failure, d.busy, LiveRegionMode.Assertive) { d.problem = "" }
    }
}

/** Where a notice of some [height] begins in a page of [room]: at the lower edge, or above the [line] with the caret when it
 *  would cover that. A page without room above the line keeps the usual place. */
internal fun noticeTop(height: Int, room: Int, line: IntRange?): Int {
    val usual = (room - height).coerceAtLeast(0)
    if (line == null || line.last < usual || line.first > room) return usual
    return (line.first - height).takeIf { it >= 0 } ?: usual
}

/** What leaves by itself lies over the lower edge of the page and does not move it, but not over the line that someone
 *  writes in the [editor]. A screen reader tells both kinds. */
@Composable
internal fun BoxScope.PassingNotices(d: Desk, editor: NativeEditor? = null) {
    val news = d.news
    if (news == null && !d.underway) return
    val color = MaterialTheme.colorScheme
    LaunchedEffect(news, d.underway) { editor?.locateCaret() }
    val place = if (editor == null) Modifier.align(Alignment.BottomCenter) else Modifier.layout { measurable, space ->
        val notice = measurable.measure(space.copy(minWidth = 0, minHeight = 0))
        layout(space.maxWidth, space.maxHeight) {
            notice.place((space.maxWidth - notice.width) / 2, noticeTop(notice.height, space.maxHeight, editor.caretLine))
        }
    }
    Surface(place.padding(12.dp).widthIn(max = 560.dp), shape = MaterialTheme.shapes.medium,
        color = color.surfaceContainerHighest, contentColor = color.onSurface, shadowElevation = 6.dp) {
        Column {
            if (d.attaching) Underway(tr("Attaching…"))
            if (d.makingPdf) Underway(tr("Exporting…"))
            d.exported?.let { (done, all) -> Underway(tr("Exporting vault…"), done, all, d::stopExport) }
            if (news != null) NoticeLine(news, d.busy, LiveRegionMode.Polite) { d.news = null }
        }
    }
}

/** What goes on beside the page, with the number of files where it is known and a way to [stop] it where there is one. */
@Composable
private fun Underway(words: String, done: Int = 0, all: Int = 0, stop: (() -> Unit)? = null) {
    if (all == 0) LinearProgressIndicator(Modifier.fillMaxWidth())
    else LinearProgressIndicator(progress = { done.toFloat() / all }, modifier = Modifier.fillMaxWidth())
    Row(Modifier.fillMaxWidth().padding(horizontal = 12.dp), verticalAlignment = Alignment.CenterVertically) {
        Column(Modifier.weight(1f).padding(vertical = 6.dp)) {
            // A screen reader tells the words once and not every number.
            Text(words, Modifier.semantics { liveRegion = LiveRegionMode.Polite })
            if (all > 0) Text(tr("{0} of {1} files", done, all), style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant)
        }
        if (stop != null) TextButton(stop) { Text(tr("Stop")) }
    }
}

@Composable
private fun NoticeLine(notice: Notice, busy: Boolean, region: LiveRegionMode, close: () -> Unit) {
    Column(Modifier.fillMaxWidth()) {
        Row(Modifier.fillMaxWidth().padding(start = 12.dp), verticalAlignment = Alignment.CenterVertically) {
            Text(notice.text, Modifier.weight(1f).padding(vertical = 6.dp).semantics { liveRegion = region },
                maxLines = 6, overflow = TextOverflow.Ellipsis)
            // What the button does would be lost while something else is still being done.
            if (notice.action != null && notice.other == null)
                TextButton({ close(); notice.run() }, enabled = !busy) { Text(notice.action) }
            Action(tr("Close"), Icons.Default.Close, close)
        }
        // Two of them would leave no room for the words on a phone.
        if (notice.action != null && notice.other != null) Row(Modifier.horizontalScroll(rememberScrollState())) {
            TextButton({ close(); notice.run() }, enabled = !busy) { Text(notice.action) }
            TextButton({ close(); notice.other.second() }, enabled = !busy) { Text(notice.other.first) }
        }
    }
}

/** Takes news away after a while, and later for people who asked Android for more time. The time begins once the app is in
 *  [front], where somebody can read them. */
@Composable
internal fun FadeNews(d: Desk, front: Boolean) {
    val patience = LocalAccessibilityManager.current
    LaunchedEffect(d.news, front) {
        val shown = d.news ?: return@LaunchedEffect
        if (!front) return@LaunchedEffect
        val usual = if (shown.action == null) 6_000L else 12_000L
        delay(patience?.calculateRecommendedTimeoutMillis(usual, containsText = true,
            containsControls = shown.action != null) ?: usual)
        if (d.news === shown) d.news = null
    }
}
