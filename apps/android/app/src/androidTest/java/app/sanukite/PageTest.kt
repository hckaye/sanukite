package app.sanukite

import android.app.Activity
import android.graphics.Bitmap
import android.os.Handler
import android.os.Looper
import android.view.PixelCopy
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
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import java.io.File
import java.util.UUID
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit

@RunWith(AndroidJUnit4::class)
class PageTest {
    /**
     * The colour of the page tells what the web view of the device applied: green is the style
     * sheet beside the page, red the one a base element points to, blue a script. The policy of
     * the response forbids the base element, and nothing else in this page does.
     */
    @Test fun aPageOfTheVaultIsDrawnUnderItsPolicyAndWithoutItsScripts() {
        val instrumentation = InstrumentationRegistry.getInstrumentation()
        val name = "表示-" + UUID.randomUUID()
        var folder: File? = null
        ActivityScenario.launch(MainActivity::class.java).use { scenario ->
            lateinit var activity: Activity
            lateinit var desk: Desk
            scenario.onActivity {
                activity = it
                desk = ViewModelProvider(it)[Desk::class.java]
            }
            fun <T> onMain(work: () -> T): T {
                var result: Result<T>? = null
                instrumentation.runOnMainSync { result = runCatching(work) }
                return result!!.getOrThrow()
            }
            fun until(what: String, seconds: Int = 40, test: () -> Boolean) {
                val end = System.nanoTime() + seconds * 1_000_000_000L
                while (!test()) {
                    assertTrue("Timed out waiting for $what", System.nanoTime() < end)
                    Thread.sleep(200)
                }
            }
            /** The colour in the middle of [view], as the window shows it. */
            fun shade(view: View): String {
                val (x, y) = onMain {
                    val at = IntArray(2).also(view::getLocationInWindow)
                    at[0] + view.width / 2 to at[1] + view.height / 2
                }
                val window = activity.window
                val picture = Bitmap.createBitmap(window.decorView.width, window.decorView.height, Bitmap.Config.ARGB_8888)
                val done = CountDownLatch(1)
                var copied = -1
                PixelCopy.request(window, picture, { copied = it; done.countDown() }, Handler(Looper.getMainLooper()))
                assertTrue(done.await(10, TimeUnit.SECONDS))
                if (copied != PixelCopy.SUCCESS) return "copy $copied"
                return "%06x".format(picture.getPixel(x, y) and 0xffffff)
            }
            fun shows(view: View, colour: String) {
                var seen = ""
                val end = System.nanoTime() + 40_000_000_000L
                while (shade(view).also { seen = it } != colour) {
                    assertTrue("Expected $colour in the page, found $seen", System.nanoTime() < end)
                    Thread.sleep(200)
                }
            }
            fun web(view: View): WebView? = when (view) {
                is WebView -> view
                is ViewGroup -> (0 until view.childCount).firstNotNullOfOrNull { web(view.getChildAt(it)) }
                else -> null
            }

            until("the first note") { onMain { desk.ready } }
            val files = File(instrumentation.targetContext.filesDir, "vaults/" + onMain { desk.vaultName } + "/" + name)
            folder = files
            File(files, "other").mkdirs()
            File(files, "index.html").writeText("<!doctype html>\n<meta charset=\"utf-8\">\n<base href=\"other/\">\n" +
                "<link rel=\"stylesheet\" href=\"style.css\">\n<p>表示 📚</p>\n" +
                "<script>document.documentElement.style.background = '#0000c0'</script>\n<script src=\"main.js\"></script>\n")
            File(files, "style.css").writeText("html { background: #00c000 }\n")
            File(files, "other/style.css").writeText("html { background: #c00000 }\n")
            for (script in listOf("main.js", "other/main.js")) {
                File(files, script).writeText("document.documentElement.style.background = '#0000c0'\n")
            }

            onMain { desk.openSource("$name/index.html") }
            until("the page") { onMain { desk.page != null && web(activity.window.decorView)?.isLaidOut == true } }
            val page = onMain { web(activity.window.decorView)!! }
            shows(page, "00c000")
            // A script or a late style sheet would change the colour after the first frame.
            Thread.sleep(2000)
            assertEquals("00c000", shade(page))
            assertEquals("", onMain { desk.problem })

            // The same files without the policy: this web view obeys the base element, so the
            // green above is the work of the policy the app sent with its response.
            val plain = onMain {
                WebView(activity).apply {
                    webViewClient = object : WebViewClient() {
                        override fun shouldInterceptRequest(view: WebView, request: WebResourceRequest): WebResourceResponse {
                            val file = File(files, request.url.path.orEmpty().trimStart('/'))
                            val type = when (file.extension) { "html" -> "text/html"; "css" -> "text/css"; else -> "text/javascript" }
                            return if (file.isFile) WebResourceResponse(type, "utf-8", file.inputStream())
                            else WebResourceResponse("text/plain", "utf-8", 404, "Not Found", emptyMap(), ByteArray(0).inputStream())
                        }
                    }
                    activity.addContentView(this, ViewGroup.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT))
                    loadUrl("https://plain.sanukite-app.invalid/index.html")
                }
            }
            shows(plain, "c00000")
            onMain {
                (plain.parent as ViewGroup).removeView(plain)
                plain.destroy()
                desk.closePanel()
            }
            until("the closed page") { onMain { desk.page == null && web(activity.window.decorView) == null } }
        }
        folder?.deleteRecursively()
    }
}
