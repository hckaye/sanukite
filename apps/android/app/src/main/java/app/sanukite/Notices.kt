package app.sanukite

import androidx.compose.foundation.layout.*
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Close
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalAccessibilityManager
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.delay

/** A line that says what happened, with a button for what can follow. */
class Notice(val text: String, val action: String? = null, val run: () -> Unit = {})

/** A problem stays until someone closes it. It has a place of its own above or below the page. */
@Composable
internal fun Problems(d: Desk) {
    val color = MaterialTheme.colorScheme
    if (d.problem.isNotEmpty()) Surface(color = color.errorContainer, contentColor = color.onErrorContainer) {
        NoticeLine(d.failure, d.busy, LiveRegionMode.Assertive) { d.problem = "" }
    }
}

/** What leaves by itself lies over the lower edge of the page and does not move it. A screen reader tells both kinds. */
@Composable
internal fun BoxScope.PassingNotices(d: Desk) {
    val news = d.news
    if (news == null && !d.attaching) return
    val color = MaterialTheme.colorScheme
    Surface(Modifier.align(Alignment.BottomCenter).padding(12.dp).widthIn(max = 560.dp), shape = MaterialTheme.shapes.medium,
        color = color.surfaceContainerHighest, contentColor = color.onSurface, shadowElevation = 6.dp) {
        Column {
            if (d.attaching) {
                LinearProgressIndicator(Modifier.fillMaxWidth())
                Text(tr("Attaching…"), Modifier.padding(horizontal = 12.dp, vertical = 6.dp)
                    .semantics { liveRegion = LiveRegionMode.Polite })
            }
            if (news != null) NoticeLine(news, d.busy, LiveRegionMode.Polite) { d.news = null }
        }
    }
}

@Composable
private fun NoticeLine(notice: Notice, busy: Boolean, region: LiveRegionMode, close: () -> Unit) {
    Row(Modifier.fillMaxWidth().padding(start = 12.dp), verticalAlignment = Alignment.CenterVertically) {
        Text(notice.text, Modifier.weight(1f).padding(vertical = 6.dp).semantics { liveRegion = region },
            maxLines = 6, overflow = TextOverflow.Ellipsis)
        // What the button does would be lost while something else is still being done.
        if (notice.action != null) TextButton({ close(); notice.run() }, enabled = !busy) { Text(notice.action) }
        Action(tr("Close"), Icons.Default.Close, close)
    }
}

/** Takes news away after a while, and later for people who asked Android for more time. */
@Composable
internal fun FadeNews(d: Desk) {
    val patience = LocalAccessibilityManager.current
    LaunchedEffect(d.news) {
        val shown = d.news ?: return@LaunchedEffect
        val usual = if (shown.action == null) 6_000L else 12_000L
        delay(patience?.calculateRecommendedTimeoutMillis(usual, containsText = true,
            containsControls = shown.action != null) ?: usual)
        if (d.news === shown) d.news = null
    }
}
