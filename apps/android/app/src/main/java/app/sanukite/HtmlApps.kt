package app.sanukite

import android.content.Context
import android.graphics.Typeface
import android.net.Uri
import android.text.InputType
import android.view.Gravity
import android.view.ViewGroup
import android.view.inputmethod.EditorInfo
import android.webkit.GeolocationPermissions
import android.webkit.PermissionRequest
import android.webkit.RenderProcessGoneDetail
import android.webkit.WebChromeClient
import android.webkit.WebResourceRequest
import android.webkit.WebResourceResponse
import android.webkit.WebSettings
import android.webkit.WebView
import android.webkit.WebViewClient
import android.widget.EditText
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.ArrowBack
import androidx.compose.material.icons.filled.Close
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.toArgb
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.core.widget.doAfterTextChanged
import java.io.ByteArrayInputStream

/**
 * An HTML page of the Vault and its source files, over the whole window. The page is drawn without
 * scripts: this build never runs the JavaScript of a page. The source is edited in a native field.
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
                        page.scripts -> tr("JavaScript disabled")
                        else -> tr("Preview")
                    }, style = MaterialTheme.typography.labelSmall, color = color.primary)
                }
                if (source) TextButton({ d.saveSource(typed()) }, enabled = d.sourceDirty) { Text(tr("Save")) }
                if (entry != null) TextButton({ d.showPage(source) }) { Text(if (source) tr("Preview") else tr("Source")) }
            }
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
                    page != null -> key(page.session) { PageView(d, page) }
                    else -> Column(Modifier.padding(20.dp), verticalArrangement = Arrangement.spacedBy(12.dp)) {
                        Text(d.pageError.ifEmpty { tr("Couldn’t display this page.") })
                        Button({ d.showPage(false) }) { Text(tr("Open source")) }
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

@Composable
private fun PageView(d: Desk, page: HtmlPage) {
    val context = LocalContext.current
    // A device can be without a WebView package, for example while the system updates it.
    val view = remember { runCatching { staticPage(context, d, page) }.getOrNull() }
    if (view == null) {
        LaunchedEffect(Unit) { d.pageFailed(page, tr("WebView is unavailable on this device.")) }
        return
    }
    AndroidView(factory = { view }, modifier = Modifier.fillMaxSize(), onRelease = {
        it.stopLoading()
        (it.parent as? ViewGroup)?.removeView(it)
        it.destroy()
    })
}

/**
 * A web view that only draws. Scripts are off in the engine, and every request is answered here
 * from the copy the core holds, so nothing is left to load from the network or the disk.
 */
private fun staticPage(context: Context, d: Desk, page: HtmlPage) = WebView(context).apply {
    settings.apply {
        javaScriptEnabled = false
        javaScriptCanOpenWindowsAutomatically = false
        blockNetworkLoads = true
        allowFileAccess = false
        allowContentAccess = false
        domStorageEnabled = false
        safeBrowsingEnabled = false
        mediaPlaybackRequiresUserGesture = true
        mixedContentMode = WebSettings.MIXED_CONTENT_NEVER_ALLOW
        setGeolocationEnabled(false)
        setSupportMultipleWindows(false)
        builtInZoomControls = true
        displayZoomControls = false
    }
    webViewClient = object : WebViewClient() {
        override fun shouldInterceptRequest(view: WebView, request: WebResourceRequest) =
            pageResponse(page, request.method, request.url)
        // A link leads to another file of this page or nowhere.
        override fun shouldOverrideUrlLoading(view: WebView, request: WebResourceRequest) = !local(page, request.url)
        override fun onRenderProcessGone(view: WebView, detail: RenderProcessGoneDetail): Boolean {
            d.pageFailed(page, tr("The page stopped responding."))
            return true
        }
    }
    webChromeClient = object : WebChromeClient() {
        override fun onPermissionRequest(request: PermissionRequest) = request.deny()
        override fun onGeolocationPermissionsShowPrompt(origin: String, callback: GeolocationPermissions.Callback) =
            callback.invoke(origin, false, false)
    }
    setDownloadListener { _, _, _, _, _ -> }
    loadUrl(pageAddress(page.host, page.start))
}

private fun local(page: HtmlPage, address: Uri) =
    address.scheme == "https" && address.host == page.host && address.port == -1

/** Called on a thread of the web view. A request never goes without an answer: that would let it continue. */
private fun pageResponse(page: HtmlPage, method: String, address: Uri): WebResourceResponse {
    val asset = if (method == "GET" && local(page, address)) {
        try { page.vault.asset(page, address.encodedPath.orEmpty()) } catch (_: Exception) { null }
    } else null
    if (asset == null) {
        return WebResourceResponse("text/plain", "utf-8", 404, "Not Found",
            mapOf("Cache-Control" to "no-store"), ByteArrayInputStream(ByteArray(0)))
    }
    val (type, charset) = contentType(asset.type)
    return WebResourceResponse(type, charset, 200, "OK", mapOf(
        "Content-Security-Policy" to asset.policy, "Permissions-Policy" to asset.features,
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
