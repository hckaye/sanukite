package app.sanukite

import android.app.UiModeManager
import android.content.Context
import android.content.SharedPreferences
import android.graphics.Typeface
import android.graphics.fonts.SystemFonts
import android.os.Build
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.selection.toggleable
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import java.io.File

internal const val DEFAULT_SIZE = 17
private const val DEFAULT_SPACING = 15
private val delays = listOf(300, 500, 1000, 2000)
/** Choices of earlier versions. Who took one keeps it. */
private val formerDelays = listOf(250, 5000)
private const val DEFAULT_INDENT = 4
private val indents = listOf(2, DEFAULT_INDENT, 8)

class EditorPreferences(private val prefs: SharedPreferences) {
    var theme by mutableStateOf(prefs.getString("theme", "system").orEmpty())
        private set
    var font by mutableStateOf(prefs.getString("font", "").orEmpty())
        private set
    var codeFont by mutableStateOf(prefs.getString("codeFont", "").orEmpty())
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
    var saveDelay by mutableIntStateOf(prefs.getInt("saveDelay", delays.first())
        .takeIf { it in delays || it in formerDelays } ?: delays.first())
        private set
    /** Spaces for one level of a list. */
    var indent by mutableIntStateOf(prefs.getInt("indent", DEFAULT_INDENT).takeIf { it in indents } ?: DEFAULT_INDENT)
        private set
    /** What was copied from a page keeps its form. Otherwise only its words are pasted. */
    var pastePages by mutableStateOf(prefs.getBoolean("pastePages", true))
        private set
    var spelling by mutableStateOf(prefs.getBoolean("spelling", true))
        private set
    var sidebar by mutableStateOf(prefs.getBoolean("sidebar", true))
        private set
    var outline by mutableStateOf(prefs.getBoolean("outline", false))
        private set
    /** The keys of the main screen on this device. */
    internal var keys by mutableStateOf(KeyTable.load(prefs.getString("keys", "").orEmpty()))
        private set
    var view by mutableStateOf(Mode.entries.firstOrNull { it.name == prefs.getString("view", null) } ?: Mode.LIVE)
        private set

    fun appearance(value: String) { theme = value; prefs.edit().putString("theme", value).apply() }
    fun textFont(value: String) { font = value; prefs.edit().putString("font", value).apply() }
    fun codeFont(value: String) { codeFont = value; prefs.edit().putString("codeFont", value).apply() }
    fun textSize(value: Int) { size = value.coerceIn(12, 36); prefs.edit().putInt("size", size).apply() }
    fun lineHeight(value: Int) { spacing = value.coerceIn(10, 22); prefs.edit().putInt("spacing", spacing).apply() }
    fun location(value: Boolean) { sameFolder = value; prefs.edit().putBoolean("sameFolder", value).apply() }
    fun continueLists(value: Boolean) { smartLists = value; prefs.edit().putBoolean("smartLists", value).apply() }
    fun readableWidth(value: Boolean) { limitWidth = value; prefs.edit().putBoolean("limitWidth", value).apply() }
    fun showToolbar(value: Boolean) { toolbar = value; prefs.edit().putBoolean("toolbar", value).apply() }
    fun autoSave(value: Int) {
        if (value in delays) { saveDelay = value; prefs.edit().putInt("saveDelay", value).apply() }
    }
    fun indentBy(value: Int) {
        if (value in indents) { indent = value; prefs.edit().putInt("indent", value).apply() }
    }
    fun readPages(value: Boolean) { pastePages = value; prefs.edit().putBoolean("pastePages", value).apply() }
    fun checkSpelling(value: Boolean) { spelling = value; prefs.edit().putBoolean("spelling", value).apply() }
    fun showSidebar(value: Boolean) { sidebar = value; prefs.edit().putBoolean("sidebar", value).apply() }
    fun showOutline(value: Boolean) { outline = value; prefs.edit().putBoolean("outline", value).apply() }
    internal fun keys(value: KeyTable) { keys = value; prefs.edit().putString("keys", value.save()).apply() }
    fun defaultView(value: Mode) { view = value; prefs.edit().putString("view", value.name).apply() }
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
/** For code nothing chosen means letters of one width. */
private val codeFamilies = listOf(FontOption("", "Monospace")) + families.filter { it.key.isNotEmpty() && it.key != "monospace" }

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
internal fun editorTypeface(key: String, code: Boolean = false): Typeface {
    if (code && key.isEmpty()) return Typeface.MONOSPACE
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

/** The arrow that takes back a changed setting, or null. It stands before the control, so that all controls end at
 *  the same edge. */
private val LocalReset = compositionLocalOf<(() -> Unit)?> { null }

@Composable
private fun ResetArrow(title: String) {
    LocalReset.current?.let {
        IconButton(it) { Icon(painterResource(R.drawable.undo), tr("Reset {0}", title), tint = MaterialTheme.colorScheme.onSurfaceVariant) }
    }
}

@Composable
private fun Setting(title: String, value: String, onClick: () -> Unit) {
    Row(Modifier.fillMaxWidth().clickable(onClick = onClick).heightIn(min = 48.dp),
        verticalAlignment = Alignment.CenterVertically) {
        // Large letters leave no room for the choice beside its name.
        val large = largeText()
        @Composable fun choice(place: Modifier) = Text(value, place, maxLines = 2, overflow = TextOverflow.Ellipsis,
            color = MaterialTheme.colorScheme.onSurfaceVariant, style = MaterialTheme.typography.bodyMedium)
        Column(Modifier.weight(1f).padding(vertical = if (large) 6.dp else 0.dp)) {
            Text(title)
            if (large) choice(Modifier)
        }
        ResetArrow(title)
        if (!large) choice(Modifier.widthIn(max = 174.dp))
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
        ResetArrow(title)
        val border = BorderStroke(1.dp, MaterialTheme.colorScheme.outline)
        OutlinedIconButton({ set(value - 1) }, enabled = value > range.first, border = border,
            modifier = Modifier.semantics { contentDescription = tr("Decrease {0}", title) }) { Text("−", fontSize = 20.sp) }
        Box(Modifier.widthIn(min = 56.dp), contentAlignment = Alignment.Center) {
            Text(label, style = MaterialTheme.typography.bodyLarge)
        }
        OutlinedIconButton({ set(value + 1) }, enabled = value < range.last, border = border,
            modifier = Modifier.semantics { contentDescription = tr("Increase {0}", title) }) { Text("+", fontSize = 20.sp) }
    }
}

@Composable
private fun ChooseFont(title: String, own: List<FontOption>, chosen: String, choose: (String) -> Unit, close: () -> Unit) {
    val fonts by produceState(own) { value = withContext(Dispatchers.IO) { own + installedFonts } }
    var query by remember { mutableStateOf("") }
    val shown = fonts.filter { tr(it.name).contains(query.trim(), ignoreCase = true) }
    AlertDialog(onDismissRequest = close, title = { Text(title) }, text = {
        Column {
            SearchBox(tr("Search fonts"), query) { query = it }
            if (shown.isEmpty()) EmptyPlace(tr("No results"))
            LazyColumn(Modifier.fillMaxWidth().heightIn(max = 360.dp)) {
                items(shown, key = { it.key }) { font ->
                    Row(Modifier.fillMaxWidth().clickable { choose(font.key); close() }
                        .heightIn(min = 48.dp), verticalAlignment = Alignment.CenterVertically) {
                        Text(tr(font.name), Modifier.weight(1f))
                        if (font.key == chosen) Icon(Icons.Default.Check, tr("Selected"))
                    }
                }
            }
        }
    }, confirmButton = { TextButton(onClick = close) { Text(tr("Cancel")) } })
}

private enum class NoteLocation(val label: String, val fallback: String) {
    DAILY("Daily notes folder", "Vault root"),
    INITIAL("Daily note template", "None"),
    TEMPLATES("Templates folder", "Automatic");

    fun of(options: NoteOptions) = when (this) {
        DAILY -> options.dailyFolder
        INITIAL -> options.dailyTemplate
        TEMPLATES -> options.templateFolder
    }
    fun put(options: NoteOptions, path: String) = when (this) {
        DAILY -> options.copy(dailyFolder = path)
        INITIAL -> options.copy(dailyTemplate = path)
        TEMPLATES -> options.copy(templateFolder = path)
    }
}
private val dateFormats = listOf("YYYY-MM-DD", "YYYYMMDD", "YYYY/MM/YYYY-MM-DD", "YYYY年MM月DD日")

/** Keeps each change of the daily notes at once. One that cannot be kept leaves what was there and says why. */
private class NoteOptionsState(private val d: Desk, private val scope: CoroutineScope) {
    var now by mutableStateOf<NoteOptions?>(null)
        private set
    var saving by mutableStateOf(false)
        private set
    var error by mutableStateOf<String?>(null)
        private set
    suspend fun load() = attempt { now = d.noteOptions() }
    fun keep(next: NoteOptions) {
        if (saving || next == now) return
        saving = true
        error = null
        scope.launch {
            try { attempt { now = d.noteOptions(next) } } finally { saving = false }
        }
    }
    private suspend fun attempt(work: suspend () -> Unit) {
        try { work() }
        catch (cancel: CancellationException) { throw cancel }
        catch (failure: Exception) { error = failure.forDisplay() }
    }
}

private class Option(val name: String, val changed: Boolean, val reset: () -> Unit,
                     val field: @Composable (String) -> Unit)

@Composable
internal fun Settings(d: Desk, store: PlayStore, face: Typeface, code: Typeface) {
    val prefs = d.preferences
    val context = LocalContext.current
    val system = tr("System default")
    var query by rememberSaveable { mutableStateOf(d.wantedSetting) }
    LaunchedEffect(Unit) { d.wantedSetting = "" }
    var chooseFont by remember { mutableStateOf(false) }
    var chooseCode by remember { mutableStateOf(false) }
    var chooseAttachments by remember(d.vaultName) { mutableStateOf(false) }
    var location by remember(d.vaultName) { mutableStateOf<NoteLocation?>(null) }
    val scope = rememberCoroutineScope()
    val daily = remember(d.vaultName) { NoteOptionsState(d, scope) }
    LaunchedEffect(daily) { daily.load() }
    PanelTitle(tr("Settings"), d::closePanel)
    SearchBox(tr("Search settings"), query) { query = it }
    if (chooseFont) ChooseFont(tr("Text font"), families, prefs.font, prefs::textFont) { chooseFont = false }
    if (chooseCode) ChooseFont(tr("Code font"), codeFamilies, prefs.codeFont, prefs::codeFont) { chooseCode = false }
    if (chooseAttachments) PathPicker(tr("Attachment folder"),
        (listOf("", tr("Attachments")) + d.folderPaths).distinct(), tr("Vault root"), { chooseAttachments = false },
        create = true, choose = d::attachTo)
    location?.let { field ->
        val now = daily.now
        val notes = field == NoteLocation.INITIAL
        if (now != null) PathPicker(tr(field.label), listOf("") + if (notes) d.notePaths else d.folderPaths,
            tr(field.fallback), { location = null }, notes) { daily.keep(field.put(now, it)) }
    }
    val options = linkedMapOf<String, MutableList<Option>>()
    val needle = query.trim()
    fun add(group: String, title: String, changed: Boolean = false, reset: () -> Unit = {}, aliases: List<String> = emptyList(),
            field: @Composable (String) -> Unit) {
        if (needle.isNotEmpty() && (listOf(group, title) + aliases).none {
            it.contains(needle, true) || tr(it).contains(needle, true)
        }) return
        options.getOrPut(group) { mutableListOf() }.add(Option(title, changed, reset, field))
    }
    fun toggle(group: String, title: String, enabled: Boolean, default: Boolean, help: String = "", change: (Boolean) -> Unit) {
        add(group, title, enabled != default, { change(default) }, aliases = listOf(help)) { label ->
            // The whole line switches, and a screen reader says its name with its state.
            Row(Modifier.fillMaxWidth().toggleable(enabled, role = Role.Switch, onValueChange = change)
                .heightIn(min = 48.dp), verticalAlignment = Alignment.CenterVertically) {
                Column(Modifier.weight(1f)) {
                    Text(label)
                    if (help.isNotEmpty()) Text(tr(help), color = MaterialTheme.colorScheme.onSurfaceVariant,
                        style = MaterialTheme.typography.bodySmall)
                }
                ResetArrow(label)
                Switch(enabled, null)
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
    fun font(title: String, own: List<FontOption>, chosen: String, reset: () -> Unit, open: () -> Unit) =
        add("Appearance", title, chosen.isNotEmpty(), reset) { label ->
            val family = own.find { it.key == chosen }
            Setting(label, family?.let { tr(it.name) } ?: chosen.substringBefore('#'), open)
        }
    font("Text font", families, prefs.font, { prefs.textFont("") }) { chooseFont = true }
    font("Code font", codeFamilies, prefs.codeFont, { prefs.codeFont("") }) { chooseCode = true }
    add("Appearance", "Font size", prefs.size != DEFAULT_SIZE, { prefs.textSize(DEFAULT_SIZE) }) {
        Stepper(it, prefs.size, 12..36, prefs.size.toString(), prefs::textSize)
    }
    add("Appearance", "Line spacing", prefs.spacing != DEFAULT_SPACING, { prefs.lineHeight(DEFAULT_SPACING) }) {
        Stepper(it, prefs.spacing, 10..22, "%.1f".format(Messages.locale, prefs.spacing / 10f), prefs::lineHeight)
    }
    toggle("Appearance", "Limit line width", prefs.limitWidth, false, change = prefs::readableWidth)
    toggle("Appearance", "Show editing toolbar", prefs.toolbar, true, change = prefs::showToolbar)
    add("Editor", "Default view", prefs.view != Mode.LIVE, { prefs.defaultView(Mode.LIVE); d.mode = Mode.LIVE }) { label ->
        Choice(label, prefs.view.takeIf { it in d.modes }?.name ?: Mode.LIVE.name, d.modes.associate { it.name to it.title }) {
            prefs.defaultView(Mode.valueOf(it))
            d.mode = Mode.valueOf(it)
        }
    }
    toggle("Editor", "Continue lists on Enter", prefs.smartLists, true, change = prefs::continueLists)
    add("Editor", "Indent size", prefs.indent != DEFAULT_INDENT, { prefs.indentBy(DEFAULT_INDENT) }) { label ->
        Choice(label, prefs.indent.toString(), indents.associate { it.toString() to it.toString() }) { prefs.indentBy(it.toInt()) }
    }
    toggle("Editor", "Paste web pages as Markdown", prefs.pastePages, true,
        "Headings, lists, links and tables keep their form.", prefs::readPages)
    toggle("Editor", "Spell check", prefs.spelling, true, change = prefs::checkSpelling)
    add("Editor", "Auto-save delay", prefs.saveDelay != delays.first(), { prefs.autoSave(delays.first()) }) { label ->
        Choice(label, prefs.saveDelay.toString(), (delays + prefs.saveDelay).distinct().sorted().associate {
            it.toString() to if (it < 1000) tr("{0} ms", it) else tr("{0} s", it / 1000)
        }) { prefs.autoSave(it.toInt()) }
    }
    add("Files and links", "Vaults") { Item(it, d.title()) { d.panel = Panel.VAULT } }
    add("Files and links", "New note location", prefs.sameFolder, { prefs.location(false) }) { label ->
        Choice(label, prefs.sameFolder.toString(),
            mapOf("false" to tr("Vault root"), "true" to tr("Current folder"))) { prefs.location(it.toBoolean()) }
    }
    add("Files and links", "Attachment folder", d.attachmentFolder != tr("Attachments"), { d.attachTo(null) }) {
        Setting(it, d.attachmentFolder.ifEmpty { tr("Vault root") }) { chooseAttachments = true }
    }
    add("Files and links", "Sort by", d.order != SortOrder.NAME, { d.sortBy(SortOrder.NAME) }) { label ->
        Choice(label, d.order.name, SortOrder.entries.associate { it.name to it.title }) { d.sortBy(SortOrder.valueOf(it)) }
    }
    daily.now?.let { now ->
        fun path(field: NoteLocation) = add("Daily notes and templates", field.label, field.of(now).isNotEmpty(),
            { daily.keep(field.put(now, "")) }) {
            Setting(it, noteName(field.of(now)).ifEmpty { tr(field.fallback) }) { location = field }
        }
        path(NoteLocation.DAILY)
        add("Daily notes and templates", "Date format", now.dateFormat != dateFormats.first(),
            { daily.keep(now.copy(dateFormat = dateFormats.first())) }) { label ->
            Choice(label, now.dateFormat, dateFormats.associateWith { it }) { daily.keep(now.copy(dateFormat = it)) }
        }
        path(NoteLocation.INITIAL)
        path(NoteLocation.TEMPLATES)
    }
    add("Sync", "Sync destination") { Item(it, tr(d.connection)) { d.panel = Panel.SYNC } }
    add("AI", "AI settings", aliases = listOf("OpenAI-compatible API", "Endpoint URL", "API type", "API key (optional)", "Model ID")) {
        Item(it, d.agent.connection.endpoint.ifEmpty { tr("No endpoint configured") }) { d.panel = Panel.AI }
    }
    add("Keyboard shortcuts", "Keyboard shortcuts") { Item(it) { d.panel = Panel.SHORTCUTS } }
    add("Help", "Manual") { Item(it) { d.openManual() } }
    add("Help", "About Sanukite", aliases = listOf("Licences of the parts")) {
        Item(it, tr("Version {0}", BuildConfig.VERSION_NAME)) { d.panel = Panel.ABOUT }
    }
    if (store.enabled || store.removed) add("Help", "Remove ads") {
        Item(it, if (store.removed) tr("Purchased") else null) { d.panel = Panel.AD }
    }
    for ((group, fields) in options) key(group) {
        Section(tr(group))
        if (group == "Daily notes and templates") {
            daily.error?.let { Text(it, color = MaterialTheme.colorScheme.error) }
            if (daily.saving) LinearProgressIndicator(Modifier.fillMaxWidth())
        }
        for (field in fields) key(field.name) {
            val title = tr(field.name)
            CompositionLocalProvider(LocalReset provides (if (field.changed) field.reset else null)) { field.field(title) }
            if (field.name == "Line spacing") Sample(prefs, face, code)
        }
    }
    if (options.isEmpty()) EmptyPlace(tr("No results"))
}

/** Text and code in the fonts, the size and the spacing that are chosen. */
@Composable
private fun Sample(prefs: EditorPreferences, face: Typeface, code: Typeface) {
    Surface(shape = MaterialTheme.shapes.medium, color = MaterialTheme.colorScheme.surfaceContainer) {
        Column(Modifier.fillMaxWidth().padding(12.dp)) {
            val height = (prefs.size * prefs.spacing / 10f).sp
            Text(tr("Aa Bb Cc 123\nThe quick brown fox"), fontFamily = FontFamily(face), fontSize = prefs.size.sp, lineHeight = height)
            Text("let total = 42", fontFamily = FontFamily(code), fontSize = prefs.size.sp, lineHeight = height)
        }
    }
}
