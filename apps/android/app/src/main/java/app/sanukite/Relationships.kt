package app.sanukite

import android.graphics.Paint
import android.graphics.RectF
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.gestures.detectTransformGestures
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.relocation.BringIntoViewRequester
import androidx.compose.foundation.relocation.bringIntoViewRequester
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.ArrowBack
import androidx.compose.material.icons.automirrored.filled.KeyboardArrowRight
import androidx.compose.material.icons.filled.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.graphics.luminance
import androidx.compose.ui.graphics.nativeCanvas
import androidx.compose.ui.graphics.toArgb
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import androidx.compose.ui.window.DialogWindowProvider
import androidx.core.view.WindowCompat
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.delay
import org.json.JSONObject
import kotlin.math.sqrt

internal data class TagCount(val name: String, val count: Int)
internal data class GraphNode(val path: String, val title: String, val x: Float, val y: Float, val degree: Int)
internal class NoteGraph(val nodes: List<GraphNode>, val edges: List<Pair<Int, Int>>, val truncated: Boolean) {
    companion object {
        fun parse(data: JSONObject): NoteGraph {
            val nodes = data.getJSONArray("nodes").objects().map {
                GraphNode(it.getString("path"), it.getString("label"),
                    it.getDouble("x").toFloat(), it.getDouble("y").toFloat(), it.getInt("degree"))
            }
            val edges = data.getJSONArray("edges").objects().map {
                it.getInt("source") to it.getInt("target")
            }.filter { (a, b) -> a in nodes.indices && b in nodes.indices }
            return NoteGraph(nodes, edges, data.getBoolean("truncated"))
        }
    }
}

/** One step up from the page that is shown, or null where there is none. */
internal val LocalStepBack = compositionLocalOf<(() -> Unit)?> { null }

/** The first line of every sheet: the way back, what this is, [more] and the way out. */
@Composable
internal fun PanelTitle(title: String, close: () -> Unit, back: (() -> Unit)? = LocalStepBack.current,
                        more: @Composable () -> Unit = {}) {
    // The signs of the buttons, and not their round places, end where the lines below do.
    Row(Modifier.reach(12.dp).fillMaxWidth().afterContent(), verticalAlignment = Alignment.CenterVertically) {
        if (back != null) Action(tr("Back"), Icons.AutoMirrored.Filled.ArrowBack, back)
        Text(title, Modifier.weight(1f).padding(start = if (back == null) 12.dp else 4.dp).semantics { heading() },
            maxLines = 2, overflow = TextOverflow.Ellipsis,
            style = if (largeText()) MaterialTheme.typography.titleMedium else MaterialTheme.typography.titleLarge)
        more()
        Action(tr("Close"), Icons.Default.Close, close)
    }
}

@Composable
internal fun SearchBox(label: String, query: String, change: (String) -> Unit) {
    val focus = LocalFocusManager.current
    OutlinedTextField(query, change, modifier = Modifier.fillMaxWidth().padding(vertical = 4.dp).field(), singleLine = true,
        placeholder = { FieldName(label) }, leadingIcon = { Icon(Icons.Default.Search, label) }, shape = MaterialTheme.shapes.medium,
        trailingIcon = { if (query.isNotEmpty()) Action(tr("Clear search"), Icons.Default.Close) { change("") } },
        keyboardOptions = KeyboardOptions(imeAction = ImeAction.Search),
        keyboardActions = KeyboardActions(onSearch = { focus.clearFocus() }))
}

@Composable
private fun <T : Any> ColumnScope.IndexResults(
    d: Desk, query: String, filters: Any? = null, load: suspend () -> T, body: @Composable ColumnScope.(T) -> Unit
) {
    key(d.vaultName) {
        var retry by remember { mutableIntStateOf(0) }
        // What was found before stays until the next answer.
        var result by remember { mutableStateOf<T?>(null) }
        var error by remember { mutableStateOf<String?>(null) }
        LaunchedEffect(d.indexing, query, filters, retry) {
            if (d.indexing) return@LaunchedEffect
            if (query.isNotEmpty()) delay(100)
            try { result = load(); error = null }
            catch (cancel: CancellationException) { throw cancel }
            catch (e: Exception) { error = e.forDisplay() }
        }
        val ready = result
        when {
            error != null -> {
                Text(error.orEmpty(), color = MaterialTheme.colorScheme.error)
                TextButton({ retry++ }) { Text(tr("Retry")) }
            }
            ready != null -> body(ready)
            else -> LinearProgressIndicator(Modifier.fillMaxWidth())
        }
    }
}

/** Words of another note, with those that were found in bold. */
internal fun sentence(lead: String, name: String, tail: String) = buildAnnotatedString {
    append(lead)
    withStyle(SpanStyle(fontWeight = FontWeight.Bold)) { append(name) }
    append(tail)
}

/** A sentence of another note. It opens the note at these words. */
@Composable
private fun Mention(lead: String, name: String, tail: String, open: () -> Unit) {
    Text(sentence(lead, name, tail), Modifier.fillMaxWidth().clickable(onClick = open)
        .heightIn(min = 48.dp).padding(start = 14.dp, top = 8.dp, bottom = 8.dp),
        maxLines = 4, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.bodyMedium,
        color = MaterialTheme.colorScheme.onSurfaceVariant)
}

@Composable
internal fun Backlinks(d: Desk, checked: (() -> Unit) -> Unit) {
    val found = d.backlinks
    Header(tr("Backlinks ({0})", found.notes))
    found.byNote.forEach { (path, sentences) ->
        val note = Entry(path)
        Item(note.title, note.parent, newTab = { checked { d.go(path) } }) { checked { d.visit(path) } }
        sentences.forEach { Mention(it.lead, it.name, it.tail) { checked { d.visit(path, mention = it.hit) } } }
    }
    if (found.next != null) TextButton(d::moreBacklinks) { Text(tr("Show more")) }
}

@OptIn(ExperimentalFoundationApi::class)
@Composable
internal fun UnlinkedMentions(d: Desk, checked: (() -> Unit) -> Unit) {
    if (d.note.version.isEmpty()) return
    val path = d.note.path
    var expanded by remember(d.vaultName, path) { mutableStateOf(false) }
    val state = if (expanded) tr("Expanded") else tr("Collapsed")
    val place = remember { BringIntoViewRequester() }
    LaunchedEffect(d.mentionsAsked) { if (d.mentionsAsked) expanded = true }
    Column {
        Row(Modifier.fillMaxWidth().bringIntoViewRequester(place).heightIn(min = 48.dp).clickable { expanded = !expanded }
            .semantics { stateDescription = state }, verticalAlignment = Alignment.CenterVertically) {
            Icon(if (expanded) Icons.Default.KeyboardArrowDown else Icons.AutoMirrored.Filled.KeyboardArrowRight, null)
            Text(tr("Unlinked mentions"), style = MaterialTheme.typography.titleMedium)
        }
        if (expanded) key(d.vaultName, path, d.note.version) {
            var page by remember { mutableStateOf(SearchPage.first) }
            IndexResults(d, "", page, load = { d.mentions(path, page) }) { result ->
                val next = page.following(result)
                val previous = page.previous
                LaunchedEffect(d.mentionsAsked) {
                    if (!d.mentionsAsked) return@LaunchedEffect
                    withFrameNanos { }
                    // More than fits, so that the title goes to the top and what was found is below it.
                    place.bringIntoView(Rect(0f, 0f, 1f, 100_000f))
                    d.mentionsAsked = false
                }
                if (result.items.isEmpty()) EmptyPlace(tr("No results"))
                if (previous != null || next != null) {
                    Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                        TextButton({ previous?.let { page = it } }, enabled = previous != null) { Text(tr("Previous")) }
                        Text(page.range(result.items.size), Modifier.weight(1f), style = MaterialTheme.typography.labelSmall)
                        TextButton({ next?.let { page = it } }, enabled = next != null) { Text(tr("Next")) }
                    }
                }
                result.items.forEach { hit ->
                    fun open(found: Hit?) = checked { if (d.note.path == path) d.visit(hit.path, mention = found) }
                    val note = Entry(hit.path)
                    Item(note.title, note.parent, newTab = { checked { d.go(hit.path) } }) { open(null) }
                    if (hit.snippet.isNotBlank()) Mention(hit.lead, hit.name, hit.tail) { open(hit) }
                }
            }
        }
    }
}

@Composable
internal fun ColumnScope.Tags(d: Desk) {
    var query by rememberSaveable { mutableStateOf("") }
    PanelTitle(tr("Tags"), d::closePanel)
    SearchBox(tr("Search tags"), query) { query = it }
    IndexResults(d, query, load = { query to d.tags(query.trim().removePrefix("#")) }) { (asked, tags) ->
        if (tags.isEmpty()) EmptyPlace(if (asked.isBlank()) tr("No tags yet. Write #tag in a note, and it appears here.") else tr("No results"),
            Modifier.weight(1f).fillMaxWidth())
        else LazyColumn(Modifier.weight(1f)) {
            items(tags, key = { it.name }) { tag ->
                Row(Modifier.fillMaxWidth().clickable { d.showNotes(false, "tag:#" + tag.name) }
                    .heightIn(min = 48.dp), verticalAlignment = Alignment.CenterVertically) {
                    Text("#" + tag.name, Modifier.weight(1f), overflow = TextOverflow.Ellipsis, maxLines = 2)
                    Text(tag.count.toString(), color = MaterialTheme.colorScheme.onSurfaceVariant)
                }
            }
        }
    }
}

/** A window over the whole screen has its own bars. Their signs take the colour that can be read on the page. */
@Composable
private fun BarsOverPage() {
    val view = LocalView.current
    val light = MaterialTheme.colorScheme.surface.luminance() > .5f
    SideEffect {
        val window = (view.parent as? DialogWindowProvider)?.window ?: return@SideEffect
        WindowCompat.getInsetsController(window, view).apply {
            isAppearanceLightStatusBars = light
            isAppearanceLightNavigationBars = light
        }
    }
}

@Composable
internal fun GraphPanel(d: Desk) {
    var query by rememberSaveable { mutableStateOf("") }
    var local by rememberSaveable { mutableStateOf(false) }
    var depth by rememberSaveable { mutableIntStateOf(1) }
    var orphans by rememberSaveable { mutableStateOf(true) }
    var list by rememberSaveable { mutableStateOf(false) }
    val center = d.note.path.takeIf { local && d.note.version.isNotEmpty() }
    // The graph owns vertical pan gestures, which would otherwise dismiss a bottom sheet.
    Dialog(onDismissRequest = d::leavePanel, properties = DialogProperties(usePlatformDefaultWidth = false, decorFitsSystemWindows = false)) {
        BarsOverPage()
        Surface(Modifier.fillMaxSize()) {
            Box(Modifier.safeDrawingPadding()) {
                ContentFirst(Panel.GRAPH, Modifier.imePadding().padding(horizontal = 20.dp)) {
                    PanelTitle(tr("Graph"), d::closePanel, if (d.trail.isEmpty()) null else d::leavePanel)
                    SearchBox(tr("Search notes"), query) { query = it }
                    val row = rememberScrollState()
                    Row(Modifier.fades(row, MaterialTheme.colorScheme.surface, across = true).horizontalScroll(row),
                        horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        Chip(!local, { local = false }, tr("All notes"))
                        if (d.note.version.isNotEmpty()) {
                            Chip(local, { local = true }, tr("Current note"))
                        }
                        if (center == null) Chip(orphans, { orphans = !orphans }, tr("Unlinked notes"))
                        else TextButton({ depth = depth % 3 + 1 }) { Text(tr("Depth {0}", depth)) }
                    }
                    Problems(d)
                    IndexResults(d, query, Triple(center, depth, orphans),
                        load = { d.graph(query.trim(), center, depth, center != null || orphans) }) { graph ->
                        if (graph.truncated) Text(tr("Showing {0} notes", graph.nodes.size),
                            style = MaterialTheme.typography.bodySmall)
                        if (graph.nodes.isEmpty()) EmptyPlace(tr("No results"), Modifier.weight(1f).fillMaxWidth())
                        else {
                            if (list) LazyColumn(Modifier.weight(1f)) {
                                items(graph.nodes, key = { it.path }) { node ->
                                    Item(node.title, Entry(node.path).parent, newTab = { d.go(node.path) }) { d.visit(node.path) }
                                }
                            } else GraphCanvas(graph, d.note.path) { d.visit(it) }
                            Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                                Text(tr("Notes: {0} · Links: {1}", graph.nodes.size, graph.edges.size),
                                    Modifier.weight(1f), style = MaterialTheme.typography.bodySmall)
                                TextButton({ list = !list }) { Text(if (list) tr("Graph") else tr("List")) }
                            }
                        }
                    }
                }
                PassingNotices(d)
            }
        }
    }
}

@Composable
private fun ColumnScope.GraphCanvas(graph: NoteGraph, current: String, open: (String) -> Unit) {
    val colors = MaterialTheme.colorScheme
    var bounds by remember { mutableStateOf(IntSize.Zero) }
    var scale by remember(bounds, graph) { mutableFloatStateOf(1f) }
    var pan by remember(bounds, graph) { mutableStateOf(Offset.Zero) }
    val center = Offset(bounds.width / 2f, bounds.height / 2f)
    fun transform(pivot: Offset, movement: Offset, zoom: Float) {
        val next = (scale * zoom).coerceIn(1f, 8f)
        val moved = (pan + center - pivot) * (next / scale) + pivot - center + movement
        val limit = center * (next - 1f)
        pan = Offset(moved.x.coerceIn(-limit.x, limit.x), moved.y.coerceIn(-limit.y, limit.y))
        scale = next
    }
    fun point(node: GraphNode): Offset = center + pan + Offset(
        (node.x - .5f) * bounds.width, (node.y - .5f) * bounds.height) * (.84f * scale)
    val labels = remember(graph, current) {
        graph.nodes.sortedWith(compareByDescending<GraphNode> { it.path == current }.thenByDescending { it.degree })
    }
    val paint = remember { Paint(Paint.ANTI_ALIAS_FLAG).apply { textAlign = Paint.Align.CENTER } }
    val title = tr("Graph")
    Canvas(Modifier.weight(1f).fillMaxWidth().clipToBounds().background(colors.surfaceContainerLow, MaterialTheme.shapes.medium)
        .semantics { contentDescription = title }.onSizeChanged { bounds = it }
        .pointerInput(graph, bounds) {
            detectTransformGestures { at, delta, zoom, _ -> transform(at, delta, zoom) }
        }.pointerInput(graph, bounds) {
            detectTapGestures { tap ->
                val nearest = graph.nodes.minByOrNull { (point(it) - tap).getDistanceSquared() }
                if (nearest != null && (point(nearest) - tap).getDistance() <= 24.dp.toPx()) open(nearest.path)
            }
        }) {
        val points = graph.nodes.map(::point)
        graph.edges.forEach { (a, b) -> drawLine(colors.outline, points[a], points[b], 1.dp.toPx()) }
        fun radius(node: GraphNode) = (5f + sqrt(node.degree.toFloat()).coerceAtMost(9f)).dp.toPx()
        for (node in graph.nodes) drawCircle(if (node.path == current) colors.primary else colors.secondary,
            radius(node), point(node))
        paint.color = colors.onSurface.toArgb()
        paint.textSize = 12.sp.toPx()
        val placed = mutableListOf<RectF>()
        for (node in labels) {
            val at = point(node)
            if (at.x !in 0f..size.width || at.y !in 0f..size.height) continue
            val count = paint.breakText(node.title, true, size.width * .55f, null)
            val name = if (count < node.title.length) node.title.take(count) + "…" else node.title
            val half = paint.measureText(name) / 2 + 3.dp.toPx()
            if (size.width < half * 2) continue
            val x = at.x.coerceIn(half, size.width - half)
            val y = at.y + radius(node) + 3.dp.toPx() - paint.ascent()
            val box = RectF(x - half, y + paint.ascent(), x + half, y + paint.descent())
            if (box.bottom > size.height || placed.any { RectF.intersects(it, box) }) continue
            placed.add(box)
            drawContext.canvas.nativeCanvas.drawText(name, x, y, paint)
        }
    }
    Row(Modifier.align(Alignment.CenterHorizontally), verticalAlignment = Alignment.CenterVertically) {
        IconButton({ transform(center, Offset.Zero, .67f) }, enabled = scale > 1f,
            modifier = Modifier.semantics { contentDescription = tr("Zoom out") }) { Text("−", fontSize = 22.sp) }
        TextButton({ scale = 1f; pan = Offset.Zero }, modifier = Modifier.semantics { contentDescription = tr("Reset zoom") }) {
            Text((scale * 100).toInt().toString() + "%")
        }
        IconButton({ transform(center, Offset.Zero, 1.5f) }, enabled = scale < 8f) {
            Icon(Icons.Default.Add, tr("Zoom in"))
        }
    }
}
