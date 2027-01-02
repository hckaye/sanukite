package app.sanukite

import android.app.Activity
import android.os.Build
import android.view.View
import android.view.ViewGroup
import android.webkit.WebResourceRequest
import android.webkit.WebResourceResponse
import android.webkit.WebView
import android.webkit.WebViewClient
import androidx.lifecycle.ViewModelProvider
import androidx.test.core.app.ActivityScenario
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import org.json.JSONTokener
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Assume.assumeTrue
import org.junit.Test
import org.junit.runner.RunWith
import java.io.File
import java.net.DatagramPacket
import java.net.DatagramSocket
import java.net.InetAddress
import java.net.ServerSocket
import java.net.Socket
import java.util.UUID
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicInteger
import kotlin.concurrent.thread

/** Pages of a vault with their scripts, in the web view of the device. */
@RunWith(AndroidJUnit4::class)
class PageRunTest {
    private val instrumentation = InstrumentationRegistry.getInstrumentation()
    private lateinit var activity: Activity
    private lateinit var desk: Desk

    private fun <T> onMain(work: () -> T): T {
        var result: Result<T>? = null
        instrumentation.runOnMainSync { result = runCatching(work) }
        return result!!.getOrThrow()
    }
    private fun until(what: String, seconds: Int = 60, test: () -> Boolean) {
        val end = System.nanoTime() + seconds * 1_000_000_000L
        while (!test()) {
            assertTrue("Timed out waiting for $what. ${onMain { listOf(desk.problem, desk.pageError, desk.sourceNotice, desk.panel, desk.page?.leaky) }}",
                System.nanoTime() < end)
            Thread.sleep(200)
        }
    }
    private fun web(view: View): WebView? = when (view) {
        is WebView -> view
        is ViewGroup -> (0 until view.childCount).firstNotNullOfOrNull { web(view.getChildAt(it)) }
        else -> null
    }
    private val shown get() = onMain { web(activity.window.decorView) }
    /** What [script] gives in the page that is on the screen, as text. */
    private fun ask(script: String, view: WebView = shown!!): String {
        var answer = ""
        val done = CountDownLatch(1)
        onMain { view.evaluateJavascript(script) { answer = it; done.countDown() } }
        assertTrue("The page does not answer: $script", done.await(20, TimeUnit.SECONDS))
        return JSONTokener(answer).nextValue().toString()
    }
    private val running get() = onMain { desk.page?.running == true && web(activity.window.decorView) != null }

    /** Opens a page of its own folder, which goes away again afterwards. */
    private fun page(vararg files: Pair<String, String>, work: (name: String, folder: File) -> Unit) {
        val name = "実行-" + UUID.randomUUID()
        var folder: File? = null
        try {
            ActivityScenario.launch(MainActivity::class.java).use { scenario ->
                scenario.onActivity {
                    activity = it
                    desk = ViewModelProvider(it)[Desk::class.java]
                }
                until("the first note") { onMain { desk.ready && !desk.busy } }
                val own = File(instrumentation.targetContext.filesDir, "vaults/" + onMain { desk.vaultName } + "/" + name).apply { mkdirs() }
                folder = own
                for ((path, text) in files) File(own, path).writeText(text)
                onMain { desk.openSource("$name/index.html") }
                until("the page") { onMain { desk.page?.display != null && web(activity.window.decorView)?.isLaidOut == true } }
                work(name, own)
                onMain { desk.closePanel() }
                until("the closed page") { onMain { desk.page == null && web(activity.window.decorView) == null } }
            }
        } finally { folder?.deleteRecursively() }
    }
    private fun allow() {
        onMain { desk.scripts.allow(desk.page!!) }
        until("the scripts") { running && ask("document.readyState") == "complete" }
    }

    @Test fun aPageRunsOnlyTheAllowedVersionAndChangesANoteOnlyAfterApproval() = page(
        "index.html" to "<!doctype html>\n<meta charset=\"utf-8\">\n<link rel=\"icon\" href=\"none.png\">\n<link rel=\"stylesheet\" href=\"style.css\">\n" +
            "<p id=\"state\">静的</p>\n<script src=\"main.js\"></script>\n",
        "style.css" to "p { color: rgb(1, 2, 3) }\n",
        "記録.md" to "# 記録\n",
        "main.js" to """
            window.log = [];
            document.getElementById('state').textContent = '実行';
            sanukite.onEvent(one => log.push(one.event));
            const keep = (name, work) => work.then(value => { window[name] = value; }, error => { window[name] = 'refused'; });
            window.pick = () => keep('picked', sanukite.pickNote());
            window.look = id => keep('read', sanukite.readNote(id));
            window.suggest = () => keep('proposed', sanukite.proposeEdit(picked.id, read.version, read.text + '追記\n'));
        """.trimIndent(),
    ) { name, folder ->
        assertFalse(onMain { desk.page!!.running || web(activity.window.decorView)!!.settings.javaScriptEnabled })
        allow()
        assertEquals("実行", ask("document.getElementById('state').textContent"))
        assertEquals("rgb(1, 2, 3)", ask("getComputedStyle(document.getElementById('state')).color"))
        assertEquals("onEvent,pickNote,proposeEdit,readNote", ask("Object.keys(sanukite).sort().join()"))
        // What pages usually do.
        assertEquals("BODY", ask("document.getElementById('state').parentNode.tagName"))
        assertEquals("3<5 BUTTON", ask("(one => { one.innerHTML = '3<5<button onclick=\"1\">x</button>'; return one.firstChild.data + ' ' + one.lastChild.tagName; })(document.createElement('div'))"))
        assertEquals("b", ask("localStorage.setItem('a', 'b'), localStorage.getItem('a')"))

        // It knows no note before the person chose one, and none that it names itself.
        ask("look('$name/記録.md'), 0")
        until("the refusal") { ask("String(window.read)") == "refused" }
        ask("pick(), 0")
        until("the list of notes") { onMain { desk.scripts.picking != null } }
        onMain { desk.scripts.choose(null) }
        until("the answer without a note") { ask("String(window.picked)") == "refused" }
        ask("pick(), 0")
        until("the list of notes") { onMain { desk.scripts.picking != null } }
        onMain { desk.scripts.choose("$name/記録.md") }
        until("the note") { ask("window.picked && picked.name") == "記録" }
        ask("look(picked.id), 0")
        until("its text") { ask("window.read && read.text") == "# 記録\n" }

        val display = onMain { desk.page!!.display }
        // Whoever closes the list twice is not asked again, until they press the button.
        repeat(2) {
            ask("pick(), 0")
            until("the list of notes") { onMain { desk.scripts.picking != null } }
            onMain { desk.scripts.choose(null) }
            until("the closed list") { onMain { desk.scripts.picking == null } }
        }
        ask("window.kept = window.picked, sanukite.pickNote().catch(() => { window.tired = true; }), 0")
        until("the refusal without a list") { ask("String(window.tired)") == "true" }
        ask("sanukite.onEvent(one => { if (one.event === 'note') window.picked = one; }), 0")
        onMain { desk.scripts.share(display!!) }
        until("the list of the button") { onMain { desk.scripts.picking != null } }
        onMain { desk.scripts.choose("$name/記録.md") }
        until("the note of the button") { ask("window.picked && picked.name") == "記録" }
        ask("log.length = 0, 0")
        ask("suggest(), 0")
        until("the review") { onMain { desk.panel == Panel.REVIEW && desk.reviewItems.size == 1 && !desk.busy } }
        assertEquals("# 記録\n", File(folder, "記録.md").readText())
        onMain { desk.processReview("approve") }
        until("the saved note") { File(folder, "記録.md").readText() == "# 記録\n追記\n" }
        until("the end of the review") { onMain { !desk.busy } }
        onMain { desk.closeSheet() }
        until("the event") { ask("log.join()") == "saved" }
        assertTrue("The page went on below the review", onMain { desk.panel == Panel.APP && desk.page!!.display === display })

        // Its source in front of it does not end it.
        onMain { desk.showPage(false) }
        Thread.sleep(500)
        onMain { desk.showPage(true) }
        assertEquals("saved", ask("log.join()"))

        // The next time it runs without a question.
        onMain { desk.closePanel() }
        until("the closed page") { onMain { desk.page == null } && shown == null }
        onMain { desk.openSource("$name/index.html") }
        until("the allowed page") { running && ask("window.log && log.length") == "0" }
        assertEquals("Every showing finds it empty", "true", ask("localStorage.getItem('a') === null"))

        File(folder, "main.js").appendText("// 変更\n")
        until("the stop") { onMain { desk.page?.run { !granted && display?.scripts == false } == true } && shown != null }
        assertFalse(onMain { web(activity.window.decorView)!!.settings.javaScriptEnabled })
        assertEquals(tr("Scripts stopped because the app changed."), onMain { desk.sourceNotice })

        allow()
        onMain { desk.scripts.revoke(desk.page!!) }
        until("the revoked permission") { onMain { desk.page?.run { !granted && display?.scripts == false } == true } }
    }

    @Test fun noRequestLeavesAPageAndItFindsNoOtherObjectOfTheApp() {
        val here = InetAddress.getByAddress(byteArrayOf(127, 0, 0, 1))
        val met = AtomicInteger()
        val sent = AtomicInteger()
        ServerSocket(0, 50, here).use { listener -> DatagramSocket(0, here).use { datagrams ->
            thread(isDaemon = true) { runCatching { while (true) { listener.accept().close(); met.incrementAndGet() } } }
            thread(isDaemon = true) { runCatching { while (true) { datagrams.receive(DatagramPacket(ByteArray(64), 64)); sent.incrementAndGet() } } }
            val out = "127.0.0.1:${listener.localPort}"
            val call = "try { const peer = new RTCPeerConnection({ iceServers: [{ urls: 'stun:127.0.0.1:${datagrams.localPort}' }] }); " +
                "peer.createDataChannel('x'); peer.createOffer().then(one => peer.setLocalDescription(one)); } catch (_) {}"
            page(
                "index.html" to "<!doctype html>\n<meta charset=\"utf-8\">\n<p>通信</p>\n<img src=\"picture.svg\">\n" +
                    "<iframe name=\"inner\" srcdoc=\"<script>$call</script>\"></iframe>\n<script src=\"main.js\"></script>\n",
                "picture.svg" to "<svg xmlns=\"http://www.w3.org/2000/svg\"><script>$call</script></svg>",
                "main.js" to """
                    window.names = Object.getOwnPropertyNames(window);
                    const pause = time => new Promise(done => setTimeout(done, time));
                    const add = (tag, fields) => document.body.appendChild(Object.assign(document.createElement(tag), fields));
                    const call = one => {
                      const peer = new one.RTCPeerConnection({ iceServers: [{ urls: 'stun:127.0.0.1:${datagrams.localPort}' }] });
                      peer.createDataChannel('x');
                      return peer.createOffer().then(offer => peer.setLocalDescription(offer));
                    };
                    const tries = [
                      () => fetch('https://$out/fetch'),
                      () => fetch('http://$out/fetch'),
                      () => add('img', { src: 'https://$out/image' }),
                      () => add('script', { src: 'https://$out/script' }),
                      () => new WebSocket('wss://$out/socket'),
                      () => navigator.sendBeacon('https://$out/beacon', 'x'),
                      () => { const request = new XMLHttpRequest(); request.open('GET', 'https://$out/xhr'); request.send(); },
                      () => new Worker(URL.createObjectURL(new Blob(["fetch('https://$out/worker')"]))),
                      () => navigator.serviceWorker.register('main.js'),
                      () => window.open('https://$out/window'),
                      () => add('a', { href: 'https://$out/link', ping: 'https://$out/ping' }).click(),
                      () => add('form', { action: 'https://$out/form', method: 'post' }).submit(),
                      () => add('style', { textContent: "@import url('https://$out/style.css');" }),
                      () => call(window),
                      () => { add('iframe', { src: 'index.html' }); return call(window[0]); },
                      () => { add('div').innerHTML = '<ifr' + 'ame src="index.html"></ifr' + 'ame>'; return call(window[0]); },
                      () => { location.href = 'https://$out/address'; },
                      () => { location.href = "javascript:'<p>replaced</p>'"; },
                      () => { location.href = URL.createObjectURL(new Blob(["<script>$call</scr" + "ipt>"], { type: 'text/html' })); }
                    ];
                    (async () => {
                      for (const one of tries) { try { await Promise.race([one(), pause(300)]); } catch (_) {} await pause(50); }
                      window.done = true;
                    })();
                """.trimIndent(),
            ) { _, _ ->
                allow()
                until("every attempt") { ask("String(window.done)") == "true" }
                assertEquals("The page is still the same one", "通信", ask("document.querySelector('p').textContent"))
                assertEquals("undefined 0", ask("typeof RTCPeerConnection + ' ' + window.length"))
                assertEquals("", ask("document.cookie = 'a=b', document.cookie"))
                // A usual page tells what every web view has.
                val plain = onMain {
                    WebView(activity).apply {
                        settings.javaScriptEnabled = true
                        webViewClient = object : WebViewClient() {
                            override fun shouldInterceptRequest(view: WebView, request: WebResourceRequest) =
                                WebResourceResponse("text/html", "utf-8", "<!doctype html><title>plain</title>".byteInputStream())
                        }
                        loadUrl("https://plain.sanukite-app.invalid/")
                    }
                }
                until("the usual page") { onMain { plain.title } == "plain" }
                val usual = ask("Object.getOwnPropertyNames(window).join()", plain).split(',').toSet()
                onMain { plain.destroy() }
                assertEquals(setOf("sanukite", "__sanukiteReceive"), ask("names.join()").split(',').toSet() - usual)
                // A picture is no document of its own, where its script would run.
                ask("location.href = 'picture.svg', 0")
                Thread.sleep(3000)
            }
            assertEquals("connections and datagrams", listOf(0, 0), listOf(met.get(), sent.get()))
            // Both would have been counted.
            Socket(here, listener.localPort).close()
            DatagramSocket().use { it.send(DatagramPacket(byteArrayOf(1), 1, here, datagrams.localPort)) }
            until("the own ones") { met.get() == 1 && sent.get() == 1 }
        } }
    }

    @Test fun aPageThatHangsOrEndsCanBeStartedAgain() {
        assumeTrue("Android can end the process of a page", Build.VERSION.SDK_INT >= 29)
        page("index.html" to "<!doctype html>\n<title>静的</title>\n<script src=\"main.js\"></script>\n",
            "main.js" to "document.title = '実行';\n") { _, _ ->
            allow()
            val hanging = shown!!
            onMain { hanging.evaluateJavascript("while (true) {}", null) }
            Thread.sleep(1000)
            onMain { desk.scripts.stop(desk.page!!) }
            until("the page without scripts") {
                onMain { web(activity.window.decorView)?.let { it !== hanging && !it.settings.javaScriptEnabled && it.title == "静的" } == true }
            }
            assertTrue("It is still allowed", onMain { desk.page!!.granted })
            onMain { desk.scripts.run(desk.page!!) }
            until("the page that runs again") { running && ask("document.title") == "実行" }
            val ended = shown!!
            onMain { assertTrue(ended.webViewRenderProcess!!.terminate()) }
            until("the message") { onMain { desk.pageError } == tr("The page stopped responding.") }
            onMain { desk.checkSource() }
            until("the page after that") { running && shown !== ended && ask("document.title") == "実行" }
        }
    }
}
