package app.sanukite

import android.os.Build
import android.util.Log
import android.view.KeyEvent
import android.view.accessibility.AccessibilityNodeInfo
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

/** What the device tells a screen reader about the controls of each panel. */
@RunWith(AndroidJUnit4::class)
class NamesTest {
    @Test fun everyControlHasANameForAScreenReader() {
        val instrumentation = InstrumentationRegistry.getInstrumentation()
        val automation = instrumentation.uiAutomation
        val name = "読み上げ-" + UUID.randomUUID()
        val problems = mutableListOf<String>()
        var folder: File? = null
        ActivityScenario.launch(MainActivity::class.java).use { scenario ->
            lateinit var desk: Desk
            scenario.onActivity { desk = ViewModelProvider(it)[Desk::class.java] }
            fun <T> onMain(work: () -> T): T {
                var result: Result<T>? = null
                instrumentation.runOnMainSync { result = runCatching(work) }
                return result!!.getOrThrow()
            }
            fun until(what: String, test: () -> Boolean) {
                val end = System.nanoTime() + 40_000_000_000L
                while (!test()) {
                    assertTrue("Timed out waiting for $what: " + onMain { desk.problem }, System.nanoTime() < end)
                    Thread.sleep(200)
                }
            }
            fun children(node: AccessibilityNodeInfo) = (0 until node.childCount).mapNotNull(node::getChild)
            fun control(node: AccessibilityNodeInfo) = node.isClickable || node.isCheckable || node.isEditable
            /** The name of a control: its own words, or the ones inside it that are no control themselves. */
            fun words(node: AccessibilityNodeInfo): String =
                node.contentDescription?.toString() ?: node.text?.toString()
                    ?: children(node).filterNot(::control).joinToString(" ", transform = ::words).trim()
            /** A field keeps its text beside its name: a hint, or the label that Compose puts inside it. */
            fun spoken(node: AccessibilityNodeInfo) = if (!node.isEditable) words(node)
                else node.hintText?.toString() ?: children(node).joinToString(" ", transform = ::words).trim()
            fun look(where: String, vararg expected: String) {
                fun read(): List<String> {
                    val found = mutableListOf<String>()
                    fun walk(node: AccessibilityNodeInfo) {
                        // A page view is no control in every state, and its name is the title of the page.
                        if (control(node) || node.className == "android.webkit.WebView") {
                            var name = spoken(node)
                            if (name.none(Char::isLetterOrDigit)) {
                                // Compose leaves out the words that are beyond the edge. A screen
                                // reader moves the control into view first.
                                node.performAction(AccessibilityNodeInfo.AccessibilityAction.ACTION_SHOW_ON_SCREEN.id)
                                Thread.sleep(600)
                                // A control that is gone belonged to the panel before.
                                if (!node.refresh()) return
                                name = spoken(node)
                                Log.i("Names", "$where | moved into view: $name")
                            }
                            found += name
                            val kind = node.className?.toString()?.substringAfterLast('.')
                            Log.i("Names", "$where | $kind | $name | text=${node.text} | description=${node.contentDescription}")
                            if (name.none(Char::isLetterOrDigit)) problems += "$where: $kind without a name"
                            if (node.isEditable && node.contentDescription != null) problems += "$where: ${node.contentDescription} is the content description of a field"
                        }
                        children(node).forEach(::walk)
                    }
                    // What was read of the panel before is not to answer for this one.
                    if (Build.VERSION.SDK_INT >= 34) automation.clearCache()
                    automation.rootInActiveWindow?.let(::walk)
                    return found
                }
                // Compose tells a screen reader only what is in view. The reader scrolls for the rest.
                fun scroll(node: AccessibilityNodeInfo): Boolean =
                    node.actionList.contains(AccessibilityNodeInfo.AccessibilityAction.ACTION_SCROLL_DOWN) &&
                        node.performAction(AccessibilityNodeInfo.AccessibilityAction.ACTION_SCROLL_DOWN.id) ||
                        children(node).any(::scroll)
                val found = mutableSetOf<String>()
                fun complete() = expected.all { word -> found.any { word in it } }
                // The list of commands is long.
                val start = System.nanoTime()
                do {
                    instrumentation.waitForIdleSync()
                    Thread.sleep(500)
                    found += read()
                } while (!complete() && System.nanoTime() - start < 5_000_000_000L)
                while (!complete() && System.nanoTime() - start < 60_000_000_000L && automation.rootInActiveWindow?.let(::scroll) == true) {
                    Thread.sleep(500)
                    found += read()
                }
                if (!complete()) Log.i("Names", "INCOMPLETE $where panel=${onMain { desk.panel }}")
                expected.filterNot { word -> found.any { word in it } }.forEach { problems += "$where: missing $it" }
            }
            fun panel(value: Panel, vararg expected: String) {
                onMain { desk.panel = value }
                look(value.name, *expected)
            }

            until("the first note") { onMain { desk.ready } }
            val files = File(instrumentation.targetContext.filesDir, "vaults/" + onMain { desk.vaultName } + "/" + name)
            folder = files
            files.mkdirs()
            File(files, "一覧.md").writeText("# 見出しの例\n\n[[次の例]]\n\n・ 観察\n")
            File(files, "次の例.md").writeText("# 次の例\n\n[[一覧]]\n")
            File(files, "index.html").writeText("<!doctype html>\n<title>ページの題名</title>\n<link rel=\"stylesheet\" href=\"style.css\">\n<p>ページの本文</p>\n<button>押す</button>\n")
            File(files, "style.css").writeText("p { color: green }\n")
            onMain { desk.go("$name/一覧.md") }
            until("the note") { onMain { desk.note.path == "$name/一覧.md" && desk.structure.links.isNotEmpty() } }

            val wide = instrumentation.targetContext.resources.configuration.run { isWide(screenWidthDp, screenHeightDp) }
            look("window", tr(if (wide) "Sidebar" else "Notes"), tr("Commands"), tr("Markdown body"),
                tr("Back"), tr("Search"), tr("New note"), tr("Outline and links"), tr("Settings"))
            onMain { desk.refreshLibrary() }
            until("the new folder") { onMain { !desk.indexing && name in desk.folderPaths } }
            panel(Panel.NOTES, tr("Search notes"), tr("Refresh"), tr("New folder"), tr("File options"))
            onMain { desk.search("次の例") }
            val press = AccessibilityNodeInfo.AccessibilityAction.ACTION_LONG_CLICK
            fun openMenu(node: AccessibilityNodeInfo): Boolean =
                (!node.isEditable && node.isClickable && press in node.actionList &&
                    name in words(node) && "次の例" in words(node) && node.performAction(press.id)) ||
                    children(node).any(::openMenu)
            until("long-press on a note") {
                if (Build.VERSION.SDK_INT >= 34) automation.clearCache()
                automation.rootInActiveWindow?.let(::openMenu) == true
            }
            look("NOTE MENU", tr("Open"), tr("Open in new tab"), tr("Add bookmark"), tr("Duplicate"), tr("Copy path"), tr("Rename…"),
                tr("Move to…"), tr("Delete…"))
            instrumentation.sendKeyDownUpSync(KeyEvent.KEYCODE_BACK)
            onMain { desk.search("") }
            panel(Panel.OPEN, tr("Note name or alias"), "次の例")
            panel(Panel.TABS, tr("New tab"), tr("Close {0}", "$name/一覧"))
            panel(Panel.SETTINGS, tr("Language"), tr("Text font"), tr("Font size"), tr("Continue lists on Enter"))
            panel(Panel.OUTLINE, "見出しの例", "次の例")
            panel(Panel.SHORTCUTS, tr("Search shortcuts"), "Ctrl+N")
            panel(Panel.ABOUT, tr("Manual"), tr("Licences of the parts"), tr("Keyboard shortcuts"))
            panel(Panel.LICENCES, tr("Close"))
            panel(Panel.AGENT, tr("New chat"), tr("AI settings"), tr("Message"), tr("Send"))
            panel(Panel.AI, tr("Endpoint URL"), tr("API key (optional)"), tr("Model ID"), tr("Fetch models"), tr("Save"))
            panel(Panel.COMMANDS, tr("Search commands"), tr("New tab"), tr("Open today’s note"), tr("Bookmarks"),
                tr("Insert template…"), tr("Unlinked mentions"), tr("Next match"), tr("Horizontal line"), tr("Insert link"),
                tr("Attach file…"), tr("Add photo…"), tr("Toggle task"), tr("Undo"), tr("Save"), tr("Rename…"), tr("Copy path"),
                tr("Delete…"), tr("All open tabs"), tr("Reading view"), tr("Default text size"), tr("Switch vault…"),
                tr("Sync and conflicts"), tr("Approval history"), tr("AI settings"), tr("About Sanukite"))
            // Other tests leave Vaults behind.
            onMain { desk.vaults = listOf(desk.vaultName) }
            panel(Panel.VAULT, tr("New vault…"), tr("Import a copy"), tr("HTML apps and source"), tr("Sync and conflicts"))
            panel(Panel.SYNC, tr("Scan QR code"), tr("Invitation code"), tr("PIN (if required)"))

            // A command runs only from the panel that offers it.
            val text = onMain { desk.source }
            onMain { desk.panel = Panel.COMMANDS; desk.command(BundledCommand.MARKDOWN_LIST, text.indexOf('・'), text.length) }
            until("the proposal") { onMain { desk.panel == Panel.PREVIEW && desk.proposal != null } }
            look("PREVIEW", tr("Apply changes"), tr("Reject"))
            onMain { desk.closePanel() }
            until("the end of the command") { onMain { !desk.busy } }
            onMain { desk.openReview(false) }
            until("the list of proposals") { onMain { desk.panel == Panel.REVIEW && desk.reviewItems.isNotEmpty() } }
            look("REVIEW", tr("Select {0}", "$name/一覧"), tr("Approve selected"), tr("Select all"))
            until("the checked proposals") { onMain { !desk.busy } }
            onMain { desk.selectAllProposals(); desk.processReview("reject") }
            until("the rejection") { onMain { !desk.busy } }

            onMain { desk.closePanel(); desk.recoveries() }
            until("the versions") { onMain { desk.panel == Panel.RECOVERY } }
            look("RECOVERY")
            onMain { desk.closePanel(); desk.listSources() }
            until("the list of apps") { onMain { desk.panel == Panel.SOURCES } }
            look("SOURCES", "$name/index.html")
            onMain { desk.openSource("$name/index.html") }
            until("the page") { onMain { desk.page != null } }
            // The title of the page is the name of the view, and its controls reach the reader too.
            look("APP", tr("Close"), tr("Source"), "ページの題名", "押す")
            onMain { desk.showPage(false) }
            look("source", tr("Source"), tr("Preview"), "style.css")
            onMain { desk.closePanel(); desk.trash() }
            until("the deletion") { onMain { !desk.busy && !desk.note.path.startsWith(name) } }
        }
        folder?.deleteRecursively()
        assertEquals("", problems.joinToString("\n"))
    }
}
