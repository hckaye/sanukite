package app.sanukite

import android.content.SharedPreferences
import android.graphics.Typeface
import android.graphics.fonts.SystemFonts
import android.os.Build
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import java.io.File

private const val DEFAULT_SIZE = 17
private const val DEFAULT_SPACING = 15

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
    var view by mutableStateOf(Mode.entries.firstOrNull { it.name == prefs.getString("view", null) } ?: Mode.LIVE)
        private set

    fun appearance(value: String) { theme = value; prefs.edit().putString("theme", value).apply() }
    fun textFont(value: String) { font = value; prefs.edit().putString("font", value).apply() }
    fun textSize(value: Int) { size = value.coerceIn(12, 36); prefs.edit().putInt("size", size).apply() }
    fun lineHeight(value: Int) { spacing = value.coerceIn(10, 22); prefs.edit().putInt("spacing", spacing).apply() }
    fun location(value: Boolean) { sameFolder = value; prefs.edit().putBoolean("sameFolder", value).apply() }
    fun continueLists(value: Boolean) { smartLists = value; prefs.edit().putBoolean("smartLists", value).apply() }
    fun defaultView(value: Mode) { view = value; prefs.edit().putString("view", value.name).apply() }
    fun resetType() {
        textFont("")
        textSize(DEFAULT_SIZE)
        lineHeight(DEFAULT_SPACING)
    }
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
        style = MaterialTheme.typography.titleSmall, modifier = Modifier.padding(top = 6.dp))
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
private fun Choice(title: String, value: String, options: Map<String, String>, change: (String) -> Unit) {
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

@Composable
internal fun Settings(d: Desk, store: PlayStore, face: Typeface) {
    val prefs = d.preferences
    val context = LocalContext.current
    val system = tr("System default")
    var chooseFont by remember { mutableStateOf(false) }
    Row(verticalAlignment = Alignment.CenterVertically) {
        Text(tr("Settings"), Modifier.weight(1f), style = MaterialTheme.typography.titleLarge,
            fontWeight = FontWeight.SemiBold)
        IconButton(d::closePanel) { Icon(Icons.Default.Close, tr("Close")) }
    }
    Choice(tr("Language"), Messages.preference, mapOf("" to system, "ja" to "日本語", "en" to "English")) {
        Messages.select(context, it)
    }
    Choice(tr("Theme"), prefs.theme, mapOf("system" to system, "light" to tr("Light"), "dark" to tr("Dark")), prefs::appearance)
    Section(tr("Typography"))
    val family = families.find { it.key == prefs.font }
    Setting(tr("Text font"), family?.let { tr(it.name) } ?: prefs.font.substringBefore('#')) { chooseFont = true }
    if (chooseFont) ChooseFont(prefs) { chooseFont = false }
    Stepper(tr("Font size"), prefs.size, 12..36, prefs.size.toString(), prefs::textSize)
    Stepper(tr("Line spacing"), prefs.spacing, 10..22, "%.1f".format(Messages.locale, prefs.spacing / 10f), prefs::lineHeight)
    Surface(shape = MaterialTheme.shapes.medium, color = MaterialTheme.colorScheme.surfaceContainer) {
        Text(tr("Aa Bb Cc 123\nThe quick brown fox"), Modifier.fillMaxWidth().padding(12.dp),
            fontFamily = FontFamily(face), fontSize = prefs.size.sp, lineHeight = (prefs.size * prefs.spacing / 10f).sp)
    }
    TextButton(prefs::resetType) { Text(tr("Reset typography")) }
    Section(tr("Editor"))
    Choice(tr("Default view"), prefs.view.name, Mode.entries.associate { it.name to it.title }) {
        prefs.defaultView(Mode.valueOf(it))
    }
    Choice(tr("New notes"), prefs.sameFolder.toString(),
        mapOf("false" to tr("Vault root"), "true" to tr("Current folder"))) { prefs.location(it.toBoolean()) }
    Row(verticalAlignment = Alignment.CenterVertically) {
        Text(tr("Continue lists"), Modifier.weight(1f))
        Switch(prefs.smartLists, prefs::continueLists, modifier = Modifier.semantics { contentDescription = tr("Continue lists") })
    }
    Section(tr("Storage"))
    Item(tr("Vaults"), d.vaultName) { d.panel = Panel.VAULT }
    Item(tr("Sync"), tr(d.connection)) { d.panel = Panel.SYNC }
    if (store.enabled || store.removed) Item(tr("Remove ads"), if (store.removed) tr("Purchased") else null) { d.panel = Panel.AD }
    Text("Sanukite " + BuildConfig.VERSION_NAME, style = MaterialTheme.typography.labelSmall,
        color = MaterialTheme.colorScheme.onSurfaceVariant)
}
