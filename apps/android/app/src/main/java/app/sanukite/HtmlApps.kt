package app.sanukite

import android.annotation.SuppressLint
import android.content.Context
import android.graphics.Bitmap
import android.graphics.Typeface
import android.net.Uri
import android.os.Build
import android.text.InputType
import android.text.format.Formatter
import android.view.Gravity
import android.view.View
import android.view.inputmethod.EditorInfo
import android.webkit.ConsoleMessage
import android.webkit.GeolocationPermissions
import android.webkit.JsPromptResult
import android.webkit.JsResult
import android.webkit.PermissionRequest
import android.webkit.RenderProcessGoneDetail
import android.webkit.WebChromeClient
import android.webkit.WebResourceRequest
import android.webkit.WebResourceResponse
import android.webkit.WebSettings
import android.webkit.WebView
import android.webkit.WebViewClient
import android.webkit.WebViewRenderProcess
import android.webkit.WebViewRenderProcessClient
import android.widget.EditText
import androidx.annotation.RequiresApi
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.ArrowBack
import androidx.compose.material.icons.filled.Close
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.toArgb
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.core.widget.doAfterTextChanged
import java.io.ByteArrayInputStream

/**
 * An HTML page of the Vault and its source files, over the whole window. The page is drawn without
 * scripts until the person allows exactly this version. The source is edited in a native field.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun HtmlApp(d: Desk) {
    val file = d.sourceFile ?: return
    val color = MaterialTheme.colorScheme
    val entry = d.sourceEntry
    val page = d.page
    val source = d.sourceShown || entry == null
    var editor by remember { mutableStateOf<EditText?>(null) }
    val code = editorTypeface(d.preferences.codeFont, code = true)
    var allowing by remember(page) { mutableStateOf(false) }
    val context = LocalContext.current
    fun typed() = editor?.text?.toString() ?: file.text
    Surface(Modifier.fillMaxSize(), color = color.surface) {
        Column(Modifier.fillMaxSize().safeDrawingPadding().imePadding()) {
            Row(Modifier.fillMaxWidth().padding(horizontal = 4.dp), verticalAlignment = Alignment.CenterVertically) {
                IconButton(onClick = d::closePanel) { Icon(Icons.AutoMirrored.Filled.ArrowBack, tr("Close")) }
                Column(Modifier.weight(1f)) {
                    Text(if (source) file.path else entry.orEmpty(), fontWeight = FontWeight.SemiBold,
                        maxLines = 1, overflow = TextOverflow.Ellipsis)
                    Text(when {
                        source && d.sourceDirty -> tr("Unsaved")
                        source -> tr("Source")
                        page == null -> tr("Preview unavailable")
                        page.running -> tr("Running")
                        page.display == null && d.scripts.mayRun(page) -> tr("Loading…")
                        page.leaky -> tr("Scripts disabled. WebView could not block network access.")
                        page.scripts -> if (page.canGrant) tr("Scripts paused") else tr("Scripts disabled")
                        else -> tr("Preview")
                    }, style = MaterialTheme.typography.labelSmall, color = color.primary)
                }
                if (source) TextButton({ d.saveSource(typed()) }, enabled = d.sourceDirty) { Text(tr("Save")) }
                if (entry != null) TextButton({ d.showPage(source) }) { Text(if (source) tr("Preview") else tr("Source")) }
            }
            if (!source && page != null && page.scripts && page.canGrant) PageControls(d, page) { allowing = true }
            val files = page?.files.orEmpty()
            if (source && files.size > 1) {
                Row(Modifier.horizontalScroll(rememberScrollState()).padding(horizontal = 12.dp),
                    horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    val folder = entry.orEmpty().substringBeforeLast('/', "").length.let { if (it == 0) 0 else it + 1 }
                    files.forEach { path ->
                        Chip(path == file.path, { if (path != file.path) d.editSource(path) }, path.drop(folder))
                    }
                }
            }
            for ((message, failure) in listOf(d.sourceNotice to false, d.problem to true)) {
                if (message.isEmpty()) continue
                Surface(color = if (failure) color.errorContainer else color.surfaceContainer) {
                    Row(Modifier.fillMaxWidth().padding(start = 12.dp), verticalAlignment = Alignment.CenterVertically) {
                        Text(message, Modifier.weight(1f), maxLines = 4, overflow = TextOverflow.Ellipsis,
                            style = MaterialTheme.typography.bodySmall)
                        if (!failure && page?.display?.proposals.orEmpty().isNotEmpty())
                            TextButton({ d.sourceNotice = ""; d.openReview(false) }, enabled = !d.busy) { Text(tr("Review")) }
                        if (!failure && d.sourceClash && d.sourceDirty)
                            TextButton({ d.copySource(typed()) }) { Text(tr("Save as a copy")) }
                        IconButton({ if (failure) d.problem = "" else d.sourceNotice = "" }) {
                            Icon(Icons.Default.Close, tr("Close"))
                        }
                    }
                }
            }
            HorizontalDivider(color = color.outlineVariant.copy(alpha = .45f))
            Box(Modifier.fillMaxWidth().weight(1f)) {
                // A page that runs keeps its state while its source is in front of it.
                if (page != null && (!source || page.running)) {
                    val display = page.display
                    if (display != null) key(display) { PageView(d, display, shown = !source) }
                    else LaunchedEffect(page) { d.scripts.show(page, context) }
                }
                when {
                    source -> key(file.path, d.sourceLoad) {
                        AndroidView(modifier = Modifier.fillMaxSize(),
                            factory = { context ->
                                sourceEditor(context, d, file.text).also { editor = it; d.sourceField = it }
                            },
                            update = {
                                if (it.typeface != code) it.typeface = code
                                it.setTextColor(color.onSurface.toArgb())
                                it.highlightColor = color.primary.copy(alpha = .3f).toArgb()
                            },
                            onRelease = {
                                // The view is rebuilt on rotation and on every switch to the page.
                                if (d.sourceFile === file && d.sourceDirty) d.sourceState = it.onSaveInstanceState()
                                if (editor === it) editor = null
                                if (d.sourceField === it) d.sourceField = null
                            })
                    }
                    page == null -> Column(Modifier.padding(20.dp), verticalArrangement = Arrangement.spacedBy(12.dp)) {
                        Text(d.pageError.ifEmpty { tr("Couldn’t display this page.") },
                            Modifier.semantics { liveRegion = LiveRegionMode.Polite })
                        Button({ d.checkSource() }) { Text(tr("Reload")) }
                        TextButton({ d.showPage(false) }) { Text(tr("Open source")) }
                    }
                }
            }
            if (!source && page != null && page.skipped > 0) {
                Text(tr("Skipped resources: {0}", page.skipped),
                    Modifier.padding(horizontal = 16.dp, vertical = 6.dp),
                    style = MaterialTheme.typography.bodySmall, color = color.onSurfaceVariant)
            }
        }
    }
    val display = page?.display
    if (display != null && display.scripts) {
        LaunchedEffect(display) { d.scripts.watch(display) }
        LaunchedEffect(display, d.panel, d.reviewDone) { d.scripts.tell(display) }
    }
    if (allowing && page != null) PagePermission(page, { allowing = false }) { allowing = false; d.scripts.allow(page) }
    if (page != null && d.scripts.picking != null) PathPicker(tr("Share a note with “{0}”", page.entry), d.notePaths, "",
        { d.scripts.choose(null) }, notes = true) { d.scripts.choose(it) }
    if (d.sourceLeaving != null) {
        AlertDialog(onDismissRequest = { d.settleSource(null, "") },
            title = { Text(tr("Unsaved changes")) },
            text = {
                Text(if (d.sourceClash) tr("This file changed outside the app. Your text can be saved as a copy beside it.")
                    else tr("Save changes to “{0}”?", file.path))
            },
            confirmButton = { TextButton({ d.settleSource(true, typed()) }) {
                Text(tr(if (d.sourceClash) "Save as a copy" else "Save"))
            } },
            dismissButton = {
                Row {
                    TextButton({ d.settleSource(null, "") }) { Text(tr("Cancel")) }
                    TextButton({ d.settleSource(false, "") }) { Text(tr("Discard")) }
                }
            })
    }
}

/** HTML, CSS, JavaScript and JSON files of the Vault, or the files a link may mean. */
@Composable
fun Sources(d: Desk, item: @Composable (String, () -> Unit) -> Unit) {
    PanelTitle(tr("HTML apps and source"), d::closePanel)
    if (d.sources.isEmpty()) EmptyPlace(tr("No HTML, CSS, JavaScript or JSON files in this vault."))
    d.sources.forEach { path -> item(path) { d.openSource(path) } }
}

/** What the person can do with the scripts of a page. */
@Composable
private fun PageControls(d: Desk, page: HtmlPage, ask: () -> Unit) {
    val display = page.display
    Row(Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()).padding(horizontal = 12.dp),
        horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
        if (display != null && display.scripts) {
            Button({ d.scripts.stop(page) }) { Text(tr("Stop")) }
            TextButton({ d.scripts.share(display) }) { Text(tr("Choose a note")) }
        } else if (display != null) {
            Button({ if (page.granted) d.scripts.run(page) else ask() }) {
                Text(if (page.granted) tr("Resume") else tr("Run this version…"))
            }
            if (page.granted) TextButton({ d.scripts.revoke(page) }) { Text(tr("Revoke permission")) }
        }
    }
}

/** Only this sheet lets a version of a page run on this device. A page, an answer of an AI or a synced file cannot. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun PagePermission(page: HtmlPage, close: () -> Unit, allow: () -> Unit) {
    val context = LocalContext.current
    ModalBottomSheet(onDismissRequest = close, sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true),
        containerColor = MaterialTheme.colorScheme.surface, dragHandle = null) {
        SheetHandle(close)
        Column(Modifier.fillMaxWidth().padding(horizontal = 20.dp)) {
            PanelTitle(tr("Run “{0}”", page.entry), close, back = null)
            Column(Modifier.weight(1f, fill = false).verticalScroll(rememberScrollState()),
                verticalArrangement = Arrangement.spacedBy(4.dp)) {
                Text(tr("Run JavaScript in this vault?"), fontWeight = FontWeight.Medium)
                Text(tr("The app can read selected notes and suggest edits. Saving requires your approval. Network and other files are blocked. Changes to the app require new permission."))
                Header(tr("Files ({0})", page.contents.size))
                page.contents.forEach { Text(it.path + "　" + Formatter.formatShortFileSize(context, it.size)) }
                for ((title, paths) in listOf("Missing files" to page.missing, "Blocked external files" to page.blocked)) {
                    if (paths.isEmpty()) continue
                    Header(tr(title))
                    paths.take(20).forEach { Text(it) }
                }
            }
            Row(Modifier.fillMaxWidth().padding(vertical = 12.dp), horizontalArrangement = Arrangement.spacedBy(8.dp, Alignment.End)) {
                TextButton(close) { Text(tr("Cancel")) }
                Button(allow) { Text(tr("Run")) }
            }
        }
    }
}

@Composable
private fun PageView(d: Desk, display: PageDisplay, shown: Boolean) {
    val context = LocalContext.current
    // A device can be without a WebView package, for example while the system updates it.
    val view = remember { runCatching { pageView(context, d, display) }.getOrNull() }
    if (view == null) {
        LaunchedEffect(Unit) { d.pageFailed(display.page, tr("WebView is unavailable on this device.")) }
        return
    }
    AndroidView(factory = { view }, modifier = Modifier.fillMaxSize(),
        update = { it.visibility = if (shown) View.VISIBLE else View.GONE },
        onRelease = { d.scripts.end(display) })
}

/** Rests while nobody sees it: behind its source, and while the app is in the background. */
@SuppressLint("ViewConstructor")
private class PageWebView(context: Context, private val display: PageDisplay) : WebView(context) {
    override fun onVisibilityAggregated(isVisible: Boolean) {
        super.onVisibilityAggregated(isVisible)
        display.visible = isVisible
        if (display.over) return
        if (isVisible) onResume() else onPause()
    }
}

/** Takes from a web view everything that a page of a vault does not need. */
@SuppressLint("SetJavaScriptEnabled")
internal fun confine(view: WebView, scripts: Boolean) {
    view.settings.apply {
        javaScriptEnabled = scripts
        javaScriptCanOpenWindowsAutomatically = false
        blockNetworkLoads = true
        allowFileAccess = false
        allowContentAccess = false
        // A page finds its storage empty: every showing has another origin, and forgetPages empties what is left.
        domStorageEnabled = scripts
        safeBrowsingEnabled = false
        mediaPlaybackRequiresUserGesture = true
        mixedContentMode = WebSettings.MIXED_CONTENT_NEVER_ALLOW
        cacheMode = WebSettings.LOAD_NO_CACHE
        setGeolocationEnabled(false)
        setSupportMultipleWindows(false)
    }
    view.importantForAutofill = View.IMPORTANT_FOR_AUTOFILL_NO_EXCLUDE_DESCENDANTS
    view.setDownloadListener { _, _, _, _, _ -> }
}

/**
 * A web view for one showing of a page. Every request is answered here from the copy the core holds, so nothing is left to
 * load from the network or the disk. It has no object of the app. A page that runs gets one end of a message channel.
 */
private fun pageView(context: Context, d: Desk, display: PageDisplay): WebView {
    val page = display.page
    val view = PageWebView(context, display)
    confine(view, display.scripts)
    view.settings.builtInZoomControls = true
    view.settings.displayZoomControls = false
    view.webViewClient = object : WebViewClient() {
        override fun shouldInterceptRequest(view: WebView, request: WebResourceRequest) = pageResponse(display, request)
        // A link leads to another file of this page or nowhere.
        override fun shouldOverrideUrlLoading(view: WebView, request: WebResourceRequest) = !local(display, request.url) ||
            // Anything but a page would end the one that runs and show nothing.
            display.scripts && !Regex("(?i).*\\.html?").matches(request.url.path.orEmpty())
        override fun onPageStarted(view: WebView, url: String, favicon: Bitmap?) = display.started(url)
        override fun onPageFinished(view: WebView, url: String) =
            display.finished(url) { port, message -> d.scripts.receive(display, port, message) }
        override fun onRenderProcessGone(view: WebView, detail: RenderProcessGoneDetail): Boolean {
            display.dead = true
            when {
                display.over -> display.release()
                // Android takes the memory of what nobody sees. The page begins anew when somebody does.
                !display.visible -> d.scripts.end(display)
                else -> d.pageFailed(page, tr("The page stopped responding."))
            }
            return true
        }
    }
    view.webChromeClient = object : WebChromeClient() {
        override fun onPermissionRequest(request: PermissionRequest) = request.deny()
        override fun onGeolocationPermissionsShowPrompt(origin: String, callback: GeolocationPermissions.Callback) =
            callback.invoke(origin, false, false)
        override fun onJsAlert(view: WebView, url: String, message: String, result: JsResult) = refuse(result)
        override fun onJsConfirm(view: WebView, url: String, message: String, result: JsResult) = refuse(result)
        override fun onJsPrompt(view: WebView, url: String, message: String, value: String?, result: JsPromptResult) = refuse(result)
        override fun onJsBeforeUnload(view: WebView, url: String, message: String, result: JsResult): Boolean {
            result.confirm()
            return true
        }
        // What a page writes there can be from a note, and the log of the system is no place for it.
        override fun onConsoleMessage(message: ConsoleMessage) = true
        private fun refuse(result: JsResult): Boolean {
            result.cancel()
            return true
        }
    }
    if (Build.VERSION.SDK_INT >= 29) view.setWebViewRenderProcessClient(EndHanging(d, display))
    display.view = view
    view.loadUrl(pageAddress(display.host, page.start))
    return view
}

/** Ends a page that answers nobody. Android tells every few seconds that it still hangs, and the first time can be a page
 *  that only has much to do. */
@RequiresApi(29)
private class EndHanging(private val d: Desk, private val display: PageDisplay) : WebViewRenderProcessClient() {
    private var told = 0
    override fun onRenderProcessUnresponsive(view: WebView, renderer: WebViewRenderProcess?) {
        // The end of the process tells the person what happened.
        if (!display.over && ++told > 1 && renderer?.terminate() != true)
            d.pageFailed(display.page, tr("The page stopped responding."))
    }
    override fun onRenderProcessResponsive(view: WebView, renderer: WebViewRenderProcess?) { told = 0 }
}

private fun local(display: PageDisplay, address: Uri) =
    address.scheme == "https" && address.host == display.host && address.port == -1

/** Called on a thread of the web view. A request never goes without an answer: that would let it continue. */
private fun pageResponse(display: PageDisplay, request: WebResourceRequest): WebResourceResponse {
    val page = display.page
    if (display.over || request.method != "GET" || !local(display, request.url)) return refusal(403)
    val whole = request.isForMainFrame
    val asset = try { page.vault.asset(page, request.url.encodedPath.orEmpty(), display.scripts, shim = display.scripts && whole) }
        catch (_: Exception) { return refusal(404) }
    if (!display.scripts) return served(asset, scripts = false)
    val html = asset.type.startsWith("text/html")
    // A picture as a document of its own would run what is in it without the guard.
    if (whole && !html) return refusal(403)
    val bytes = if (!html) asset.bytes
        else runCatching { if (whole) guardedPage(asset.bytes) else tamePage(asset.bytes) }.getOrNull() ?: return refusal(403)
    return served(PageAsset(asset.type, bytes, asset.policy, asset.features), scripts = true)
}
internal fun refusal(status: Int) = WebResourceResponse("text/plain", "utf-8", status, if (status == 404) "Not Found" else "Forbidden",
    mapOf("Cache-Control" to "no-store"), ByteArrayInputStream(ByteArray(0)))
internal fun served(asset: PageAsset, scripts: Boolean): WebResourceResponse {
    val (type, charset) = contentType(asset.type)
    return WebResourceResponse(type, charset, 200, "OK", mapOf(
        // Two policies, and both hold.
        "Content-Security-Policy" to if (scripts) asset.policy + ", " + PAGE_TRUST else asset.policy,
        "Permissions-Policy" to asset.features, "X-DNS-Prefetch-Control" to "off",
        "X-Content-Type-Options" to "nosniff", "Referrer-Policy" to "no-referrer",
        "Cache-Control" to "no-store"), ByteArrayInputStream(asset.bytes))
}

private fun sourceEditor(context: Context, d: Desk, text: String) = EditText(context).apply {
    background = null
    gravity = Gravity.TOP or Gravity.START
    typeface = Typeface.MONOSPACE
    textSize = 14f
    inputType = InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_FLAG_MULTI_LINE
    imeOptions = imeOptions or EditorInfo.IME_FLAG_NO_FULLSCREEN or EditorInfo.IME_FLAG_NO_EXTRACT_UI
    setHorizontallyScrolling(false)
    isVerticalScrollBarEnabled = true
    val pad = (16 * resources.displayMetrics.density).toInt()
    setPadding(pad, pad, pad, pad * 4)
    speakAs("Source")
    setText(d.sourceDraft ?: text)
    d.sourceDraft = null
    // Unsaved text, selection and undo history of the view this one replaces.
    d.sourceState?.let { runCatching { onRestoreInstanceState(it) } }
    d.sourceState = null
    doAfterTextChanged { d.sourceEdited() }
}
