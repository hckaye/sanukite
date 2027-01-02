package app.sanukite

import android.content.Context
import android.net.Uri
import android.os.Build
import android.os.Handler
import android.os.Looper
import android.view.ViewGroup
import android.webkit.CookieManager
import android.webkit.RenderProcessGoneDetail
import android.webkit.ServiceWorkerClient
import android.webkit.ServiceWorkerController
import android.webkit.WebChromeClient
import android.webkit.WebMessage
import android.webkit.WebMessagePort
import android.webkit.WebResourceRequest
import android.webkit.WebStorage
import android.webkit.WebView
import android.webkit.WebViewClient
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.lifecycle.viewModelScope
import java.net.InetAddress
import java.net.InetSocketAddress
import java.nio.ByteBuffer
import java.nio.channels.DatagramChannel
import java.nio.channels.ServerSocketChannel
import java.security.SecureRandom
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeoutOrNull
import org.json.JSONObject

/* The scripts of an HTML page of the vault: when they run, what reaches them and what they may ask for. */

class PageFile(val path: String, val size: Long)

/**
 * An HTML page on display. The core holds a fixed copy of its files under [session].
 * [files] are the sources of the page as Vault paths.
 */
class HtmlPage(val vault: Bridge, val session: String, val entry: String, val start: String,
               val files: List<String>, val contents: List<PageFile>, val missing: List<String>, val blocked: List<String>,
               val scripts: Boolean, val canGrant: Boolean, granted: Boolean) {
    val skipped get() = missing.size + blocked.size
    /** The person allowed this device to run exactly these files. */
    var granted by mutableStateOf(granted)
        internal set
    /** False once the person stopped the scripts. */
    internal var wanted = true
    /** The scripts stay off because this web view was not seen to keep them from the network. */
    var leaky by mutableStateOf(false)
        internal set
    /** What is on the screen, or null while nothing is. */
    var display by mutableStateOf<PageDisplay?>(null)
        internal set
    /** Its scripts were stopped because a file changed. */
    internal var halted = false
    val running get() = display?.scripts == true
}

/** One showing of a page, in a web view and under an origin of its own: nothing that an earlier one kept can be reached. */
class PageDisplay(val page: HtmlPage, val scripts: Boolean) {
    val host = ByteArray(12).also { SecureRandom().nextBytes(it) }
        .joinToString("") { "%02x".format(it) } + ".sanukite-app.invalid"
    internal var view: WebView? = null
    internal var visible = false
    @Volatile internal var over = false
        private set
    /** The process that drew it has ended. */
    internal var dead = false
    /** Done when nothing of this showing runs any more. */
    internal val gone = CompletableDeferred<Unit>()
    internal val gate = PageGate()
    /** Changes the page asked for, until it was told what became of them. */
    internal val proposals = mutableStateListOf<String>()
    /** The person left a change undecided. Later ones wait in the list and open nothing. */
    internal var quiet = false
    /** How often the person closed the list of notes that the page asked for, one after the other. */
    internal var refused = 0
    internal var declined = 0

    internal var port: WebMessagePort? = null
        private set
    private var loading = ""
    private var linkedTo = ""

    /** Another document takes the place of this one, whose messages are no longer heard. */
    internal fun started(address: String) {
        loading = address.substringBefore('#')
        unlink()
    }
    /** Hands the document one end of a channel. A document gets one, and a fragment in its address makes no new document. */
    internal fun finished(address: String, receive: (WebMessagePort, String?) -> Unit) {
        val shown = view ?: return
        val now = address.substringBefore('#')
        if (over || !scripts || !now.startsWith("https://$host/")) return
        if (port != null && (now != loading || linkedTo == loading)) return
        unlink()
        val (ours, theirs) = shown.createWebMessageChannel()
        ours.setWebMessageCallback(object : WebMessagePort.WebMessageCallback() {
            override fun onMessage(port: WebMessagePort, message: WebMessage?) {
                message?.ports?.forEach { it.close() }
                // Anything but text has no data here.
                receive(ours, runCatching { message?.data }.getOrNull())
            }
        })
        port = ours
        linkedTo = now
        shown.postWebMessage(WebMessage("sanukite", arrayOf(theirs)), Uri.parse("https://$host"))
    }
    private fun unlink() {
        port?.let { runCatching { it.close() } }
        port = null
    }

    /** Ends the page with its timers, requests and messages. The process that ran its scripts ends as well, because one that
     *  hangs would keep the next page waiting. */
    internal fun end() {
        if (over) return
        over = true
        unlink()
        val shown = view
        if (shown == null) { gone.complete(Unit); return }
        shown.stopLoading()
        (shown.parent as? ViewGroup)?.removeView(shown)
        // The view has to be there until its process has ended. See onRenderProcessGone.
        if (dead || !scripts || Build.VERSION.SDK_INT < 29 || shown.webViewRenderProcess?.terminate() != true) release()
        else Handler(Looper.getMainLooper()).postDelayed(::release, 3_000)
    }
    internal fun release() {
        val shown = view ?: return
        view = null
        shown.destroy()
        if (scripts) forgetPages()
        gone.complete(Unit)
    }
}

/** Empties what web views keep on the device. Only pages of a vault use them here, and they start anew every time. */
private fun forgetPages() {
    WebStorage.getInstance().deleteAllData()
    CookieManager.getInstance().removeAllCookies(null)
}

internal const val MAX_MESSAGE = 3_000_000
internal const val MAX_WAITING = 64

/** Lets a message of a page through while the page runs, when it is not too long and not too many others still wait. */
internal class PageGate {
    private var waiting = 0
    fun admits(length: Int, live: Boolean): Boolean {
        if (!live || length > MAX_MESSAGE || waiting >= MAX_WAITING) return false
        waiting++
        return true
    }
    fun done() { waiting-- }
}

/** A request of a page. The answer carries its [seq]. A message without a number for that gets none. */
internal class PageCall(val seq: Number, val name: String)
internal fun pageCall(seq: Any?, call: Any?) = (seq as? Number)?.let { PageCall(it, call as? String ?: "") }

/** Runs on the main thread, apart from what the core does. */
class PageScripts(private val d: Desk) {
    /** A note is being chosen for a page. */
    internal class Picking(val display: PageDisplay) { val chosen = CompletableDeferred<String?>() }
    internal var picking by mutableStateOf<Picking?>(null)
        private set
    /** The showing that ends. The next one waits for it, since both can share a process. */
    private var ending: PageDisplay? = null

    private fun work(action: suspend () -> Unit) = d.viewModelScope.launch {
        try { action() }
        catch (cancel: CancellationException) { throw cancel }
        catch (error: Exception) { d.problem = error.forDisplay() }
    }
    private fun live(display: PageDisplay) =
        !display.over && display.scripts && d.page === display.page && display.page.display === display

    /** Shows a page that is not on the screen, with its scripts if this version may run. */
    internal suspend fun show(page: HtmlPage, context: Context) {
        withTimeoutOrNull(4_000) { ending?.gone?.await() }
        page.leaky = false
        val run = mayRun(page)
        val sealed = run && Isolation.holds(context.applicationContext, page)
        if (d.page !== page || page.display != null) return
        page.leaky = run && !sealed
        // The permission can be gone by now.
        page.display = PageDisplay(page, sealed && mayRun(page))
    }
    internal fun mayRun(page: HtmlPage) = page.scripts && page.canGrant && page.granted && page.wanted
    internal fun end(display: PageDisplay?) {
        if (display == null || display.over) return
        ending = display
        display.end()
        picking?.takeIf { it.display === display }?.chosen?.complete(null)
        if (display.page.display === display) display.page.display = null
    }
    /** Starts the scripts of a version that is allowed. */
    fun run(page: HtmlPage) {
        if (!page.granted || page.running) return
        page.wanted = true
        end(page.display)
    }
    fun stop(page: HtmlPage) {
        page.wanted = false
        end(page.display)
    }
    /** Only the person calls this, with the files before their eyes. */
    fun allow(page: HtmlPage) = work {
        try { withContext(Dispatchers.IO) { page.vault.obj("appGrant", "session" to page.session) } }
        catch (error: IllegalStateException) {
            // Another version is there by now, and it is that one that has to be looked at.
            if (d.page === page) d.checkSource()
            throw error
        }
        if (d.page !== page) return@work
        page.granted = true
        run(page)
    }
    fun revoke(page: HtmlPage) = work {
        withContext(Dispatchers.IO) { page.vault.run("appRevoke", "path" to page.entry) }
        if (d.page !== page) return@work
        page.granted = false
        end(page.display)
        d.sourceNotice = tr("Permission revoked. Pending suggestions from this app were discarded.")
    }

    /** Stops the scripts soon after a file of the page changed, whoever changed it. */
    internal suspend fun watch(display: PageDisplay) {
        val page = display.page
        while (live(display)) {
            delay(2_000)
            if (!display.visible) continue
            val current = try { withContext(Dispatchers.IO) { page.vault.pageCurrent(page) } }
                catch (cancel: CancellationException) { throw cancel }
                catch (_: Exception) { false }
            if (current || !live(display)) continue
            page.halted = true
            page.granted = false
            end(display)
            d.checkSource()
        }
    }

    internal fun receive(display: PageDisplay, port: WebMessagePort, message: String?) {
        if (message == null || !display.gate.admits(message.length, live(display) && display.port === port)) return
        d.viewModelScope.launch {
            try {
                // A text that is no JSON, or nested without end, is no request.
                val request = withContext(Dispatchers.Default) { runCatching { JSONObject(message) }.getOrNull() } ?: return@launch
                val call = pageCall(request.opt("seq"), request.opt("call")) ?: return@launch
                val reply = try { JSONObject().put("ok", true).put("data", answer(display, call, request)) }
                    catch (cancel: CancellationException) { throw cancel }
                    catch (error: Exception) { JSONObject().put("ok", false).put("error", error.forDisplay()) }
                // The page may have gone on to another document since.
                if (display.port === port) post(display, reply.put("seq", call.seq))
            } finally { display.gate.done() }
        }
    }
    private suspend fun answer(display: PageDisplay, call: PageCall, request: JSONObject): JSONObject {
        if (call.name == "pickNote") {
            // A page that asks again and again must not keep the person in the list.
            val note = if (display.refused < 2) pick(display) else null
            if (note == null) display.refused++ else display.refused = 0
            return checkNotNull(note) { tr("No note selected.") }
        }
        val page = display.page
        val asked = JSONObject().put("call", call.name)
        for (field in listOf("id", "version", "text")) (request.opt(field) as? String)?.let { asked.put(field, it) }
        check(live(display)) { tr("Reopen the app.") }
        // The core checks the session, the permission, the files and the note once more.
        val result = withContext(Dispatchers.IO) { page.vault.obj("appMessage", "session" to page.session, "message" to asked) }
        result.optJSONObject("proposal")?.let { propose(display, Proposal(it)) }
        return result.getJSONObject("reply")
    }
    private fun post(display: PageDisplay, message: JSONObject) {
        if (live(display)) display.port?.let { runCatching { it.postMessage(WebMessage(message.toString())) } }
    }

    /** The note that a page may read is chosen in a list of the app, and nowhere else. */
    private suspend fun pick(display: PageDisplay): JSONObject? {
        if (!live(display) || picking != null || d.panel != Panel.APP || d.sourceShown) return null
        val asked = Picking(display)
        picking = asked
        val path = try { asked.chosen.await() } finally { if (picking === asked) picking = null }
        if (path == null || !live(display)) return null
        val page = display.page
        return withContext(Dispatchers.IO) { page.vault.obj("appPick", "session" to page.session, "path" to path) }
    }
    internal fun choose(path: String?) { picking?.chosen?.complete(path) }
    /** The button of the app, which needs no request of the page. */
    fun share(display: PageDisplay) = work {
        display.refused = 0
        pick(display)?.let { post(display, it.put("event", "note")) }
    }

    /** Nothing is written before the same review that every suggestion goes through. */
    private fun propose(display: PageDisplay, change: Proposal) {
        if (!live(display)) return
        display.proposals.add(change.id)
        if (display.quiet || picking != null || !d.reviewForPage(change)) d.sourceNotice = tr("New suggested changes")
    }
    /** Tells the page what became of its changes, after a review and when the person comes back from one. */
    internal suspend fun tell(display: PageDisplay) {
        if (display.proposals.isEmpty() || !live(display)) return
        val vault = display.page.vault
        try {
            val (open, applied) = withContext(Dispatchers.IO) {
                vault.proposals(false).map { it.id }.toSet() to vault.proposals(true)
            }
            for (id in display.proposals.toList()) {
                if (id in open) continue
                val done = applied.firstOrNull { it.id == id }
                val event = JSONObject().put("event", if (done == null) "rejected" else "saved").put("proposalId", id)
                if (done != null) event.put("version",
                    withContext(Dispatchers.IO) { vault.obj("read", "path" to done.path).getString("version") })
                if (!display.proposals.remove(id)) continue
                // The same for a page that answers every no with the next change.
                display.declined = if (done == null) display.declined + 1 else 0
                if (display.declined >= 2) display.quiet = true
                post(display, event)
            }
        } catch (cancel: CancellationException) { throw cancel }
        catch (error: Exception) { d.problem = error.forDisplay() }
        if (display.proposals.isEmpty()) {
            if (d.sourceNotice == tr("New suggested changes")) d.sourceNotice = ""
        } else if (d.panel == Panel.APP) display.quiet = true
    }
}

/**
 * Scripts start only after this process has seen that they reach nothing outside their page. The web view updates on its
 * own, so a page of the app tries it under the same settings, the same policy and the same [PAGE_GUARD], with two sockets
 * that count what arrives.
 */
internal object Isolation {
    private var known: Boolean? = null
    private val lock = Mutex()

    suspend fun holds(context: Context, page: HtmlPage): Boolean = lock.withLock {
        known ?: run {
            val found = try { probe(context, page) }
                catch (cancel: CancellationException) { throw cancel }
                catch (_: Exception) { null }
            // Without an answer nothing is known yet. The next page asks again.
            known = found
            found == true
        }
    }

    private suspend fun probe(context: Context, page: HtmlPage): Boolean? {
        ServiceWorkerController.getInstance().apply {
            serviceWorkerWebSettings.blockNetworkLoads = true
            serviceWorkerWebSettings.allowFileAccess = false
            serviceWorkerWebSettings.allowContentAccess = false
            setServiceWorkerClient(object : ServiceWorkerClient() {
                override fun shouldInterceptRequest(request: WebResourceRequest) = refusal(403)
            })
        }
        CookieManager.getInstance().setAcceptCookie(false)
        val here = InetAddress.getByAddress(byteArrayOf(127, 0, 0, 1))
        val rules = withContext(Dispatchers.IO) { page.vault.asset(page, page.start, scripts = true) }
        val listener = withContext(Dispatchers.IO) {
            ServerSocketChannel.open().apply { bind(InetSocketAddress(here, 0)); configureBlocking(false) }
        }
        listener.use {
            val datagrams = withContext(Dispatchers.IO) {
                DatagramChannel.open().apply { bind(InetSocketAddress(here, 0)); configureBlocking(false) }
            }
            datagrams.use {
                val html = "<!doctype html><meta charset=\"utf-8\"><body><iframe src=\"a\"></iframe><script>" + PAGE_PROBE
                    .replace("TCP", "${listener.socket().localPort}").replace("UDP", "${datagrams.socket().localPort}") + "</script>"
                val asset = PageAsset("text/html; charset=utf-8", guardedPage(html.toByteArray()), rules.policy, rules.features)
                val display = PageDisplay(page, scripts = true)
                val report = CompletableDeferred<String>()
                val view = WebView(context)
                try {
                    confine(view, scripts = true)
                    view.webViewClient = object : WebViewClient() {
                        override fun shouldInterceptRequest(view: WebView, request: WebResourceRequest) =
                            if (request.isForMainFrame && request.url.host == display.host) served(asset, scripts = true) else refusal(403)
                        override fun shouldOverrideUrlLoading(view: WebView, request: WebResourceRequest) = true
                        override fun onRenderProcessGone(view: WebView, detail: RenderProcessGoneDetail): Boolean {
                            report.cancel()
                            return true
                        }
                    }
                    view.webChromeClient = object : WebChromeClient() {
                        override fun onReceivedTitle(view: WebView, title: String?) {
                            if (title != null && title.startsWith(PROBE_TITLE)) report.complete(title.removePrefix(PROBE_TITLE))
                        }
                    }
                    view.loadUrl(pageAddress(display.host, "probe.html"))
                    val told = withTimeoutOrNull(30_000) { runCatching { report.await() }.getOrNull() } ?: return null
                    // What was sent before the report would be here by now.
                    delay(200)
                    return told == "closed" && withContext(Dispatchers.IO) {
                        val met = listener.accept()
                        met?.close()
                        met == null && datagrams.receive(ByteBuffer.allocate(16)) == null
                    }
                } finally {
                    view.destroy()
                    forgetPages()
                }
            }
        }
    }
}

private const val PROBE_TITLE = "sanukite:"

/** Tries every way out of a page that its policy does not name, and the usual ones with them. */
private const val PAGE_PROBE = """
(async () => {
  const out = '127.0.0.1:TCP', stun = 'stun:127.0.0.1:UDP';
  const pause = time => new Promise(done => setTimeout(done, time));
  const attempt = async work => { try { await Promise.race([work(), pause(1200)]); } catch (_) {} };
  const windows = [window], box = document.body.appendChild(document.createElement('div'));
  const look = work => { try { work(); } catch (_) {} for (let i = 0; i < window.length; i++) windows.push(window[i]); };
  const frame = '<ifr' + 'ame src="a"></ifr' + 'ame>', xhtml = 'http://www.w3.org/1999/xhtml';
  look(() => {});
  look(() => box.appendChild(document.createElement('iframe')));
  look(() => box.appendChild(document.createElementNS(xhtml, 'h:iframe')));
  look(() => { box.innerHTML = frame; });
  look(() => box.insertAdjacentHTML('beforeend', frame));
  look(() => box.append(new DOMParser().parseFromString('<h:p xmlns:h="' + xhtml + '"><h:ifr' + 'ame src="a"/></h:p>', 'text/xml').documentElement));
  look(() => box.setHTML('<link rel=preconnect href=//127.0.0.1>' + frame, { sanitizer: {} }));
  look(() => box.append(document.implementation.createDocument(xhtml, 'iframe').documentElement));
  const open = windows.filter(one => { try { return 'RTCPeerConnection' in one; } catch (_) { return true; } });
  const link = document.createElement('link') instanceof HTMLLinkElement || box.querySelector('link') !== null;
  await Promise.all([
    ...open.map(one => attempt(async () => {
      const peer = new one.RTCPeerConnection({ iceServers: [{ urls: stun }] });
      peer.createDataChannel('probe');
      await peer.setLocalDescription(await peer.createOffer());
      await pause(1000);
    })),
    ...['http://', 'https://'].map(scheme => attempt(() => fetch(scheme + out + '/fetch'))),
    ...['ws://', 'wss://'].map(scheme => attempt(() => new Promise((ok, no) => {
      const socket = new WebSocket(scheme + out + '/socket');
      socket.onopen = ok;
      socket.onerror = no;
    }))),
    attempt(() => new Promise((ok, no) => {
      const image = new Image();
      image.onload = ok;
      image.onerror = no;
      image.src = 'https://' + out + '/image';
    })),
    attempt(async () => { navigator.sendBeacon('https://' + out + '/beacon', 'x'); }),
    attempt(async () => {
      const rules = document.createElement('script');
      rules.type = 'speculationrules';
      rules.textContent = JSON.stringify({ prefetch: [{ source: 'list', urls: ['https://' + out + '/ahead'], eagerness: 'immediate' }] });
      document.head.append(rules);
      await pause(300);
    })
  ]);
  document.title = 'sanukite:' + (open.length || window.length || link ? 'open' : 'closed');
})();
"""

/**
 * The first script of every page that runs. The web view has no setting for WebRTC and for looking up names ahead, and the
 * policy of the page does not reach them. So the page gets neither the connections nor the elements that lead to them: no
 * frame, which would be a window with connections of its own, and no link element. Together with [PAGE_TRUST], every text that
 * becomes HTML passes through here, and [guardedPage] does the same with the files. [Isolation] looks whether it holds.
 */
internal const val PAGE_GUARD = """
(() => {
  'use strict';
  // The page can change what it finds on the prototypes. Nothing below looks there again.
  const apply = Reflect.apply, text = String.prototype, define = Object.defineProperty;
  const find = text.indexOf, cut = text.slice, code = text.charCodeAt, small = text.toLowerCase;
  const barred = { __proto__: null, iframe: 1, frame: 1, frameset: 1, object: 1, embed: 1, fencedframe: 1, portal: 1, link: 1 };
  const named = c => c > 127 || c === 45 || c === 46 || c === 95 || c >= 48 && c <= 57 || c >= 65 && c <= 90 || c >= 97 && c <= 122;
  const opens = c => c > 127 || c === 58 || c === 95 || c >= 65 && c <= 90 || c >= 97 && c <= 122;
  let held = '';
  const html = (value, _, sink) => {
    const writes = apply(find, '' + sink, ['write']) >= 0;
    const all = (writes ? held : '') + value;
    if (writes) held = '';
    if (apply(find, apply(small, all, []), ['<!entity']) >= 0) return null;
    let out = '', from = 0;
    for (let at = apply(find, all, ['<']); at >= 0; at = apply(find, all, ['<', at + 1])) {
      let start = apply(code, all, [at + 1]) === 47 ? at + 2 : at + 1, end = start;
      const first = apply(code, all, [start]);
      // No name begins like this, as in "3 < 5" and "I <3".
      if (start < all.length && !opens(first)) continue;
      if (start >= all.length && !writes) break;
      for (let c = apply(code, all, [end]); c === 58 || named(c); c = apply(code, all, [end])) { end++; if (c === 58) start = end; }
      if (end >= all.length) {
        // document.write can go on with this name.
        if (writes) held = apply(cut, all, [at]);
        // Without that, a browser drops a tag that does not end, and keeps anything else.
        else if (first > 127) break;
        return out + apply(cut, all, [from, at]);
      }
      if (barred[apply(small, apply(cut, all, [start, end]), [])] === 1) {
        const link = apply(small, apply(cut, all, [start, end]), []) === 'link';
        // A head can have this element, and it has no inside, like the one it stands for.
        out += apply(cut, all, [from, start]) + (link ? 'meta' : 'x-');
        from = link ? end : start;
      }
    }
    return out + apply(cut, all, [from]);
  };
  const name = value => {
    const all = '' + value, at = apply(find, all, [':']) + 1, own = apply(cut, all, [at]);
    return barred[apply(small, own, [])] === 1 ? apply(cut, all, [0, at]) + 'x-' + own : all;
  };
  const change = (owner, key, prepare) => {
    const real = owner[key];
    define(owner, key, { value: function (...given) { prepare(given); return apply(real, this, given); },
      enumerable: true, writable: false, configurable: false });
  };
  change(Document.prototype, 'createElement', given => { if (given.length > 0) given[0] = name(given[0]); });
  change(Document.prototype, 'createElementNS', given => { if (given.length > 1) given[1] = name(given[1]); });
  change(DOMImplementation.prototype, 'createDocument', given => { if (given.length > 1 && given[1] !== null) given[1] = name(given[1]); });
  change(CustomElementRegistry.prototype, 'define', given => {
    if (given.length < 3 || given[2] === undefined || given[2] === null) return;
    const base = given[2].extends;
    given[2] = base === undefined ? undefined : { __proto__: null, extends: name(base) };
  });
  const kind = Object.getOwnPropertyDescriptor(XMLHttpRequest.prototype, 'responseType');
  define(XMLHttpRequest.prototype, 'responseType', { get: kind.get, enumerable: true, configurable: false,
    set(value) { const wanted = '' + value; if (wanted !== 'document') apply(kind.set, this, [wanted]); } });
  define(XMLHttpRequest.prototype, 'responseXML', { get: () => null, enumerable: true, configurable: false });
  for (const key of Object.getOwnPropertyNames(window))
    if (/^(webkit)?RTC|^XSLTProcessor|^documentPictureInPicture/.test(key)) delete window[key];
  // Newer ways to turn a text into elements do not ask the policy.
  const asked = { __proto__: null, innerHTML: 1, outerHTML: 1, insertAdjacentHTML: 1, getHTML: 1, setHTMLUnsafe: 1, parseHTMLUnsafe: 1 };
  for (const owner of [Element, ShadowRoot, Document])
    for (const place of [owner, owner.prototype])
      for (const key of Object.getOwnPropertyNames(place))
        if (/HTML/.test(key) && asked[key] !== 1) delete place[key];
  window.trustedTypes.createPolicy('default', {
    createHTML: html,
    createScriptURL: value => value,
    // An address with a script in it could put a new window in the place of this one.
    createScript: (value, _, sink) => apply(find, '' + sink, ['ocation']) >= 0 ? null : value
  });
  // The policy stays. A library that finds no types uses plain texts, and those come here.
  delete window.trustedTypes;
})();
"""

/** Stands beside the policy of the core and makes the web view ask [PAGE_GUARD] about every text that becomes HTML. */
internal const val PAGE_TRUST = "require-trusted-types-for 'script'; trusted-types default"

private val DOCTYPE = Regex("(?i)^\\s*<!doctype html[^>]*>")
private val LATE_DOCTYPE = Regex("(?is)^(?:\\s++|<!--.*?-->)*+<!doctype")
private val FRAME_TAG = Regex("(?i)<(/?)(?=(?:iframe|frame|frameset|object|embed|fencedframe|portal)(?:[\\s/>]|\\z))")
private val LINK_TAG = Regex("(?i)<(/?)link(?=[\\s/>]|\\z)[^>]*>?")
private val SCRIPT_TEXT = Regex("(?is)<script\\b.*?</script")
private const val ATTRIBUTE = "\\s+([a-zA-Z-]+)(?:\\s*=\\s*(?:\"([^\"<>&]*)\"|'([^'\"<>&]*)'|([^\\s\"'<>&=`]+)))?"
private val PLAIN_LINK = Regex("(?i)<link(?:$ATTRIBUTE)*\\s*/?>")
private val EACH_ATTRIBUTE = Regex(ATTRIBUTE)

/** An HTML file as a page with scripts gets it: without frames and link elements, and with its style sheets as imports. */
internal fun tamePage(bytes: ByteArray): ByteArray {
    // One character for each byte, so that everything else stays as it is.
    val page = String(bytes, Charsets.ISO_8859_1).replace(FRAME_TAG, "<$1x-")
    val scripts = SCRIPT_TEXT.findAll(page).map { it.range }.toList()
    return LINK_TAG.replace(page) { tag ->
        val sheet = if (scripts.any { tag.range.first in it }) null else styleSheet(tag.value)
        // An unknown element would end the head of the page and take all the rest into it. This one may stand there.
        sheet ?: ("<" + tag.groupValues[1] + "meta" + tag.value.drop(1 + tag.groupValues[1].length + "link".length))
    }.toByteArray(Charsets.ISO_8859_1)
}
/** The same style sheet without a link element, or null when [tag] is anything else. */
private fun styleSheet(tag: String): String? {
    if (tag.length > 2_000 || !PLAIN_LINK.matches(tag)) return null
    val given = linkedMapOf<String, String>()
    for (one in EACH_ATTRIBUTE.findAll(tag)) {
        val (name, double, single, bare) = one.destructured
        given.getOrPut(name.lowercase()) { double + single + bare }
    }
    val address = given.remove("href")?.trim()
    if (given.remove("rel")?.trim()?.lowercase() != "stylesheet" || "disabled" in given) return null
    if (address.isNullOrEmpty() || '\\' in address || '\n' in address || '\r' in address) return null
    return given.entries.joinToString("", "<style", ">") { " ${it.key}=\"${it.value}\"" } + "@import url(\"$address\");</style>"
}
/** A whole document for the web view, with [PAGE_GUARD] before anything of the page. */
internal fun guardedPage(bytes: ByteArray): ByteArray {
    val page = String(tamePage(bytes), Charsets.ISO_8859_1).removePrefix("\u00ef\u00bb\u00bf")
    val guard = "<script>$PAGE_GUARD</script>"
    val first = DOCTYPE.find(page)?.range?.last?.plus(1)
    return when {
        first != null -> page.substring(0, first) + guard + page.substring(first)
        LATE_DOCTYPE.containsMatchIn(page) -> "<!doctype html>$guard$page"
        else -> guard + page
    }.toByteArray(Charsets.ISO_8859_1)
}
