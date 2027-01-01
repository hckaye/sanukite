package app.sanukite

import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.ScrollableState
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.focus.FocusDirection
import androidx.compose.ui.focus.focusProperties
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.input.InputMode
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.layout
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.platform.LocalInputModeManager
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.onClick
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp

/* What all sheets and lists share: the handle, the first focus, the edges that lines begin at, and fields. */

/** Letters are so large that two things no longer fit beside each other. */
@Composable internal fun largeText() = LocalDensity.current.fontScale > 1.3f

/** What this holds becomes wider than its place by [side] on both sides. So the words of a marked row and the signs of round
 *  buttons begin where the lines around them do. */
internal fun Modifier.reach(side: Dp) = layout { measurable, space ->
    val more = if (space.hasBoundedWidth) side.roundToPx() else 0
    val wide = measurable.measure(space.copy(minWidth = space.minWidth + 2 * more, maxWidth = space.maxWidth + 2 * more))
    layout(wide.width - 2 * more, wide.height) { wide.place(-more, 0) }
}

/** Shows that a list goes on at an edge: its last part there fades into the [ground]. */
internal fun Modifier.fades(list: ScrollableState, ground: Color, across: Boolean = false) = drawWithContent {
    drawContent()
    val depth = 28.dp.toPx()
    val clear = ground.copy(alpha = 0f)
    val part = if (across) Size(depth, size.height) else Size(size.width, depth)
    fun edge(from: Float, colors: List<Color>) = if (across)
        drawRect(Brush.horizontalGradient(colors, from, from + depth), Offset(from, 0f), part)
        else drawRect(Brush.verticalGradient(colors, from, from + depth), Offset(0f, from), part)
    if (list.canScrollBackward) edge(0f, listOf(ground, clear))
    if (list.canScrollForward) edge((if (across) size.width else size.height) - depth, listOf(clear, ground))
}

/** The bar at the top of a sheet, which a finger pulls down or taps. It says nothing beside itself, and a keyboard passes
 *  it over. A screen reader closes the sheet with it. */
@Composable
internal fun SheetHandle(close: () -> Unit) {
    val name = tr("Close")
    Box(Modifier.fillMaxWidth(), contentAlignment = Alignment.Center) {
        Box(Modifier.size(width = 72.dp, height = 28.dp).pointerInput(close) { detectTapGestures { close() } }
            .semantics {
                contentDescription = name
                role = Role.Button
                onClick(name) { close(); true }
            }, contentAlignment = Alignment.Center) {
            Box(Modifier.size(width = 32.dp, height = 4.dp).background(MaterialTheme.colorScheme.outline, CircleShape))
        }
    }
}

/** False while the buttons of a title leave the first focus to what stands below them. */
private val LocalTitleFocus = compositionLocalOf { true }

/** For the line of buttons at the top of a sheet. */
@Composable internal fun Modifier.afterContent(): Modifier {
    val open = LocalTitleFocus.current
    return focusProperties { canFocus = open }
}

/** Someone who uses a keyboard begins with what is in a [page], its field or its first row, and not with the way out. */
@Composable
internal fun ContentFirst(page: Any, modifier: Modifier = Modifier, content: @Composable ColumnScope.() -> Unit) {
    val keys = LocalInputModeManager.current.inputMode == InputMode.Keyboard
    val focus = LocalFocusManager.current
    var settled by remember(page) { mutableStateOf(!keys) }
    var focused by remember { mutableStateOf(false) }
    LaunchedEffect(page) {
        if (settled) return@LaunchedEffect
        // The rows come a few frames after their page.
        repeat(8) { withFrameNanos { } }
        if (!focused) focus.moveFocus(FocusDirection.Next)
        settled = true
    }
    CompositionLocalProvider(LocalTitleFocus provides settled) {
        Column(modifier.onFocusChanged { focused = it.hasFocus }, content = content)
    }
}

/** The name of a field in its empty place. It keeps to one line, and the sign of the field tells it to a screen reader. */
@Composable
internal fun FieldName(label: String) =
    Text(label, Modifier.clearAndSetSemantics { }, maxLines = 1, overflow = TextOverflow.Ellipsis)

/** A screen reader tells the sign of a field together with its text. */
internal fun Modifier.field() = semantics(mergeDescendants = true) { }
