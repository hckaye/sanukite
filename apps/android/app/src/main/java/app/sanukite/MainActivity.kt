package app.sanukite

import android.content.Intent
import android.content.res.Configuration
import android.net.Uri
import android.os.Bundle
import android.text.format.Formatter
import android.view.KeyEvent
import androidx.activity.ComponentActivity
import androidx.activity.compose.*
import androidx.activity.enableEdgeToEdge
import androidx.activity.result.contract.ActivityResultContracts
import androidx.activity.viewModels
import androidx.compose.foundation.*
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.*
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.ArrowBack
import androidx.compose.material.icons.automirrored.filled.List
import androidx.compose.material.icons.filled.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.graphics.toArgb
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.core.content.FileProvider
import androidx.lifecycle.lifecycleScope
import com.google.mlkit.vision.codescanner.GmsBarcodeScanning

class MainActivity : ComponentActivity() {
    private val desk by viewModels<Desk>()
    private val store by lazy { PlayStore(this, lifecycleScope, desk) }
    private lateinit var editor: NativeEditor
    private var foreground by mutableStateOf(false)
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()
        editor = NativeEditor(this, desk)
        setContent {
            val dark = isSystemInDarkTheme()
            val colors = if (dark) darkColorScheme(
                primary = Color(0xFFA5DFCD), onPrimary = Color(0xFF123530),
                surface = Color(0xFF171D1B), surfaceContainer = Color(0xFF212C29),
                background = Color(0xFF171D1B), onSurface = Color(0xFFE7F1E9)
            ) else lightColorScheme(
                primary = Color(0xFF176451), onPrimary = Color.White,
                surface = Color(0xFFFCFDF9), surfaceContainer = Color(0xFFEFF4EF),
                background = Color(0xFFFCFDF9), onSurface = Color(0xFF202D29)
            )
            MaterialTheme(colorScheme = colors) {
                Surface(Modifier.fillMaxSize()) { Workspace(desk, editor, store) }
                LaunchedEffect(foreground, desk.canTransfer, desk.provider, desk.vaultName) {
                    if (foreground) desk.watch()
                }
                LaunchedEffect(desk.ready, desk.vaultName) {
                    if (desk.ready) {
                        withFrameNanos { }
                        reportFullyDrawn()
                        store.restore()
                        desk.sync()
                    }
                }
            }
        }
    }
    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        val uri = intent.data ?: return
        if (intent.action == Intent.ACTION_VIEW && uri.scheme == OAuthScheme && uri.host == "callback") {
            desk.completeOAuth(uri.toString())
        }
    }
    override fun onResume() {
        super.onResume()
        foreground = true
        if (desk.ready) { store.restore(); desk.sync(); desk.checkSource() }
    }
    override fun onPause() {
        foreground = false
        editor.snapshot()
        desk.checkpoint(editor.composing)
        super.onPause()
    }
    override fun onDestroy() { store.close(); super.onDestroy() }
    override fun onKeyDown(keyCode: Int, event: KeyEvent): Boolean {
        if (desk.panel != Panel.APP && (event.isCtrlPressed || event.isMetaPressed)) {
            editor.snapshot()
            if (editor.composing) return true
            when (keyCode) {
                KeyEvent.KEYCODE_N -> desk.go()
                KeyEvent.KEYCODE_O -> desk.panel = Panel.NOTES
                KeyEvent.KEYCODE_P -> desk.panel = Panel.COMMANDS
                KeyEvent.KEYCODE_S -> desk.checkpoint(false)
                else -> return super.onKeyDown(keyCode, event)
            }
            return true
        }
        return super.onKeyDown(keyCode, event)
    }
}

@Composable private fun Action(label: String, image: ImageVector, run: () -> Unit) =
    IconButton(onClick = run) { Icon(image, label) }

@OptIn(ExperimentalMaterial3Api::class, ExperimentalLayoutApi::class)
@Composable
private fun Workspace(d: Desk, editor: NativeEditor, store: PlayStore) {
    val color = MaterialTheme.colorScheme
    val list = rememberLazyListState()
    var sidebar by rememberSaveable { mutableStateOf(true) }
    fun checked(run: () -> Unit) {
        editor.snapshot()
        when {
            editor.composing -> d.problem = "日本語入力を確定してください"
            d.busy -> Unit
            else -> run()
        }
    }
    fun panel(p: Panel) = checked { d.panel = p }
    BackHandler(d.panel != Panel.CLOSED || d.canGoBack) { checked { d.back() } }
    val attachment = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { uri ->
        if (uri != null) d.attach(uri) { editor.replace(it) }
    }
    Column(Modifier.fillMaxSize().safeDrawingPadding().imePadding()) {
        BoxWithConstraints(Modifier.weight(1f)) {
            val wide = maxWidth >= 800.dp
            LaunchedEffect(wide, sidebar, d.restoreList) {
                val restore = d.restoreList
                if (restore != null && !restore.sheet && (!wide || !sidebar)) {
                    d.restoreList = restore.copy(sheet = true)
                    d.panel = Panel.NOTES
                }
            }
            Row(Modifier.fillMaxSize()) {
                if (wide && sidebar) {
                    Column(Modifier.width(300.dp).fillMaxHeight().background(color.surfaceContainer).padding(14.dp)) {
                        TextButton(onClick = { panel(Panel.VAULT) }) {
                            Text(d.vaultName + "  ▾", fontWeight = FontWeight.Bold)
                        }
                        Notes(d, rememberLazyListState(), false) { path, from -> checked { d.go(path, from) } }
                    }
                }
                Column(Modifier.weight(1f)) {
                    Row(Modifier.fillMaxWidth().padding(horizontal = 8.dp), verticalAlignment = Alignment.CenterVertically) {
                        Action("Vault 管理", Icons.Default.Menu) {
                            if (wide) sidebar = !sidebar else panel(Panel.VAULT)
                        }
                        Column(Modifier.weight(1f).clickable { panel(Panel.COMMANDS) }) {
                            Text(d.note.path.removeSuffix(".md").ifEmpty { "Sanukite" },
                                fontWeight = FontWeight.SemiBold, maxLines = 1, overflow = TextOverflow.Ellipsis)
                            Text(d.status, style = MaterialTheme.typography.labelSmall, color = color.primary)
                        }
                        TextButton(onClick = { panel(Panel.SYNC) }) {
                            Text(d.connection, style = MaterialTheme.typography.labelMedium)
                        }
                        Action("コマンド", Icons.Default.MoreVert) { panel(Panel.COMMANDS) }
                    }
                    HorizontalDivider(color = color.outlineVariant.copy(alpha = .45f))
                    AndroidView(factory = { editor }, modifier = Modifier.fillMaxWidth().weight(1f)) {
                        it.update(color.onSurface.toArgb(), color.primary.toArgb())
                    }
                }
            }
        }
        if (d.problem.isNotEmpty()) {
            Surface(color = color.errorContainer) {
                Row(Modifier.fillMaxWidth().padding(start = 12.dp), verticalAlignment = Alignment.CenterVertically) {
                    Text(d.problem, Modifier.weight(1f), maxLines = 3, overflow = TextOverflow.Ellipsis)
                    Action("閉じる", Icons.Default.Close) { d.problem = "" }
                }
            }
        }
        // A hardware keyboard keeps the on-screen keyboard hidden. Tab inserts the first candidate.
        val keys = LocalConfiguration.current.let {
            it.keyboard == Configuration.KEYBOARD_QWERTY && it.hardKeyboardHidden != Configuration.HARDKEYBOARDHIDDEN_YES
        }
        if (d.matching.isNotEmpty() && d.mode != Mode.READ && d.panel == Panel.CLOSED &&
            (WindowInsets.isImeVisible || keys)) {
            Row(Modifier.horizontalScroll(rememberScrollState())) {
                d.matching.forEach { candidate ->
                    TextButton(onClick = { editor.complete(candidate) }) {
                        Text(if (candidate.detail.isEmpty()) candidate.label else candidate.label + "　" + candidate.detail,
                            maxLines = 1)
                    }
                }
            }
        }
        Surface(color = color.surfaceContainer) {
            Row(Modifier.fillMaxWidth().padding(horizontal = 10.dp), verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.SpaceBetween) {
                if (WindowInsets.isImeVisible) {
                    Row(Modifier.horizontalScroll(rememberScrollState())) {
                        TextButton({ editor.replace("[[", 0) }) { Text("[[ リンク") }
                        TextButton({ editor.replace("- [ ] ") }) { Text("☐ タスク") }
                        TextButton({ editor.replace("    ") }) { Text("字下げ") }
                        TextButton({ editor.onTextContextMenuItem(android.R.id.undo) }) { Text("元に戻す") }
                        TextButton({ editor.replace("# ") }) { Text("見出し") }
                    }
                } else {
                    Action("戻る", Icons.AutoMirrored.Filled.ArrowBack) {
                        checked { if (d.canGoBack) d.back() else d.panel = Panel.NOTES }
                    }
                    Action("検索", Icons.Default.Search) { panel(Panel.NOTES) }
                    FilledIconButton(onClick = { checked { d.go() } }, modifier = Modifier.padding(4.dp)) {
                        Icon(Icons.Default.Add, "新規メモ")
                    }
                    Action("見出しとリンク", Icons.AutoMirrored.Filled.List) { panel(Panel.OUTLINE) }
                    Action("Vault と設定", Icons.Default.Settings) { panel(Panel.VAULT) }
                }
            }
        }
    }
    if (d.panel == Panel.APP) HtmlApp(d)
    else if (d.panel != Panel.CLOSED) {
        ModalBottomSheet(onDismissRequest = d::closePanel,
            sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true),
            containerColor = color.surface) {
            Column(Modifier.fillMaxWidth().fillMaxHeight(.87f).padding(horizontal = 20.dp)) {
                if (d.panel == Panel.NOTES) Notes(d, list, true) { path, from -> d.go(path, from) }
                else if (d.panel == Panel.SYNC_HISTORY) SyncHistory(d)
                else if (d.panel == Panel.MISSING) MissingNotes(d)
                else if (d.panel == Panel.SYNC_REVIEW) SyncReview(d)
                else if (d.panel == Panel.COMMAND_LIST) CommandListPanel(d)
                else if (d.panel == Panel.REVIEW) ProposalReview(d)
                // Each panel has a position of its own and starts at its top.
                else Column(Modifier.verticalScroll(key(d.panel) { rememberScrollState() }).padding(bottom = 40.dp),
                    verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    when (d.panel) {
                        Panel.OUTLINE -> {
                            Header("見出し")
                            for ((title, start) in d.structure.outline) Item(title) { d.jump(start) }
                            if (d.choices.isNotEmpty()) {
                                Header("リンク先を選択")
                                d.choices.forEach { Item(it) { d.chooseLink(it) } }
                            }
                            Header("リンク")
                            d.structure.links.forEach { Item(it) { d.resolve(it) } }
                            Header("被リンク  " + d.backlinks.size)
                            d.backlinks.forEach { Item(it) { d.go(it) } }
                        }
                        Panel.VAULT -> Vault(d, store)
                        Panel.SYNC -> Sync(d, store)
                        Panel.COMMANDS -> Commands(d, editor) { attachment.launch(arrayOf("*/*")) }
                        Panel.AD -> Ads(store)
                        Panel.PREVIEW -> {
                            Header(BundledCommand.MARKDOWN_LIST.title)
                            val p = d.proposal
                            Compare("変更前", p?.getString("before").orEmpty())
                            Compare("変更後", p?.getString("after").orEmpty())
                            Row {
                                Button({ d.review(true) }) { Text("変更を採用") }
                                TextButton({ d.review(false) }) { Text("却下") }
                            }
                        }
                        Panel.RECOVERY, Panel.CONFLICT -> Versions(d)
                        Panel.ATTACHMENT -> AttachmentPreview(d)
                        Panel.SOURCES -> Sources(d) { path, open -> Item(path, run = open) }
                        else -> Unit
                    }
                    if (d.problem.isNotEmpty()) Text(d.problem, color = color.error)
                    if (d.busy) LinearProgressIndicator(Modifier.fillMaxWidth())
                }
            }
        }
    }
}

@Composable private fun Header(title: String) {
    Text(title, style = MaterialTheme.typography.titleLarge, fontWeight = FontWeight.SemiBold,
        modifier = Modifier.padding(vertical = 8.dp))
}
@Composable private fun Item(title: String, subtitle: String? = null, run: () -> Unit) {
    Column(Modifier.fillMaxWidth().clickable(onClick = run).padding(vertical = 13.dp)) {
        Text(title, fontSize = 16.sp, fontWeight = FontWeight.Medium)
        if (!subtitle.isNullOrBlank()) Text(subtitle, maxLines = 2, overflow = TextOverflow.Ellipsis,
            color = MaterialTheme.colorScheme.onSurfaceVariant, style = MaterialTheme.typography.bodySmall)
    }
}
@Composable private fun Notes(d: Desk, list: LazyListState, sheet: Boolean, open: (String, SearchPosition) -> Unit) {
    val focus = remember { androidx.compose.ui.focus.FocusRequester() }
    LaunchedEffect(sheet) { if (sheet) focus.requestFocus() }
    OutlinedTextField(value = d.query, onValueChange = d::search, singleLine = true, modifier = Modifier.fillMaxWidth().focusRequester(focus),
        shape = RoundedCornerShape(16.dp), placeholder = { Text("ノート・別名・本文を検索") },
        leadingIcon = { Icon(Icons.Default.Search, "検索") },
        trailingIcon = { IconButton({ d.refreshLibrary() }, enabled = !d.indexing) { Icon(Icons.Default.Refresh, "一覧を更新") } })
    val query = d.query
    val page = d.searchPage
    val hits = d.hits
    val next = d.nextPage
    if (d.indexing || d.searchLoading) LinearProgressIndicator(Modifier.fillMaxWidth())
    if (query.isNotBlank()) {
        val error = d.searchError
        if (error != null) {
            Text(error, color = MaterialTheme.colorScheme.error)
            TextButton({ d.search(query) }) { Text("再試行") }
        }
        if (page.previous != null || next != null) {
            Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                TextButton({ page.previous?.let(d::turnPage) }, enabled = page.previous != null) { Text("前へ") }
                Text(if (d.searchLoading && hits.isEmpty()) "検索中…" else page.range(hits.size),
                    Modifier.weight(1f), textAlign = TextAlign.Center, style = MaterialTheme.typography.labelLarge)
                TextButton({ next?.let(d::turnPage) }, enabled = next != null) { Text("次へ") }
            }
        } else if (!d.searchLoading && !d.indexing && error == null) {
            Text(if (hits.isEmpty()) "一致するノートはありません" else page.range(hits.size),
                modifier = Modifier.padding(vertical = 8.dp), style = MaterialTheme.typography.labelLarge)
        }
    }
    var previous by remember { mutableStateOf(query to page) }
    LaunchedEffect(query, page, d.restoreList, hits.isNotEmpty()) {
        if (hits.isEmpty()) return@LaunchedEffect
        val restore = d.restoreList
        if (restore?.sheet == sheet && query == restore.query && page === restore.page) {
            list.scrollToItem(restore.restoredIndex(hits), restore.offset)
            if (d.restoreList === restore) d.restoreList = null
        } else if (previous.first != query || previous.second !== page) list.scrollToItem(0)
        previous = query to page
    }
    LazyColumn(Modifier.fillMaxSize(), state = list) {
        items(hits, key = { it.path }) { hit ->
            val selected = d.note.path == hit.path
            val tint = if (selected) MaterialTheme.colorScheme.primary.copy(alpha = .1f) else Color.Transparent
            Box(Modifier.background(tint, RoundedCornerShape(10.dp)).padding(horizontal = 8.dp)) {
                Item(hit.path.removeSuffix(".md"), hit.snippet) {
                    val top = list.firstVisibleItemIndex
                    if (d.query == query && d.searchPage === page) {
                        open(hit.path, SearchPosition(query, page, top, list.firstVisibleItemScrollOffset, sheet,
                            hits.getOrNull(top)?.path))
                    }
                }
            }
        }
    }
}

@Composable private fun Commands(d: Desk, editor: NativeEditor, attach: () -> Unit) {
    var name by remember { mutableStateOf(d.note.path.removeSuffix(".md")) }
    var confirm by remember { mutableStateOf(false) }
    Header("ノートの操作")
    Row(Modifier.horizontalScroll(rememberScrollState()), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        Mode.entries.forEach { mode ->
            FilterChip(selected = d.mode == mode, onClick = { d.mode = mode; d.panel = Panel.CLOSED }, label = { Text(mode.title) })
        }
    }
    Text("ライブではタスクの [ ] をタップして完了を切り替え、閲覧ではノートへのリンクや添付をタップして開けます。",
        style = MaterialTheme.typography.bodySmall)
    OutlinedTextField(name, { name = it }, modifier = Modifier.fillMaxWidth(), label = { Text("ファイル名") })
    TextButton({ d.rename(name) }) { Text("名前を変更") }
    Item("添付を挿入") { d.panel = Panel.CLOSED; attach() }
    val (start, end) = remember(d.display) { minOf(d.cursor, d.cursorEnd) to maxOf(d.cursor, d.cursorEnd) }
    val selected = start in 0 until end && end <= d.source.length
    Text("同梱コマンド", style = MaterialTheme.typography.titleMedium)
    Text(if (selected) "選択範囲だけを同梱の JavaScript に渡します。本文の変更は承認後に反映されます。"
        else "本文を選択してからコマンドを開いてください。", style = MaterialTheme.typography.bodySmall)
    for (command in BundledCommand.entries) {
        val canRun = selected && !editor.composing && !d.dirty && !d.busy &&
            (d.mode != Mode.READ || command == BundledCommand.TASK_LIST)
        TextButton({
            if (!editor.composing && !d.dirty) d.command(command, start, end)
        }, enabled = canRun) { Text(command.title) }
    }
    if (d.lastApproved != null) Item("直前の提案を取り消す") { d.undoCommand() }
    Item("提案と変更を確認", "確認待ちの提案をまとめて承認・却下します。") { d.openReview(false) }
    Item("承認の取り消し", "承認済みの提案を新しい順に表示します。") { d.openReview(true) }
    Item("下書きと版の履歴") { d.recoveries() }
    Item("削除・移動前のノートを復元") { d.panel = Panel.MISSING }
    if (d.hasSyncHistory) Item("Sanukite Sync の履歴") { d.panel = Panel.SYNC_HISTORY }
    if (d.dirty) Item("編集内容を別名で保存") { d.copyRecovery(d.source) }
    TextButton({ if (confirm) d.trash() else confirm = true }) {
        Text(if (confirm) "このノートを本当に削除する" else "削除", color = MaterialTheme.colorScheme.error)
    }
}

@Composable private fun ColumnScope.CommandListPanel(d: Desk) {
    val result = d.commandList ?: return
    Header(BundledCommand.TASK_LIST.title)
    Text(result.source + "　" + result.items.size + " 件", style = MaterialTheme.typography.bodySmall,
        color = MaterialTheme.colorScheme.onSurfaceVariant)
    LazyColumn(Modifier.fillMaxWidth().weight(1f)) {
        if (result.items.isEmpty()) item {
            Text("選択範囲に未完了のタスクはありません。", Modifier.padding(vertical = 20.dp))
        }
        items(result.items) { row ->
            SelectionContainer {
                Column(Modifier.fillMaxWidth().padding(vertical = 12.dp)) {
                    Text(row.title, style = MaterialTheme.typography.bodyLarge)
                    if (!row.description.isNullOrBlank()) Text(row.description,
                        style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                }
            }
            HorizontalDivider()
        }
    }
    TextButton(d::closePanel, Modifier.align(Alignment.End)) { Text("閉じる") }
}

@Composable private fun Vault(d: Desk, store: PlayStore) {
    val live = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocumentTree()) {
        if (it != null) d.copyIn(it, live = true)
    }
    val choose = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocumentTree()) { if (it != null) d.copyIn(it) }
    val export = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocumentTree()) { if (it != null) d.export(it) }
    var name by remember { mutableStateOf("") }
    Header("Vault 管理")
    d.vaults.forEach { Item(it, if (it == d.vaultName) "現在の Vault" else null) { d.openVault(it) } }
    OutlinedTextField(name, { name = it }, modifier = Modifier.fillMaxWidth(), label = { Text("新しい Vault の名前") })
    Button({ d.openVault(name, true) }, enabled = name.isNotBlank()) { Text("端末に作成") }
    Item("外部フォルダを開く", "作業用コピーを保持し、編集したノートを書き戻します。保存先の同期は OS が担当します。") { live.launch(null) }
    Item("フォルダを取り込む", "端末にコピーします。元のフォルダは更新しません。") { choose.launch(null) }
    if (d.hasTree) Item("前回のフォルダを別の Vault に取り込む") { d.copyIn() }
    Item("Vault を書き出す", "選んだ場所に新規フォルダを作成") { export.launch(null) }
    Item("HTML アプリとソース", "Vault 内の HTML を表示し、HTML・CSS・JavaScript・JSON のソースを編集します。") { d.listSources() }
    Item("同期", d.connection) { d.panel = Panel.SYNC }
    Item("設定　広告", if (store.removed) "削除済み" else "購入・復元") { d.panel = Panel.AD }
    if (store.confirmed && !store.removed && d.official.canShowSponsor) Sponsor()
}
@Composable private fun Sponsor() {
    val context = LocalContext.current
    val contact = BuildConfig.SPONSOR_REPORT
    if (BuildConfig.SPONSOR.isBlank() || contact.isBlank()) return
    Surface(color = MaterialTheme.colorScheme.surfaceContainer, shape = RoundedCornerShape(14.dp)) {
        Column(Modifier.padding(16.dp)) {
            Text("広告　" + BuildConfig.SPONSOR, fontWeight = FontWeight.Bold)
            Text("無料版の共通スポンサー枠です。利用情報は使いません。")
            TextButton({
                val report = Intent(Intent.ACTION_SENDTO, Uri.parse("mailto:$contact"))
                runCatching { context.startActivity(report) }
            }) { Text("広告を報告　$contact") }
        }
    }
}
@Composable private fun Ads(store: PlayStore) {
    Header("設定　広告")
    Text("広告削除は同じ Google Play アカウントで復元できる買い切りです。iOS には引き継がれません。")
    if (store.removed) Text("購入済み")
    else if (!store.enabled) Text("このビルドでは販売していません。")
    else Button({ store.purchase() }, enabled = store.confirmed && store.price.isNotBlank()) {
        Text("広告を削除　" + store.price)
    }
    if (store.enabled) TextButton({ store.restore() }) { Text("購入を復元") }
    Text(store.message)
}
@Composable private fun Sync(d: Desk, store: PlayStore) {
    var invite by remember { mutableStateOf("") }
    var pin by remember(invite) { mutableStateOf("") }
    val context = LocalContext.current
    Header("同期先")
    Text(d.vaultName + "　" + d.connection)
    if (d.external) {
        val reconnect = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocumentTree()) {
            if (it != null) d.scanFolder(it)
        }
        if (d.problem.isNotEmpty()) Text(d.problem, color = MaterialTheme.colorScheme.error)
        Text("端末のコピーはオフラインでも編集できます。全体の照合で Markdown と対応する添付（各 50 MiB まで）を両方向に反映し、未送信分も再試行します。見つからない原本は削除・再作成しません。")
        if (d.scanningFolder) {
            LinearProgressIndicator(Modifier.fillMaxWidth())
            TextButton({ d.stopScan() }) { Text("照合を中断") }
        } else {
            Button({ d.scanFolder() }) { Text("フォルダ全体を照合") }
            TextButton({ d.sync() }) { Text("現在のノートを再照合") }
            TextButton({ reconnect.launch(null) }) { Text("同じフォルダを選び直して再接続") }
        }
        if (d.folderIssues.isNotEmpty()) {
            var page by remember(d.folderIssues) { mutableIntStateOf(0) }
            val pageSize = 20
            Header("要確認　${d.folderIssues.size} 件")
            if (d.folderIssues.size > pageSize) Row {
                TextButton({ page-- }, enabled = page > 0) { Text("前へ") }
                TextButton({ page++ }, enabled = (page + 1) * pageSize < d.folderIssues.size) { Text("次へ") }
            }
            d.folderIssues.drop(page * pageSize).take(pageSize).forEach { issue ->
                Text(issue.path, fontWeight = FontWeight.Medium)
                if (issue.conflict) {
                    Text("端末版を別名で残し、元の名前で外部版を取り込みます。")
                    TextButton({ d.keepBoth(issue.path) }, enabled = !d.scanningFolder && !d.busy) { Text("両方を保持") }
                } else Text(issue.reason ?: "保存先や編集状態を確認してもう一度照合してください。")
            }
        }
        TextButton({ d.detachTree() }) { Text("端末のコピーを残して接続解除") }
        return
    }
    if (d.linked) SyncSummary(d)
    if (!d.linked || d.provider == "official") OfficialPlan(d, store)
    if (!d.linked) {
        Providers(d)
        Header("Sanukite Server")
        var origin by remember(invite) { mutableStateOf<String?>(null) }
        LaunchedEffect(invite) {
            if (invite.isNotBlank()) origin = d.inviteOrigin(invite)
        }
        Text("接続後に保存先と同期する内容を確認できます。同期後はサーバー管理者が本文と添付を閲覧できる場合があります。")
        Button(onClick = {
            GmsBarcodeScanning.getClient(context).startScan().addOnSuccessListener {
                invite = it.rawValue.orEmpty()
                pin = ""
            }.addOnFailureListener { d.problem = "招待文字列を貼り付けてください" }
        }) { Text("招待 QR を読み取る") }
        OutlinedTextField(invite, { invite = it }, label = { Text("招待文字列") }, singleLine = true,
            visualTransformation = androidx.compose.ui.text.input.PasswordVisualTransformation())
        origin?.let {
            if (it.isEmpty()) Text("招待文字列を確認してください。", color = MaterialTheme.colorScheme.error)
            else Text("接続先  $it")
        }
        val valid = !origin.isNullOrEmpty()
        OutlinedTextField(pin, { if (it.length <= 12) pin = it }, enabled = valid, label = { Text("PIN（設定された招待のみ）") },
            keyboardOptions = androidx.compose.foundation.text.KeyboardOptions(keyboardType = androidx.compose.ui.text.input.KeyboardType.NumberPassword),
            singleLine = true, visualTransformation = androidx.compose.ui.text.input.PasswordVisualTransformation())
        Button({ d.pair(invite, pin); invite = ""; pin = "" }, enabled = valid && !d.busy) { Text("接続して内容を確認") }
    }
}
@Composable private fun ColumnScope.ProposalReview(d: Desk) {
    val history = d.reviewHistory
    val proposals = d.reviewItems
    var open by remember(proposals) { mutableStateOf<String?>(null) }
    Header(if (history) "承認の取り消し" else "提案と変更")
    Text(if (history) "承認済みの提案を新しい順に最大 50 件表示します。後から編集した版は保護されます。"
        else "ノート名を押して差分を確認し、処理する提案にチェックを入れてください。",
        style = MaterialTheme.typography.bodySmall)
    if (d.busy) LinearProgressIndicator(Modifier.fillMaxWidth())
    LazyColumn(Modifier.fillMaxWidth().weight(1f)) {
        if (proposals.isEmpty()) item {
            Text(if (history) "取り消せる承認はありません。" else "確認待ちの提案はありません。",
                Modifier.padding(vertical = 20.dp))
        }
        items(proposals, key = { it.id }) { item ->
            val done = item.id in d.reviewDone
            Row(verticalAlignment = Alignment.CenterVertically) {
                Checkbox(checked = item.id in d.reviewSelected, enabled = !done && !d.busy,
                    onCheckedChange = { d.selectProposal(item.id, it) },
                    modifier = Modifier.semantics { contentDescription = "${item.path} を選択" })
                Column(Modifier.weight(1f).clickable { open = if (open == item.id) null else item.id }
                    .padding(vertical = 10.dp)) {
                    Text(item.path.removeSuffix(".md"), fontWeight = FontWeight.Medium, maxLines = 2,
                        overflow = TextOverflow.Ellipsis)
                    Text(item.source + "　" + (d.reviewStatus[item.id] ?: if (history) "承認済み" else "確認待ち"),
                        style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                }
            }
            if (open == item.id) {
                val diff = remember(item) { replacement(item.before, item.after) }
                SelectionContainer {
                    Text(diff, fontFamily = FontFamily.Monospace, fontSize = 13.sp,
                        modifier = Modifier.fillMaxWidth().background(MaterialTheme.colorScheme.surfaceContainer).padding(10.dp))
                }
            }
            HorizontalDivider()
        }
    }
    if (d.problem.isNotEmpty()) Text(d.problem, color = MaterialTheme.colorScheme.error)
    Row(Modifier.horizontalScroll(rememberScrollState()), verticalAlignment = Alignment.CenterVertically) {
        val chosen = d.reviewSelected.isNotEmpty() && !d.busy
        Button({ d.processReview(if (history) "undo" else "approve") }, enabled = chosen) {
            Text(if (history) "選択分を取り消す" else "選択分を承認")
        }
        if (!history) TextButton({ d.processReview("reject") }, enabled = chosen) { Text("選択分を却下") }
        TextButton({ d.selectAllProposals() }, enabled = proposals.isNotEmpty() && !d.busy) { Text("すべて選択／解除") }
        TextButton({ d.openReview(!history) }, enabled = !d.busy) { Text(if (history) "提案に戻る" else "承認履歴") }
    }
}

@Composable private fun AttachmentPreview(d: Desk) {
    val item = d.attachment ?: return
    val context = LocalContext.current
    Header(item.path.substringAfterLast('/'))
    Text(item.path + "　" + Formatter.formatShortFileSize(context, item.size), style = MaterialTheme.typography.bodySmall,
        color = MaterialTheme.colorScheme.onSurfaceVariant)
    val picture = d.picture
    if (picture != null) {
        val pixels = remember(picture) { picture.asImageBitmap() }
        Image(pixels, item.path, Modifier.fillMaxWidth(), contentScale = ContentScale.FillWidth)
    } else if (item.type in PREVIEW_IMAGES || item.type == "svg") {
        Text("この画像はアプリ内で表示できません。別のアプリで開いてください。")
    }
    Button({
        // The viewer receives read access to this single file, never to the Vault.
        val type = mediaType(item.type)
        val opened = type != null && runCatching {
            val uri = FileProvider.getUriForFile(context, context.packageName + ".attachments", item.file)
            context.startActivity(Intent(Intent.ACTION_VIEW).setDataAndType(uri, type)
                .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION))
        }.isSuccess
        if (!opened) d.problem = "この形式を開けるアプリがありません。"
    }) { Text("別のアプリで開く") }
}

@Composable private fun Compare(title: String, text: String) {
    Text(title, fontWeight = FontWeight.Bold)
    SelectionContainer { Text(text, modifier = Modifier.fillMaxWidth().background(MaterialTheme.colorScheme.surfaceContainer)
        .padding(10.dp)) }
}
@Composable private fun Versions(d: Desk) {
    val conflict = d.panel == Panel.CONFLICT
    Header(if (conflict) "同期の競合" else "下書きと版の履歴")
    if (!conflict && d.hasSyncHistory) Item("Sanukite Sync の履歴") { d.panel = Panel.SYNC_HISTORY }
    if (d.records.isEmpty()) Text("該当する版はありません")
    for (record in d.records) {
        val id = record.getString("id")
        Text(record.optString("path", d.note.path))
        if (conflict) {
            fun version(key: String) = if (record.isNull(key)) "（削除）" else record.getString(key)
            Compare("この端末", version("local"))
            Compare("リモート", version("remote"))
            val choices = record.getJSONArray("choices").let { items ->
                List(items.length()) { items.getString(it) }
            }
            var merged by remember(id) { mutableStateOf(if (record.isNull("local")) version("remote") else version("local")) }
            var saving by remember(id) { mutableStateOf<String?>(null) }
            if ("manual" in choices) OutlinedTextField(merged, { merged = it }, label = { Text("手動統合") })
            Row(Modifier.horizontalScroll(rememberScrollState())) {
                for (choice in choices) {
                    val title = when (choice) {
                        "both" -> "両方を保持"
                        "local" -> "端末"
                        "remote" -> "リモート"
                        else -> "統合"
                    }
                    TextButton({
                        if (choice == "both") d.resolveConflict(id, choice, merged) else saving = choice
                    }) { Text(title) }
                }
            }
            saving?.let { choice ->
                val title = when (choice) {
                    "local" -> "端末の版を採用しますか？"
                    "remote" -> "リモートの版を採用しますか？"
                    else -> "統合した内容を保存しますか？"
                }
                AlertDialog(onDismissRequest = { saving = null }, title = { Text(title) },
                    text = { Text(if (choice != "manual" && record.isNull(choice))
                        "このファイルを削除します。" else "両方の版を選んだ内容で置き換えます。") },
                    dismissButton = { TextButton({ saving = null }) { Text("キャンセル") } },
                    confirmButton = { TextButton({ saving = null; d.resolveConflict(id, choice, merged) }) { Text("適用") } })
            }
        } else {
            val text = record.getString("text")
            Compare("保存内容", text)
            // Only a draft carries its path. A restored draft is discarded, history is kept.
            TextButton({ d.copyRecovery(text, id.takeIf { record.has("path") }) }) { Text("新規メモとして復元") }
        }
    }
}
