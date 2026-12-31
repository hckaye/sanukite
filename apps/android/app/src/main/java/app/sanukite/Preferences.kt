package app.sanukite

import android.app.UiModeManager
import android.content.Context
import android.content.SharedPreferences
import android.graphics.Typeface
import android.graphics.fonts.SystemFonts
import android.os.Build
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import java.io.File

internal const val DEFAULT_SIZE = 17
private const val DEFAULT_SPACING = 15
private val delays = listOf(250, 500, 1000, 2000, 5000)

class EditorPreferences(private val prefs: SharedPreferences) {
    var theme by mutableStateOf(prefs.getString("theme", "system").orEmpty())
        private set
    var font by mutableStateOf(prefs.getString("font", "").orEmpty())
        private set
    var size by mutableIntStateOf(prefs.getInt("size", DEFAULT_SIZE).coerceIn(12, 36))
        private set
    var spacing by mutableIntStateOf(prefs.getInt("spacing", DEFAULT_SPACING).coerceIn(10, 22))
        private set
    var sameFolder by mutableStateOf(prefs.getBoolean("sameFolder", false))
        private set
    var smartLists by mutableStateOf(prefs.getBoolean("smartLists", true))
        private set
    var limitWidth by mutableStateOf(prefs.getBoolean("limitWidth", false))
        private set
    var toolbar by mutableStateOf(prefs.getBoolean("toolbar", true))
        private set
    var saveDelay by mutableIntStateOf(prefs.getInt("saveDelay", delays.first()).takeIf { it in delays } ?: delays.first())
        private set
    var reverse by mutableStateOf(prefs.getBoolean("reverse", false))
        private set
    var sidebar by mutableStateOf(prefs.getBoolean("sidebar", true))
        private set
    var outline by mutableStateOf(prefs.getBoolean("outline", false))
        private set
    var view by mutableStateOf(Mode.entries.firstOrNull { it.name == prefs.getString("view", null) } ?: Mode.LIVE)
        private set

    fun appearance(value: String) { theme = value; prefs.edit().putString("theme", value).apply() }
    fun textFont(value: String) { font = value; prefs.edit().putString("font", value).apply() }
    fun textSize(value: Int) { size = value.coerceIn(12, 36); prefs.edit().putInt("size", size).apply() }
    fun lineHeight(value: Int) { spacing = value.coerceIn(10, 22); prefs.edit().putInt("spacing", spacing).apply() }
    fun location(value: Boolean) { sameFolder = value; prefs.edit().putBoolean("sameFolder", value).apply() }
    fun continueLists(value: Boolean) { smartLists = value; prefs.edit().putBoolean("smartLists", value).apply() }
    fun readableWidth(value: Boolean) { limitWidth = value; prefs.edit().putBoolean("limitWidth", value).apply() }
    fun showToolbar(value: Boolean) { toolbar = value; prefs.edit().putBoolean("toolbar", value).apply() }
    fun autoSave(value: Int) {
        if (value in delays) { saveDelay = value; prefs.edit().putInt("saveDelay", value).apply() }
    }
    fun descending(value: Boolean) { reverse = value; prefs.edit().putBoolean("reverse", value).apply() }
    fun showSidebar(value: Boolean) { sidebar = value; prefs.edit().putBoolean("sidebar", value).apply() }
    fun showOutline(value: Boolean) { outline = value; prefs.edit().putBoolean("outline", value).apply() }
    fun defaultView(value: Mode) { view = value; prefs.edit().putString("view", value.name).apply() }
    fun resetType() {
        textFont("")
        textSize(DEFAULT_SIZE)
        lineHeight(DEFAULT_SPACING)
    }
}

/** Android draws the first moment of a start by itself. It follows the theme of the app from Android 12 on. */
internal fun startInTheme(context: Context, theme: String) {
    if (Build.VERSION.SDK_INT < 31) return
    context.getSystemService(UiModeManager::class.java)?.setApplicationNightMode(when (theme) {
        "light" -> UiModeManager.MODE_NIGHT_NO
        "dark" -> UiModeManager.MODE_NIGHT_YES
        else -> UiModeManager.MODE_NIGHT_AUTO
    })
}

private class FontOption(val key: String, val name: String, val file: File? = null, val index: Int = 0) {
    fun face(): Typeface = if (file != null) {
        Typeface.Builder(file).setTtcIndex(index).setFallback("sans-serif").build() ?: Typeface.DEFAULT
    } else if (key.isEmpty()) Typeface.DEFAULT else Typeface.create(key, Typeface.NORMAL)
}

private val families = listOf(
    FontOption("", "System default"), FontOption("sans-serif", "Sans serif"),
    FontOption("serif", "Serif"), FontOption("monospace", "Monospace"),
    FontOption("sans-serif-condensed", "Condensed"), FontOption("sans-serif-medium", "Medium")
)

// Never treat a preference as a path to open. Resolve it against Android's own list.
private val installedFonts by lazy {
    if (Build.VERSION.SDK_INT < 29) emptyList()
    else runCatching {
        SystemFonts.getAvailableFonts().mapNotNull { font ->
            val file = font.file ?: return@mapNotNull null
            val name = file.nameWithoutExtension
            val locale = font.localeList.toLanguageTags().ifEmpty { font.ttcIndex.toString() }
            val label = if (file.extension.equals("ttc", true)) "$name ($locale)" else name
            FontOption(file.name + "#" + font.ttcIndex, label, file, font.ttcIndex)
        }.distinctBy { it.key }.sortedBy { it.name.lowercase() }
    }.getOrDefault(emptyList())
}

@Composable
internal fun editorTypeface(key: String): Typeface {
    val family = remember(key) { families.find { it.key == key } }
    if (family != null) return remember(key) { family.face() }
    val selected by produceState(Typeface.DEFAULT, key) {
        value = withContext(Dispatchers.IO) {
            installedFonts.firstOrNull { it.key == key }?.face() ?: Typeface.DEFAULT
        }
    }
    return selected
}

@Composable
private fun Section(title: String) {
    HorizontalDivider(color = MaterialTheme.colorScheme.outlineVariant)
    Text(title, color = MaterialTheme.colorScheme.primary, fontWeight = FontWeight.SemiBold,
        style = MaterialTheme.typography.titleSmall, modifier = Modifier.padding(top = 6.dp).semantics { heading() })
}

@Composable
private fun Setting(title: String, value: String, onClick: () -> Unit) {
    Row(Modifier.fillMaxWidth().clickable(onClick = onClick).heightIn(min = 48.dp),
        verticalAlignment = Alignment.CenterVertically) {
        Text(title, Modifier.weight(1f))
        Text(value, Modifier.widthIn(max = 174.dp), maxLines = 2, overflow = TextOverflow.Ellipsis,
            color = MaterialTheme.colorScheme.onSurfaceVariant, style = MaterialTheme.typography.bodyMedium)
        Icon(Icons.Default.ArrowDropDown, null)
    }
}

@Composable
internal fun Choice(title: String, value: String, options: Map<String, String>, change: (String) -> Unit) {
    var expanded by remember { mutableStateOf(false) }
    Box {
        Setting(title, options[value].orEmpty()) { expanded = true }
        DropdownMenu(expanded, { expanded = false }) {
            options.forEach { (key, label) ->
                DropdownMenuItem(text = { Text(label) }, onClick = { expanded = false; change(key) },
                    trailingIcon = { if (key == value) Icon(Icons.Default.Check, null) })
            }
        }
    }
}

@Composable
private fun Stepper(title: String, value: Int, range: IntRange, label: String, set: (Int) -> Unit) {
    Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
        Text(title, Modifier.weight(1f))
        OutlinedIconButton({ set(value - 1) }, enabled = value > range.first,
            modifier = Modifier.semantics { contentDescription = tr("Decrease {0}", title) }) { Text("−", fontSize = 20.sp) }
        Box(Modifier.widthIn(min = 56.dp), contentAlignment = Alignment.Center) {
            Text(label, style = MaterialTheme.typography.bodyLarge)
        }
        OutlinedIconButton({ set(value + 1) }, enabled = value < range.last,
            modifier = Modifier.semantics { contentDescription = tr("Increase {0}", title) }) { Text("+", fontSize = 20.sp) }
    }
}

@Composable
private fun ChooseFont(preferences: EditorPreferences, close: () -> Unit) {
    val fonts by produceState(families) { value = withContext(Dispatchers.IO) { families + installedFonts } }
    var query by remember { mutableStateOf("") }
    AlertDialog(onDismissRequest = close, title = { Text(tr("Text font")) }, text = {
        Column {
            OutlinedTextField(query, { query = it }, label = { Text(tr("Search fonts")) }, singleLine = true)
            LazyColumn(Modifier.fillMaxWidth().heightIn(max = 360.dp)) {
                items(fonts.filter { tr(it.name).contains(query.trim(), ignoreCase = true) }, key = { it.key }) { font ->
                    Row(Modifier.fillMaxWidth().clickable { preferences.textFont(font.key); close() }
                        .heightIn(min = 48.dp), verticalAlignment = Alignment.CenterVertically) {
                        Text(tr(font.name), Modifier.weight(1f))
                        if (font.key == preferences.font) Icon(Icons.Default.Check, tr("Selected"))
                    }
                }
            }
        }
    }, confirmButton = { TextButton(onClick = close) { Text(tr("Cancel")) } })
}

private enum class NoteLocation(val label: String, val fallback: String) {
    DAILY("Daily note folder", "Vault root"),
    INITIAL("Daily note template", "None"),
    TEMPLATES("Template folder", "Automatic")
}

@Composable
private fun EditNoteOptions(d: Desk, close: () -> Unit) {
    var original by remember { mutableStateOf<NoteOptions?>(null) }
    var draft by remember { mutableStateOf(NoteOptions()) }
    var location by remember { mutableStateOf<NoteLocation?>(null) }
    var saving by remember { mutableStateOf(false) }
    var error by remember { mutableStateOf<String?>(null) }
    val scope = rememberCoroutineScope()
    LaunchedEffect(d.vaultName) {
        try {
            draft = d.noteOptions()
            original = draft
        } catch (cancel: CancellationException) { throw cancel }
        catch (failure: Exception) { error = failure.forDisplay() }
    }
    val pick = location
    if (pick != null) {
        val notes = pick == NoteLocation.INITIAL
        val choices = if (notes) d.notePaths else d.folderPaths
        PathPicker(tr(pick.label), listOf("") + choices, tr(pick.fallback), { location = null }, notes) { path ->
            draft = when (pick) {
                NoteLocation.DAILY -> draft.copy(dailyFolder = path)
                NoteLocation.INITIAL -> draft.copy(dailyTemplate = path)
                NoteLocation.TEMPLATES -> draft.copy(templateFolder = path)
            }
            error = null
        }
        return
    }
    AlertDialog(onDismissRequest = { if (!saving) close() },
        title = { Text(tr("Daily notes and templates")) }, text = {
            Column(Modifier.verticalScroll(rememberScrollState())) {
                error?.let { Text(it, color = MaterialTheme.colorScheme.error) }
                if (saving || original == null && error == null) LinearProgressIndicator(Modifier.fillMaxWidth())
                if (original != null && !saving) {
                    @Composable fun path(field: NoteLocation, value: String) {
                        Setting(tr(field.label), value.ifEmpty { tr(field.fallback) }) { location = field }
                    }
                    path(NoteLocation.DAILY, draft.dailyFolder)
                    Choice(tr("Date format"), draft.dateFormat,
                        listOf("YYYY-MM-DD", "YYYYMMDD", "YYYY/MM/YYYY-MM-DD", "YYYY年MM月DD日").associateWith { it }) {
                        draft = draft.copy(dateFormat = it)
                    }
                    path(NoteLocation.INITIAL, draft.dailyTemplate)
                    path(NoteLocation.TEMPLATES, draft.templateFolder)
                    if (draft != NoteOptions()) TextButton({ draft = NoteOptions(); error = null }) {
                        Text(tr("Restore defaults"))
                    }
                }
            }
        }, confirmButton = {
            TextButton({
                saving = true
                error = null
                scope.launch {
                    try { d.noteOptions(draft); close() }
                    catch (cancel: CancellationException) { throw cancel }
                    catch (failure: Exception) { error = failure.forDisplay() }
                    finally { saving = false }
                }
            }, enabled = original != null && original != draft && !saving) { Text(tr("Save")) }
        }, dismissButton = { TextButton(onClick = close, enabled = !saving) { Text(tr("Cancel")) } })
}

private class Option(val name: String, val changed: Boolean, val reset: () -> Unit,
                     val field: @Composable (String) -> Unit)

@Composable
internal fun Settings(d: Desk, store: PlayStore, face: Typeface) {
    val prefs = d.preferences
    val context = LocalContext.current
    val system = tr("System default")
    var query by rememberSaveable { mutableStateOf("") }
    var chooseFont by remember { mutableStateOf(false) }
    var noteOptions by remember(d.vaultName) { mutableStateOf(false) }
    PanelTitle(tr("Settings"), d::closePanel)
    SearchBox(tr("Search settings"), query) { query = it }
    if (chooseFont) ChooseFont(prefs) { chooseFont = false }
    if (noteOptions) EditNoteOptions(d) { noteOptions = false }
    val options = linkedMapOf<String, MutableList<Option>>()
    val needle = query.trim()
    fun add(group: String, title: String, changed: Boolean = false, reset: () -> Unit = {}, aliases: List<String> = emptyList(),
            field: @Composable (String) -> Unit) {
        if (needle.isNotEmpty() && (listOf(group, title) + aliases).none {
            it.contains(needle, true) || tr(it).contains(needle, true)
        }) return
        options.getOrPut(group) { mutableListOf() }.add(Option(title, changed, reset, field))
    }
    fun toggle(title: String, enabled: Boolean, default: Boolean, change: (Boolean) -> Unit) {
        add("Editor", title, enabled != default, { change(default) }) { label ->
            Row(verticalAlignment = Alignment.CenterVertically) {
                Text(label, Modifier.weight(1f))
                Switch(enabled, change, modifier = Modifier.semantics { contentDescription = label })
            }
        }
    }
    add("Appearance", "Language", Messages.preference.isNotEmpty(), { Messages.select(context, "") }) { label ->
        Choice(label, Messages.preference, mapOf("" to system, "ja" to "日本語", "en" to "English")) {
            Messages.select(context, it)
        }
    }
    add("Appearance", "Theme", prefs.theme != "system", { prefs.appearance("system") }) {
        Choice(it, prefs.theme, mapOf("system" to system, "light" to tr("Light"), "dark" to tr("Dark")), prefs::appearance)
    }
    add("Typography", "Text font", prefs.font.isNotEmpty(), { prefs.textFont("") }) { label ->
        val family = families.find { it.key == prefs.font }
        Setting(label, family?.let { tr(it.name) } ?: prefs.font.substringBefore('#')) { chooseFont = true }
    }
    add("Typography", "Font size", prefs.size != DEFAULT_SIZE, { prefs.textSize(DEFAULT_SIZE) }) {
        Stepper(it, prefs.size, 12..36, prefs.size.toString(), prefs::textSize)
    }
    add("Typography", "Line spacing", prefs.spacing != DEFAULT_SPACING, { prefs.lineHeight(DEFAULT_SPACING) }) {
        Stepper(it, prefs.spacing, 10..22, "%.1f".format(Messages.locale, prefs.spacing / 10f), prefs::lineHeight)
    }
    add("Editor", "Default view", prefs.view != Mode.LIVE, { prefs.defaultView(Mode.LIVE) }) { label ->
        Choice(label, prefs.view.name, Mode.entries.associate { it.name to it.title }) {
            prefs.defaultView(Mode.valueOf(it))
            d.mode = Mode.valueOf(it)
        }
    }
    add("Editor", "Auto-save delay", prefs.saveDelay != delays.first(), { prefs.autoSave(delays.first()) }) { label ->
        Choice(label, prefs.saveDelay.toString(), delays.associate {
            it.toString() to if (it < 1000) tr("{0} ms", it) else tr("{0} s", it / 1000)
        }) { prefs.autoSave(it.toInt()) }
    }
    toggle("Continue lists", prefs.smartLists, true, prefs::continueLists)
    toggle("Limit line width", prefs.limitWidth, false, prefs::readableWidth)
    toggle("Editor toolbar", prefs.toolbar, true, prefs::showToolbar)
    add("Files", "New notes", prefs.sameFolder, { prefs.location(false) }) { label ->
        Choice(label, prefs.sameFolder.toString(),
            mapOf("false" to tr("Vault root"), "true" to tr("Current folder"))) { prefs.location(it.toBoolean()) }
    }
    add("Files", "Sort by", prefs.reverse, { prefs.descending(false) }) { label ->
        Choice(label, prefs.reverse.toString(),
            mapOf("false" to tr("Sort A to Z"), "true" to tr("Sort Z to A"))) { prefs.descending(it.toBoolean()) }
    }
    add("Files", "Daily notes and templates", aliases = NoteLocation.entries.map { it.label } + "Date format") {
        Item(it, d.title()) { noteOptions = true }
    }
    add("Storage", "Vaults") { Item(it, d.title()) { d.panel = Panel.VAULT } }
    add("Storage", "Sync") { Item(it, tr(d.connection)) { d.panel = Panel.SYNC } }
    if (store.enabled || store.removed) add("Storage", "Remove ads") {
        Item(it, if (store.removed) tr("Purchased") else null) { d.panel = Panel.AD }
    }
    for ((group, fields) in options) key(group) {
        Section(tr(group))
        for (field in fields) key(field.name) {
            val title = tr(field.name)
            Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                Box(Modifier.weight(1f)) { field.field(title) }
                if (field.changed) Action(tr("Reset {0}", title), Icons.Default.Refresh, field.reset)
            }
        }
        if (group == "Typography") {
            Surface(shape = MaterialTheme.shapes.medium, color = MaterialTheme.colorScheme.surfaceContainer) {
                Text(tr("Aa Bb Cc 123\nThe quick brown fox"), Modifier.fillMaxWidth().padding(12.dp),
                    fontFamily = FontFamily(face), fontSize = prefs.size.sp, lineHeight = (prefs.size * prefs.spacing / 10f).sp)
            }
            if (fields.count { it.changed } > 1) TextButton(prefs::resetType) { Text(tr("Reset typography")) }
        }
    }
    if (options.isEmpty()) Text(tr("No matches"))
    if (needle.isEmpty()) Text("Sanukite " + BuildConfig.VERSION_NAME, style = MaterialTheme.typography.labelSmall,
        color = MaterialTheme.colorScheme.onSurfaceVariant)
}
