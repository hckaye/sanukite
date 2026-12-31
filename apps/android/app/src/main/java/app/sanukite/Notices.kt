package app.sanukite

import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Close
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalAccessibilityManager
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.delay

/** A line that says what happened, with a button for what can follow. */
class Notice(val text: String, val action: String? = null, val run: () -> Unit = {})

/** A problem stays until someone closes it. News leaves by itself. A screen reader tells both. */
@Composable
internal fun Notices(d: Desk) {
    val color = MaterialTheme.colorScheme
    if (d.problem.isNotEmpty()) NoticeLine(d.failure, color.errorContainer, color.onErrorContainer, LiveRegionMode.Assertive) {
        d.problem = ""
    }
    if (d.attaching) {
        LinearProgressIndicator(Modifier.fillMaxWidth())
        Text(tr("Attaching…"), Modifier.padding(horizontal = 12.dp, vertical = 6.dp)
            .semantics { liveRegion = LiveRegionMode.Polite })
    }
    d.news?.let { NoticeLine(it, color.surfaceContainerHighest, color.onSurface, LiveRegionMode.Polite) { d.news = null } }
}

@Composable
private fun NoticeLine(notice: Notice, back: Color, front: Color, region: LiveRegionMode, close: () -> Unit) {
    Surface(color = back, contentColor = front) {
        Row(Modifier.fillMaxWidth().padding(start = 12.dp), verticalAlignment = Alignment.CenterVertically) {
            Text(notice.text, Modifier.weight(1f).padding(vertical = 6.dp).semantics { liveRegion = region },
                maxLines = 6, overflow = TextOverflow.Ellipsis)
            if (notice.action != null) TextButton({ close(); notice.run() }) { Text(notice.action) }
            Action(tr("Close"), Icons.Default.Close, close)
        }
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
