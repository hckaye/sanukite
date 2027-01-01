package app.sanukite

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.background
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.CancellationException
import org.json.JSONObject
import java.text.DateFormat
import java.util.Date

/** An earlier text of a note: a version of this device, or a [draft] that was not saved. */
class Version(val path: String, val text: String, private val until: Long = 0, val draft: String? = null) {
    constructor(path: String, data: JSONObject) : this(data.optString("path", path), data.getString("text"),
        data.optLong("until"), if (data.has("path")) data.getString("id") else null)
    fun title(dates: DateFormat) = when {
        draft != null -> tr("Not saved · {0}", Entry(path).title)
        until > 0 -> tr("Until {0}", dates.format(Date(until * 1000)))
        else -> tr("Earlier version")
    }
    /** The first line that says something. The properties at the top are the same in most versions. */
    val start: String get() {
        val body = if (text.startsWith("---\n")) text.substringAfter("\n---\n", text) else text
        return body.lineSequence().firstOrNull { it.isNotBlank() }.orEmpty().trim().take(200)
    }
}

/** Two texts line by line, as the core compares them for every client. */
class Comparison(data: JSONObject) {
    val summary: String = data.getString("summary")
    val legend: String = data.optString("legend")
    val rows = data.getJSONArray("rows").objects().map { it.getString("kind") to it.getString("text") }
}

/** The mark says what became of a line, and the colour repeats it. */
@Composable
private fun DifferenceRow(kind: String, text: String) {
    val mark = when (kind) { "local" -> "− "; "remote" -> "+ "; "gap" -> "⋯ "; else -> "   " }
    val back = when (kind) {
        "local" -> Color(0x3CD6781E)
        "remote" -> Color(0x3C288CDC)
        else -> Color.Transparent
    }
    Text(mark + remember(text) { shownLine(text) }, Modifier.fillMaxWidth().background(back).padding(horizontal = 10.dp, vertical = 2.dp),
        style = if (kind == "gap") MaterialTheme.typography.bodySmall else MaterialTheme.typography.bodyMedium)
}

/** Shows all lines of something long, or folds it again. */
@Composable
internal fun FoldLines(whole: Boolean, lines: Int, change: (Boolean) -> Unit) =
    TextButton({ change(!whole) }) { Text(if (whole) tr("Collapse") else tr("Show all lines ({0})", lines)) }

/** A comparison between other things that scroll. One with more than [most] lines starts folded. */
@Composable
internal fun Differences(compare: Comparison, most: Int = 60) {
    Text(compare.summary, fontWeight = FontWeight.Bold)
    if (compare.rows.isEmpty()) return
    if (compare.legend.isNotEmpty()) Text(compare.legend, style = MaterialTheme.typography.bodySmall)
    var whole by rememberSaveable(compare) { mutableStateOf(false) }
    SelectionContainer {
        Column(Modifier.fillMaxWidth().background(MaterialTheme.colorScheme.surfaceContainer)) {
            for ((kind, text) in if (whole) compare.rows else compare.rows.take(most)) DifferenceRow(kind, text)
        }
    }
    if (compare.rows.size > most) FoldLines(whole, compare.rows.size) { whole = it }
}

/** What a suggested change does to a text. */
@Composable
internal fun Changes(d: Desk, before: String, after: String) {
    var change by remember(before, after) { mutableStateOf<Comparison?>(null) }
    var failure by remember(before, after) { mutableStateOf("") }
    LaunchedEffect(before, after) {
        try { change = d.compare(before, after) }
        catch (cancel: CancellationException) { throw cancel }
        catch (e: Exception) { failure = e.forDisplay("Couldn’t load.") }
    }
    val found = change
    if (found != null) Differences(found)
    else if (failure.isNotEmpty()) Text(failure, color = MaterialTheme.colorScheme.error)
    else LinearProgressIndicator(Modifier.fillMaxWidth())
}

/** Drafts and versions by date. One that is chosen shows what returning to it changes. */
@Composable
internal fun ColumnScope.History(d: Desk) {
    var chosen by remember { mutableStateOf<Version?>(null) }
    val dates = remember(Messages.language) {
        DateFormat.getDateTimeInstance(DateFormat.MEDIUM, DateFormat.SHORT, Messages.locale)
    }
    val version = chosen
    if (version != null) {
        VersionDetails(d, version, version.title(dates)) { chosen = null }
        return
    }
    PanelTitle(tr("Drafts and history"), d::closePanel)
    if (d.hasSyncHistory) Item(tr("Sanukite Sync history")) { d.panel = Panel.SYNC_HISTORY }
    if (d.versions.isEmpty()) EmptyPlace(tr("No earlier versions yet. They are kept as you write."), Modifier.weight(1f).fillMaxWidth())
    else LazyColumn(Modifier.weight(1f)) {
        items(d.versions) { item ->
            Item(item.title(dates), item.start) { chosen = item }
            HorizontalDivider()
        }
        d.olderThan?.let { last ->
            item { TextButton({ d.recoveries(last) }) { Text(tr("Load earlier versions")) } }
        }
    }
}

@Composable
private fun ColumnScope.VersionDetails(d: Desk, version: Version, title: String, back: () -> Unit) {
    var now by remember { mutableStateOf<Note?>(null) }
    var change by remember { mutableStateOf<Comparison?>(null) }
    var loading by remember { mutableStateOf(true) }
    var whole by remember { mutableStateOf(false) }
    LaunchedEffect(Unit) {
        try {
            now = d.existing(version.path)
            change = now?.let { d.compare(it.text, version.text) }
        } catch (cancel: CancellationException) { throw cancel }
        catch (e: Exception) { d.problem = e.forDisplay("Couldn’t load.") }
        finally { loading = false }
    }
    BackHandler { back() }
    PanelTitle(title, d::closePanel, back)
    Text(noteName(version.path), style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
    if (loading || d.busy) LinearProgressIndicator(Modifier.fillMaxWidth())
    Row(Modifier.horizontalScroll(rememberScrollState()), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        Button({ d.returnTo(version) }, enabled = !d.busy && now.let { it != null && it.text != version.text }) {
            Text(tr("Return to this version"))
        }
        TextButton({ d.copyRecovery(version.text, version.draft) }, enabled = !d.busy) { Text(tr("Save as another note")) }
    }
    val rows = change
    if (rows != null) Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        Chip(!whole, { whole = false }, tr("What restoring would change"))
        Chip(whole, { whole = true }, tr("Full text"))
    }
    if (rows != null && !whole) Text(rows.summary, Modifier.padding(vertical = 6.dp), fontWeight = FontWeight.Bold)
    val lines = remember(version) { version.text.ifEmpty { tr("(empty note)") }.lines() }
    if (!loading) SelectionContainer(Modifier.weight(1f)) {
        LazyColumn(Modifier.fillMaxSize().background(MaterialTheme.colorScheme.surfaceContainer)) {
            if (rows != null && !whole) items(rows.rows) { (kind, text) -> DifferenceRow(kind, text) }
            else items(lines) { DifferenceRow("", it) }
        }
    }
}
