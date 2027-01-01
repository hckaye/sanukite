package app.sanukite

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.layout.layout
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp

/** The line of the caret in the pixels of the editor, and where the typed name of a link or a tag begins. */
internal data class LinkSpot(val x: Int, val top: Int, val bottom: Int)

/** Where a list of this size goes: under the line, or over it when the keyboard leaves no room. */
internal fun LinkSpot.place(width: Int, height: Int, roomX: Int, roomY: Int, gap: Int): Pair<Int, Int> {
    val left = x.coerceAtMost(roomX - width).coerceAtLeast(0)
    val below = bottom + gap
    val above = top - gap - height
    val y = if (below + height <= roomY || above < 0 && roomY - below >= top) below else above.coerceAtLeast(0)
    return left to y
}

/** The candidates next to the caret. The editor keeps the focus and the keyboard. */
@Composable
internal fun LinkSuggestions(d: Desk, editor: NativeEditor) {
    LaunchedEffect(d.matching) { editor.locateLink() }
    val spot = editor.linkSpot ?: return
    val color = MaterialTheme.colorScheme
    Surface(Modifier.layout { measurable, constraints ->
        val gap = 4.dp.roundToPx()
        val room = maxOf(spot.top, constraints.maxHeight - spot.bottom) - gap
        val list = measurable.measure(constraints.copy(minWidth = 0, minHeight = 0,
            maxHeight = room.coerceIn(0, constraints.maxHeight)))
        val (x, y) = spot.place(list.width, list.height, constraints.maxWidth, constraints.maxHeight, gap)
        layout(constraints.maxWidth, constraints.maxHeight) { list.place(x, y) }
    }, shape = RoundedCornerShape(10.dp), color = color.surfaceContainerHigh, shadowElevation = 6.dp) {
        val title = tr(if (d.matchingFor?.tag == true) "Tag suggestions" else "Link suggestions")
        Column(Modifier.widthIn(min = 160.dp, max = 320.dp).heightIn(max = 248.dp).width(IntrinsicSize.Max)
            .semantics { contentDescription = title }.verticalScroll(rememberScrollState()).padding(4.dp)) {
            d.matching.forEachIndexed { index, candidate ->
                val active = index == d.matchingIndex
                Row(Modifier.fillMaxWidth().clip(RoundedCornerShape(7.dp))
                    .background(if (active) color.secondaryContainer else color.surfaceContainerHigh)
                    .clickable { editor.complete(candidate) }.semantics { selected = active }
                    .heightIn(min = 48.dp).padding(horizontal = 12.dp),
                    verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(14.dp)) {
                    Text(candidate.label, Modifier.weight(1f), maxLines = 1, overflow = TextOverflow.Ellipsis)
                    // The folder or the note tells candidates of the same name apart. A tag has its count there.
                    if (candidate.detail.isNotEmpty()) Text(candidate.detail, Modifier.widthIn(max = 130.dp), maxLines = 1,
                        overflow = TextOverflow.Ellipsis, color = color.onSurfaceVariant, style = MaterialTheme.typography.bodySmall)
                }
            }
        }
    }
}
