package app.sanukite

import android.content.res.Configuration
import android.view.KeyEvent
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.input.key.onPreviewKeyEvent
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.launch

/** The conversation with a model. A phone shows it as a sheet, a wide window below the text. */
@Composable
internal fun ColumnScope.AgentPanel(d: Desk, docked: Boolean, close: () -> Unit) {
    val chat = d.agent
    LaunchedEffect(chat) { chat.load() }
    Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
        Text(tr("AI panel"), Modifier.weight(1f).semantics { heading() }, maxLines = 1, overflow = TextOverflow.Ellipsis,
            style = if (docked) MaterialTheme.typography.titleMedium else MaterialTheme.typography.titleLarge)
        Action(tr("New chat"), Icons.Default.Add) { chat.newChat() }
        Action(tr("AI settings"), Icons.Default.Settings) { d.panel = Panel.AI }
        if (docked) Action(tr("Expand AI panel"), if (chat.expanded) Icons.Default.KeyboardArrowDown else Icons.Default.KeyboardArrowUp) {
            chat.expanded = !chat.expanded
        }
        Action(tr("Close AI panel"), Icons.Default.Close, close)
    }
    // Without an address there is nothing to choose and nothing to answer.
    val setUp = chat.connection.endpoint.isNotEmpty() || chat.turns.isNotEmpty()
    if (setUp) Row(Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()), verticalAlignment = Alignment.CenterVertically) {
        val model = chat.connection.model
        Pick(tr("Model"), model.ifEmpty { tr("Model ID") }, (listOf(model) + chat.models).filter { it.isNotEmpty() }.distinct(),
            { it }, !chat.busy, chat::choose)
        if (chat.efforts.isNotEmpty()) Pick(tr("Reasoning effort"), effortLabel(chat.effort).ifEmpty { tr("Effort (default)") },
            listOf("") + chat.efforts, { effortLabel(it).ifEmpty { tr("Effort (default)") } }, !chat.busy, chat::chooseEffort)
        Text(chat.activity, Modifier.padding(horizontal = 8.dp).semantics { liveRegion = LiveRegionMode.Polite },
            style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
    }
    val list = rememberLazyListState()
    val length = chat.turns.lastOrNull()?.text?.length ?: 0
    // The end of a growing answer stays in view.
    val offers = chat.finished != null && (chat.compares || chat.files > 0)
    LaunchedEffect(chat.turns.size, length, offers) {
        val last = chat.turns.lastIndex + if (offers) 1 else 0
        if (last >= 0) list.scrollToItem(last, 1_000_000)
    }
    if (!setUp) Column(Modifier.weight(1f).fillMaxWidth().verticalScroll(rememberScrollState()).padding(24.dp),
        verticalArrangement = Arrangement.spacedBy(12.dp, Alignment.CenterVertically), horizontalAlignment = Alignment.CenterHorizontally) {
        Text(tr("The AI panel uses an OpenAI-compatible API. Enter its address in the settings."),
            textAlign = TextAlign.Center, color = MaterialTheme.colorScheme.onSurfaceVariant)
        Button({ d.panel = Panel.AI }) { Text(tr("AI settings")) }
    } else LazyColumn(Modifier.weight(1f).fillMaxWidth(), state = list, verticalArrangement = Arrangement.spacedBy(8.dp)) {
        items(chat.turns) { turn ->
            Column {
                Text(turn.author, style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
                SelectionContainer { Text(turn.text) }
            }
        }
        if (offers) item {
            Row(Modifier.horizontalScroll(rememberScrollState()), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                if (chat.compares) OutlinedButton({ d.compareAnswer() },
                    enabled = !d.busy && d.cursor != d.cursorEnd && d.note.version.isNotEmpty()) { Text(tr("Compare with selection")) }
                if (chat.files > 0) OutlinedButton({ d.reviewAnswerFiles() }, enabled = !d.busy) {
                    Text(tr("Review files ({0})", chat.files))
                }
            }
        }
    }
    val field = remember { FocusRequester() }
    val keys = LocalConfiguration.current.keyboard == Configuration.KEYBOARD_QWERTY
    // Without keys of its own, the device would cover the conversation with its keyboard.
    LaunchedEffect(Unit) { if (keys) field.requestFocus() }
    // What to do first stands above the field once somebody wanted to send.
    var tried by remember(chat.connection) { mutableStateOf(false) }
    fun send() { if (chat.ready) chat.send() else tried = true }
    val needs = chat.connection.needs
    if (tried && needs != null) Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
        Text(needs, Modifier.weight(1f).semantics { liveRegion = LiveRegionMode.Polite }, color = MaterialTheme.colorScheme.error)
        TextButton({ d.panel = Panel.AI }) { Text(tr("AI settings")) }
    }
    Row(Modifier.fillMaxWidth().padding(vertical = 6.dp), verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        OutlinedTextField(chat.prompt, { chat.prompt = it }, Modifier.weight(1f).focusRequester(field).onFocusChanged { chat.typing = it.isFocused }
            .onPreviewKeyEvent {
                val event = it.nativeKeyEvent
                val enter = event.keyCode == KeyEvent.KEYCODE_ENTER || event.keyCode == KeyEvent.KEYCODE_NUMPAD_ENTER
                if (!enter || !event.isCtrlPressed) return@onPreviewKeyEvent false
                if (event.action == KeyEvent.ACTION_DOWN) send()
                true
            }, label = { Text(tr("Message")) }, maxLines = 5)
        if (chat.running) Button({ chat.stop() }) { Text(tr("Stop")) }
        else Button({ send() }, enabled = !chat.busy && (!chat.ready || chat.prompt.isNotBlank())) { Text(tr("Send")) }
    }
    DisposableEffect(chat) { onDispose { chat.typing = false } }
    Chip(chat.wantsApp, { chat.wantsApp = !chat.wantsApp }, tr("Create app"),
        Modifier.semantics { contentDescription = tr("Request an HTML app") })
    if (chat.asking) AlertDialog(onDismissRequest = { chat.asking = false },
        title = { Text(tr("Send to {0}", tr("OpenAI-compatible"))) },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                Text(chat.connection.endpoint)
                Text(tr("Messages in this chat will be sent to this endpoint."))
                if (readableOnTheWay(chat.connection.endpoint)) Text(tr("HTTP sends the API key and messages without encryption."))
            }
        },
        confirmButton = { TextButton({ chat.send(confirmed = true) }) { Text(tr("Send")) } },
        dismissButton = { TextButton({ chat.asking = false }) { Text(tr("Cancel")) } })
}

@Composable
private fun Pick(name: String, now: String, choices: List<String>, title: (String) -> String, enabled: Boolean, choose: (String) -> Unit) {
    var open by remember { mutableStateOf(false) }
    Box {
        TextButton({ open = true }, Modifier.semantics { contentDescription = tr("{0}: {1}", name, now) },
            enabled = enabled && choices.isNotEmpty()) {
            Text(now, Modifier.widthIn(max = 200.dp), maxLines = 1, overflow = TextOverflow.Ellipsis)
            Icon(Icons.Default.ArrowDropDown, null)
        }
        DropdownMenu(open, { open = false }) {
            for (choice in choices.take(200)) DropdownMenuItem(text = { Text(title(choice)) }, onClick = { open = false; choose(choice) },
                trailingIcon = { if (title(choice) == now) Icon(Icons.Default.Check, tr("Selected")) })
        }
    }
}

/** The address, the key and the model. Half of an address is no connection, so this part waits for its button. */
@Composable
internal fun AiSettings(d: Desk) {
    val chat = d.agent
    val scope = rememberCoroutineScope()
    var endpoint by remember { mutableStateOf(chat.connection.endpoint) }
    var protocol by remember { mutableStateOf(chat.connection.protocol) }
    var model by remember { mutableStateOf(chat.connection.model) }
    var secret by remember { mutableStateOf("") }
    var save by remember { mutableStateOf(chat.savedKey) }
    var models by remember { mutableStateOf(chat.models) }
    var status by remember { mutableStateOf("") }
    var working by remember { mutableStateOf(false) }
    LaunchedEffect(Unit) {
        chat.load()
        if (endpoint == chat.connection.endpoint && secret.isEmpty()) secret = chat.currentKey()
    }
    // A key is not for another address.
    fun forgetKey() { secret = ""; save = false; status = "" }
    val valid = validEndpoint(endpoint)
    val fixed = protocolOf(endpoint)
    val target = Connection(endpoint.trim(), fixed ?: protocol, model.trim())
    fun work(run: suspend () -> Unit) {
        working = true
        scope.launch {
            try { run() }
            catch (cancel: CancellationException) { throw cancel }
            catch (e: Exception) { status = e.forDisplay() }
            finally { working = false }
        }
    }
    PanelTitle(tr("AI settings"), d::closePanel)
    Text(tr("OpenAI-compatible API"), style = MaterialTheme.typography.titleSmall)
    OutlinedTextField(endpoint, { if (it != endpoint) { endpoint = it; models = emptyList(); forgetKey() } }, Modifier.fillMaxWidth(),
        enabled = !working, label = { Text(tr("Endpoint URL")) }, placeholder = { Text("https://example.com/v1") }, singleLine = true,
        supportingText = {
            if (endpoint.isBlank()) Text(tr("Enter the endpoint URL.")) else if (!valid) Text(tr("Invalid endpoint URL"))
        }, isError = endpoint.isNotBlank() && !valid, keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Uri))
    if (fixed == null) Choice(tr("API type"), protocol,
        mapOf(Connection.CHAT to "Chat Completions", Connection.RESPONSES to "Responses")) { if (it != protocol) { protocol = it; forgetKey() } }
    OutlinedTextField(secret, { secret = it.trim() }, Modifier.fillMaxWidth(), enabled = !working,
        label = { Text(tr("API key (optional)")) }, singleLine = true, visualTransformation = PasswordVisualTransformation(),
        keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Password))
    Row(Modifier.fillMaxWidth().toggleable(save, enabled = secret.isNotEmpty() && !working, role = Role.Switch) { save = it }
        .heightIn(min = 48.dp), verticalAlignment = Alignment.CenterVertically) {
        Column(Modifier.weight(1f)) {
            Text(tr("Save API key on this device"))
            Text(tr("Encrypted with a key that does not leave this device"), style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant)
        }
        Switch(save && secret.isNotEmpty(), null, enabled = secret.isNotEmpty() && !working)
    }
    if (valid && readableOnTheWay(endpoint)) Text(tr("HTTP sends the API key and messages without encryption."),
        color = MaterialTheme.colorScheme.error)
    OutlinedTextField(model, { model = it }, Modifier.fillMaxWidth(), enabled = !working, label = { Text(tr("Model ID")) }, singleLine = true)
    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        OutlinedButton({
            status = tr("Fetching models…")
            work {
                models = chat.fetchModels(target, secret)
                if (model.isBlank() && models.size == 1) model = models.single()
                status = tr("Models: {0}", models.size)
            }
        }, enabled = valid && !working) { Text(tr("Fetch models")) }
        Text(status, Modifier.weight(1f).semantics { liveRegion = LiveRegionMode.Polite }, style = MaterialTheme.typography.bodySmall)
    }
    Button({
        work {
            chat.connect(target, secret, save, models)
            if (valid) d.showAgent() else d.closePanel()
        }
    }, enabled = (valid || endpoint.isBlank()) && !working) { Text(tr("Save")) }
    // What is typed narrows a long list.
    val typed = model.trim()
    val shown = if (typed in models) models else models.filter { it.contains(typed, ignoreCase = true) }
    for (name in shown.take(100)) Row(Modifier.fillMaxWidth().clickable { model = name }.heightIn(min = 48.dp),
        verticalAlignment = Alignment.CenterVertically) {
        Text(name, Modifier.weight(1f))
        if (name == typed) Icon(Icons.Default.Check, tr("Selected"))
    }
}
