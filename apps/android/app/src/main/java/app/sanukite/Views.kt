package app.sanukite

import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.layout.*
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Check
import androidx.compose.material.icons.filled.Edit
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.unit.dp
import androidx.compose.ui.viewinterop.AndroidView

/** From this width and height in dp on, the lists stay beside the text. A phone on its side is wide enough, but with
 *  a keyboard no line of the text would remain. */
internal fun isWide(width: Int, height: Int) = width >= 800 && height >= 480

/** The sheets with pages of their own, or with ways to others. */
private val PLACES = setOf(Panel.NOTES, Panel.OUTLINE, Panel.SETTINGS, Panel.VAULT, Panel.SYNC, Panel.ABOUT, Panel.RECOVERY, Panel.AGENT)

/** The sheets behind [to] when it opens from [from]. A sheet that is among them already is a step back. */
internal fun trailTo(trail: List<Panel>, from: Panel, to: Panel): List<Panel> = when {
    from == to -> trail
    from == Panel.CLOSED || to == Panel.CLOSED -> emptyList()
    to in trail -> trail.take(trail.indexOf(to))
    // A page goes on below the review of what it asked for.
    from in PLACES || from == Panel.APP && to == Panel.REVIEW -> trail + from
    else -> trail
}

/** States of the connection that only the person can end. */
internal val NEEDS_PERSON = setOf("Needs attention", "Sign in again", "Reconnect folder", "Check connection", "Awaiting sync approval")

/** The line under the name of the note. A window without room for more says there how the sync goes, once the note is saved. */
internal fun noteState(d: Desk, wide: Boolean) =
    if (!wide && d.status == "Saved" && (d.linked || d.external)) d.connection else d.status

/** Goes from writing to reading and back. A long press or a right click offers every view. [change] gets null for the first. */
@Composable
internal fun ViewSwitch(d: Desk, change: (Mode?) -> Unit) {
    var menu by remember { mutableStateOf(false) }
    val now = d.mode
    Box(Modifier.size(48.dp).opensMenu(Unit) { menu = true }
        .combinedClickable(role = Role.Button, onLongClickLabel = tr("View"), onLongClick = { menu = true }) { change(null) }
        .semantics { stateDescription = now.title }, contentAlignment = Alignment.Center) {
        // The picture shows where the button leads.
        if (now == Mode.READ) Icon(Icons.Default.Edit, tr("Toggle reading view"))
        else Icon(painterResource(R.drawable.reading), tr("Toggle reading view"))
        DropdownMenu(menu, { menu = false }) {
            for (mode in d.modes) DropdownMenuItem(text = { Text(mode.title) }, onClick = { menu = false; change(mode) },
                trailingIcon = { if (mode == now) Icon(Icons.Default.Check, tr("Selected")) })
        }
    }
}

/** The reading view beside the source. */
@Composable
internal fun ReadingBeside(d: Desk, writer: NativeEditor, show: (NativeEditor) -> Unit) {
    val context = LocalContext.current
    val reader = remember(writer) { NativeEditor(context, d, writer) }
    DisposableEffect(reader) {
        writer.reader = reader
        onDispose { writer.reader = null }
    }
    AndroidView(factory = { reader }, modifier = Modifier.fillMaxSize(), update = show)
}
