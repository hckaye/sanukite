package app.sanukite

import android.graphics.Bitmap
import android.view.WindowManager
import android.view.inputmethod.InputMethodManager
import androidx.core.view.descendants
import androidx.lifecycle.ViewModelProvider
import androidx.test.core.app.ActivityScenario
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import org.junit.Assert.assertTrue
import org.junit.Assume.assumeTrue
import org.junit.Test
import org.junit.runner.RunWith
import java.io.File

/**
 * Takes pictures of the app for scripts/screens/android.sh, which puts the invented Vault in place and
 * names the look: first-launch, or a language and a theme with an optional suffix, as ja-dark or
 * ja-light-tablet. Nothing runs without a look.
 */
@RunWith(AndroidJUnit4::class)
class ScreensTest {
    private val instrumentation = InstrumentationRegistry.getInstrumentation()
    private val context get() = instrumentation.targetContext
    private val look = InstrumentationRegistry.getArguments().getString("sanukiteScreens").orEmpty()
    private var number = 0

    private fun <T> onMain(work: () -> T): T {
        var result: Result<T>? = null
        instrumentation.runOnMainSync { result = runCatching(work) }
        return result!!.getOrThrow()
    }
    private fun until(what: String, test: () -> Boolean) {
        val end = System.nanoTime() + 40_000_000_000L
        while (!test()) {
            assertTrue("Timed out waiting for $what", System.nanoTime() < end)
            Thread.sleep(100)
        }
    }
    private fun picture(name: String) {
        Thread.sleep(900)
        val shot = checkNotNull(instrumentation.uiAutomation.takeScreenshot())
        val folder = File(context.filesDir, "screens").apply { mkdirs() }
        File(folder, "android-%s-%02d-%s.png".format(look, ++number, name)).outputStream().use {
            shot.compress(Bitmap.CompressFormat.PNG, 100, it)
        }
        shot.recycle()
    }

    @Test fun tour() {
        assumeTrue(look.isNotEmpty())
        instrumentation.setInTouchMode(true)
        val parts = look.split('-')
        if (look != "first-launch") {
            context.getSharedPreferences("desk", 0).edit()
                .putString("vault", "研究ノート").putString("theme", parts[1]).commit()
        }
        onMain { Messages.select(context, if (look == "first-launch") "ja" else parts[0]) }
        ActivityScenario.launch(MainActivity::class.java).use { scenario ->
            lateinit var desk: Desk
            scenario.onActivity {
                desk = ViewModelProvider(it)[Desk::class.java]
                it.window.setSoftInputMode(WindowManager.LayoutParams.SOFT_INPUT_ADJUST_RESIZE)
            }
            until("the first note") { onMain { desk.ready && !desk.busy } }
            picture("start")
            if (look == "first-launch") {
                onMain { desk.panel = Panel.NOTES }
                Thread.sleep(900)
                picture("notes")
                return
            }
            val path = "プロジェクト/海辺のフィールドワーク.md"
            onMain { desk.go(path) }
            until("the note") { onMain { desk.note.path == path && desk.structure.links.isNotEmpty() } }
            picture("edit")
            onMain { desk.mode = Mode.READ }
            picture("read")
            scenario.onActivity { activity ->
                activity.window.decorView.let { root ->
                    (root as android.view.ViewGroup).descendants.filterIsInstance<NativeEditor>().firstOrNull()
                        ?.let { editor -> editor.scrollTo(0, (editor.layout?.height ?: 0) / 2) }
                }
            }
            picture("read-end")
            onMain { desk.mode = Mode.RAW }
            picture("source")
            onMain { desk.mode = Mode.LIVE; desk.findOpen = true }
            picture("find")
            onMain { desk.findOpen = false; desk.showNotes(false) }
            Thread.sleep(900)
            picture("notes")
            onMain { desk.search("海") }
            until("what was found") { onMain { desk.found.first == "海" } }
            picture("search")
            onMain { desk.search("") }
            for (panel in listOf(Panel.TABS, Panel.BOOKMARKS, Panel.OUTLINE, Panel.TAGS, Panel.GRAPH, Panel.PROPERTIES,
                Panel.COMMANDS, Panel.SETTINGS, Panel.VAULT, Panel.SYNC, Panel.MISSING)) {
                onMain { desk.closePanel() }
                Thread.sleep(600)
                onMain { desk.panel = panel }
                Thread.sleep(900)
                picture(panel.name.lowercase().replace('_', '-'))
            }
            onMain { desk.closePanel() }
            onMain { desk.go() }
            until("a new note") { onMain { desk.note.version.isEmpty() && !desk.busy } }
            picture("new-note")
            scenario.onActivity { activity ->
                val editor = (activity.window.decorView as android.view.ViewGroup).descendants
                    .filterIsInstance<NativeEditor>().first()
                editor.requestFocus()
                activity.getSystemService(InputMethodManager::class.java).showSoftInput(editor, 0)
            }
            Thread.sleep(1500)
            picture("typing")
            scenario.onActivity { activity ->
                val editor = (activity.window.decorView as android.view.ViewGroup).descendants
                    .filterIsInstance<NativeEditor>().first()
                editor.text?.insert(editor.selectionStart, "[[")
            }
            until("the names to choose from") { onMain { desk.matching.isNotEmpty() } }
            picture("link-suggestions")
        }
    }
}
