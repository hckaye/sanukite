package app.sanukite

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Add
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.DialogProperties
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.launch

internal data class NoteProperty(val name: String, val kind: String, val value: String, val editable: Boolean = true)

internal class PropertySource(d: Desk) {
    private val vault = d.vaultName
    private val path = d.note.path
    val revision = d.revision
    val text = d.source
    fun matches(d: Desk) = d.textReady && d.vaultName == vault && d.note.path == path &&
        d.revision == revision && d.source == text
}

internal data class PropertyEdit(val start: Int, val end: Int, val value: String) {
    fun map(position: Int) = when {
        position < start -> position
        position >= end -> position + value.length - (end - start)
        else -> start + value.length
    }
}

/** Keep the unchanged body out of EditText's undo record. */
internal fun propertyEdit(before: String, after: String): PropertyEdit {
    var start = 0
    val common = minOf(before.length, after.length)
    while (start < common && before[start] == after[start]) start++
    if (start > 0 && start < common && before[start].isLowSurrogate()) start--
    var tail = 0
    while (tail < common - start && before[before.lastIndex - tail] == after[after.lastIndex - tail]) tail++
    if (tail > 0 && before[before.length - tail].isLowSurrogate()) tail--
    return PropertyEdit(start, before.length - tail, after.substring(start, after.length - tail))
}

@Composable
internal fun ColumnScope.PropertiesPanel(d: Desk, editor: NativeEditor) {
    val page = remember(d.vaultName, d.note.path, d.revision) { PropertySource(d) }
    var fields by remember(page) { mutableStateOf<List<NoteProperty>?>(null) }
    var error by remember(page) { mutableStateOf<String?>(null) }
    var edit by remember { mutableStateOf<Pair<PropertySource, NoteProperty?>?>(null) }
    LaunchedEffect(page) {
        try { fields = d.properties(page.text) }
        catch (cancel: CancellationException) { throw cancel }
        catch (e: Exception) { error = e.forDisplay() }
    }
    PanelTitle(tr("Properties"), d::closePanel)
    val writable = d.mode != Mode.READ && !d.busy && page.matches(d)
    if (error != null) Text(error.orEmpty(), color = MaterialTheme.colorScheme.error)
    else if (fields == null) LinearProgressIndicator(Modifier.fillMaxWidth())
    else {
        if (writable) TextButton({ edit = page to null }, Modifier.offset(x = (-12).dp)) {
            Icon(Icons.Default.Add, null)
            Text(tr("Add property"), Modifier.padding(start = 8.dp))
        }
        if (fields.orEmpty().isEmpty() && !writable) EmptyPlace(tr("No properties"))
        LazyColumn(Modifier.weight(1f)) {
            items(fields.orEmpty()) { field ->
                Row(Modifier.fillMaxWidth().heightIn(min = 52.dp)
                    .clickable(enabled = field.editable && writable) { edit = page to field }
                    .padding(vertical = 8.dp), verticalAlignment = Alignment.CenterVertically) {
                    Text(field.name, Modifier.weight(1f), maxLines = 2, overflow = TextOverflow.Ellipsis)
                    val label = when {
                        !field.editable -> tr("Read-only")
                        field.kind == "checkbox" -> if (field.value == "true") tr("Yes") else tr("No")
                        else -> field.value.replace("\n", ", ")
                    }
                    Text(label, Modifier.weight(1.5f), maxLines = 2, overflow = TextOverflow.Ellipsis,
                        color = MaterialTheme.colorScheme.onSurfaceVariant)
                }
                HorizontalDivider()
            }
        }
    }
    edit?.let { (source, field) -> PropertyDialog(d, editor, source, field) { edit = null } }
}

@Composable
private fun PropertyDialog(d: Desk, editor: NativeEditor, source: PropertySource,
                           original: NoteProperty?, close: () -> Unit) {
    val kinds = linkedMapOf("text" to tr("Text"), "number" to tr("Number"), "checkbox" to tr("Checkbox"),
        "list" to tr("List"), "date" to tr("Date"), "datetime" to tr("Date and time"))
    var name by remember { mutableStateOf(original?.name.orEmpty()) }
    var kind by remember { mutableStateOf(original?.kind ?: "text") }
    var value by remember { mutableStateOf(original?.value.orEmpty()) }
    var removing by remember { mutableStateOf(false) }
    var saving by remember { mutableStateOf(false) }
    var error by remember { mutableStateOf<String?>(null) }
    val scope = rememberCoroutineScope()
    val changed = tr("The note changed. Reopen its properties.")
    fun submit() {
        if (saving) return
        val property = if (removing) original ?: return else NoteProperty(name.trim(), kind, value)
        if (!source.matches(d)) { error = changed; return }
        saving = true
        scope.launch {
            try {
                val change = d.changeProperty(source, property, original?.name, removing)
                if (editor.applyProperty(source, change)) close() else error = changed
            } catch (cancel: CancellationException) { throw cancel }
            catch (e: Exception) { error = e.forDisplay() }
            finally { saving = false }
        }
    }
    // A tap beside it does not throw away what was typed.
    AlertDialog(onDismissRequest = close, properties = DialogProperties(dismissOnClickOutside = false),
        title = { Text(when {
            removing -> tr("Delete property “{0}”?", original?.name)
            original == null -> tr("Add property")
            else -> tr("Edit property")
        }) },
        text = {
            Column(Modifier.verticalScroll(rememberScrollState()), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                if (!removing) {
                    OutlinedTextField(name, { name = it }, singleLine = true, label = { Text(tr("Name")) })
                    Choice(tr("Type"), kind, kinds) {
                        kind = it
                        if (kind == "checkbox" && value != "true") value = "false"
                    }
                    if (kind == "checkbox") Row(verticalAlignment = Alignment.CenterVertically) {
                        Text(tr("Value"), Modifier.weight(1f))
                        Switch(value == "true", { value = it.toString() },
                            modifier = Modifier.semantics { contentDescription = tr("Value") })
                    } else OutlinedTextField(value, { value = it }, label = {
                        Text(if (kind == "list") tr("Values (one per line)") else tr("Value"))
                    }, placeholder = {
                        if (kind == "date") Text("YYYY-MM-DD")
                        if (kind == "datetime") Text("YYYY-MM-DDTHH:mm")
                    }, singleLine = kind != "list", maxLines = if (kind == "list") 6 else 1,
                        keyboardOptions = KeyboardOptions(keyboardType =
                            if (kind == "number") KeyboardType.Decimal else KeyboardType.Text))
                    if (original != null) TextButton({ removing = true; error = null }, enabled = !saving) {
                        Text(tr("Delete property"), color = MaterialTheme.colorScheme.error)
                    }
                }
                error?.let { Text(it, color = MaterialTheme.colorScheme.error) }
                if (saving) LinearProgressIndicator(Modifier.fillMaxWidth())
            }
        },
        dismissButton = { TextButton({ if (removing) removing = false else close() }) { Text(tr("Cancel")) } },
        confirmButton = {
            TextButton(::submit, enabled = !saving && (removing || name.isNotBlank())) {
                Text(if (removing) tr("Delete") else tr("Save"))
            }
        })
}
