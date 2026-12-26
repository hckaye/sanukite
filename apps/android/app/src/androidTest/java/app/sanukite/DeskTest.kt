package app.sanukite

import android.os.Bundle
import android.graphics.Typeface
import android.util.TypedValue
import android.view.ViewGroup
import android.view.accessibility.AccessibilityNodeInfo
import androidx.core.view.descendants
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
import kotlinx.coroutines.runBlocking

@RunWith(AndroidJUnit4::class)
class DeskTest {
    private val instrumentation = InstrumentationRegistry.getInstrumentation()
    private fun <T> onMain(work: () -> T): T {
        var result: Result<T>? = null
        instrumentation.runOnMainSync { result = runCatching(work) }
        return result!!.getOrThrow()
    }
    private fun until(what: String, seconds: Int = 40, test: () -> Boolean) {
        val end = System.nanoTime() + seconds * 1_000_000_000L
        while (!test()) {
            assertTrue("Timed out waiting for $what", System.nanoTime() < end)
            Thread.sleep(100)
        }
    }
    /** Starts the app as after a restart: nothing of the closed one stays but its files and settings. */
    private fun started(work: (Desk) -> Unit) = ActivityScenario.launch(MainActivity::class.java).use { scenario ->
        lateinit var desk: Desk
        scenario.onActivity { desk = ViewModelProvider(it)[Desk::class.java] }
        until("the first note") { onMain { desk.ready && !desk.busy } }
        work(desk)
    }

    @Test fun typographyAppliesToTheEditorAndPersists() {
        ActivityScenario.launch(MainActivity::class.java).use { scenario ->
            lateinit var desk: Desk
            lateinit var root: ViewGroup
            scenario.onActivity {
                root = it.findViewById(android.R.id.content)
                desk = ViewModelProvider(it)[Desk::class.java]
            }
            until("editor") { onMain { desk.ready && root.descendants.any { it is NativeEditor } } }
            val prefs = desk.preferences
            val font = prefs.font
            val size = prefs.size
            val spacing = prefs.spacing
            try {
                onMain {
                    desk.panel = Panel.SETTINGS
                    prefs.textFont("monospace")
                    prefs.textSize(23)
                    prefs.lineHeight(18)
                }
                until("typography applied") { onMain {
                    val editor = root.descendants.filterIsInstance<NativeEditor>().first()
                    val px = TypedValue.applyDimension(TypedValue.COMPLEX_UNIT_SP, 23f, editor.resources.displayMetrics)
                    editor.typeface == Typeface.create("monospace", Typeface.NORMAL) &&
                        editor.textSize == px && editor.lineSpacingMultiplier == 1.8f
                } }
                val loaded = EditorPreferences(instrumentation.targetContext.getSharedPreferences("desk", 0))
                assertEquals("monospace", loaded.font)
                assertEquals(23, loaded.size)
                assertEquals(18, loaded.spacing)
                onMain { prefs.resetType() }
                assertEquals("", prefs.font)
                assertEquals(17, prefs.size)
            } finally {
                onMain {
                    prefs.textFont(font)
                    prefs.textSize(size)
                    prefs.lineHeight(spacing)
                    desk.closePanel()
                }
            }
        }
    }

    @Test fun aPanelOpensAtItsTopAfterAScrolledOne() {
        fun nodes(node: AccessibilityNodeInfo): List<AccessibilityNodeInfo> =
            listOf(node) + (0 until node.childCount).mapNotNull(node::getChild).flatMap(::nodes)
        fun window() = instrumentation.uiAutomation.rootInActiveWindow?.let(::nodes).orEmpty()
        /** Only what is in view of a panel is told to a screen reader, and so to this test. */
        fun shown(text: String) = window().any { it.text?.toString() == text }
        val down = AccessibilityNodeInfo.AccessibilityAction.ACTION_SCROLL_DOWN
        started { desk ->
            val name = "一覧-" + UUID.randomUUID()
            val pages = File(instrumentation.targetContext.filesDir, "vaults/" + onMain { desk.vaultName } + "/" + name)
            pages.mkdirs()
            for (i in 10 until 50) File(pages, "page-$i.html").writeText("<p>$i</p>\n")
            onMain { desk.vaults = List(40) { "Vault $it" }; desk.panel = Panel.VAULT }
            until("the top of the first panel") { shown(tr("Vaults")) }
            until("its end") {
                window().firstOrNull { down in it.actionList }?.performAction(down.id)
                Thread.sleep(400)
                shown(tr("Settings"))
            }
            onMain { desk.listSources() }
            try { until("the top of the next panel", 10) { shown(tr("HTML apps and sources")) && shown("$name/page-10.html") } }
            finally { pages.deleteRecursively() }
            onMain { desk.closePanel() }
        }
    }

    @Test fun movingAFolderKeepsTheActiveNoteTabsAndHistory() {
        val folder = "移動-" + UUID.randomUUID()
        val renamed = "$folder-2"
        started { desk ->
            fun action(work: () -> Unit) {
                onMain(work)
                until("file operation") { onMain { !desk.busy } }
                assertEquals("", onMain { desk.problem })
            }
            action { desk.createFolder(folder) }
            until("empty folder in tree") { onMain { folder in desk.folderPaths } }
            action { desk.createNote("$folder/朝") }
            onMain { desk.toggleBookmark("$folder/朝.md") }
            until("bookmark added") { onMain { "$folder/朝.md" in desk.bookmarks } }
            action { desk.createNote("$folder/昼", "$folder/朝.md") }
            action { desk.rename(renamed, folder, folder = true) }
            until("bookmark moved") { onMain { "$renamed/朝.md" in desk.bookmarks } }
            assertEquals("$renamed/昼.md", onMain { desk.note.path })
            assertEquals(listOf("$renamed/朝.md", "$renamed/昼.md"), onMain { desk.tabs.filter { it.startsWith(renamed) } })
            action { desk.back() }
            assertEquals("$renamed/朝.md", onMain { desk.note.path })
            action { desk.trash("$renamed/昼.md") }
            assertEquals("$renamed/朝.md", onMain { desk.note.path })
            action { desk.trash() }
            action { desk.deleteFolder(renamed) }
            until("folder and bookmark removed") { onMain {
                desk.folderPaths.none { it.startsWith(folder) } && desk.bookmarks.none { it.startsWith(folder) }
            } }
        }
    }

    @Test fun followingAMissingLinkAsksFirstAndNeverOverwritesANewFile() {
        started { desk ->
            val files = File(instrumentation.targetContext.filesDir, "vaults/" + onMain { desk.vaultName })
            val title = "参照-" + UUID.randomUUID()
            fun follow(target: String) {
                onMain { desk.resolve(target) }
                until("creation prompt") { onMain { desk.missingLink == "$target.md" } }
            }
            follow(title)
            onMain { desk.settleMissingLink(false) }
            assertTrue(!File(files, "$title.md").exists())
            follow(title)
            onMain { desk.settleMissingLink(true) }
            until("created note") { onMain { !desk.busy && desk.note.path == "$title.md" } }
            assertEquals("", File(files, "$title.md").readText())
            val collision = "$title-2"
            follow(collision)
            val occupied = File(files, "$collision.md")
            occupied.writeText("# 既存の内容\n")
            try {
                onMain { desk.settleMissingLink(true) }
                until("write rejected") { onMain { !desk.busy && desk.problem.isNotBlank() } }
                assertEquals("# 既存の内容\n", occupied.readText())
                assertEquals("$title.md", onMain { desk.note.path })
            } finally { occupied.delete() }
            onMain { desk.trash() }
            until("cleanup") { onMain { !desk.busy } }
        }
    }

    @Test fun theNextStartDoesNotLookForADeletedNote() {
        val path = "削除-" + UUID.randomUUID() + ".md"
        started { desk ->
            File(instrumentation.targetContext.filesDir, "vaults/" + onMain { desk.vaultName } + "/" + path).writeText("# 本文\n")
            onMain { desk.go(path) }
            until("the note") { onMain { !desk.busy && desk.note.path == path } }
        }
        started { desk ->
            assertEquals("The last note opens again", path, onMain { desk.note.path })
            onMain { desk.trash() }
            until("the deletion") { onMain { !desk.busy && desk.note.version.isEmpty() } }
        }
        started { desk ->
            assertEquals("", onMain { desk.problem })
            assertEquals("", onMain { desk.note.version })
            val preview = runBlocking {
                assertTrue(path in desk.missingNotes())
                desk.missingNote(path)
            }
            assertEquals("# 本文\n", preview.text)
            onMain { desk.restoreMissing(preview) }
            until("restoration") { onMain { !desk.busy && desk.note.path == path } }
            assertEquals(preview, onMain { desk.note })
            assertTrue(path !in runBlocking { desk.missingNotes() })
        }
    }

    @Test fun goingBackPassesOverADeletedNoteAndFindsARenamedOne() {
        val folder = "履歴-" + UUID.randomUUID()
        started { desk ->
            val files = File(instrumentation.targetContext.filesDir, "vaults/" + onMain { desk.vaultName })
            fun open(name: String) {
                onMain { desk.go("$folder/$name.md") }
                until(name) { onMain { !desk.busy && desk.note.path == "$folder/$name.md" } }
            }
            fun back() {
                onMain { desk.back() }
                until("the way back") { onMain { !desk.busy } }
            }
            File(files, folder).mkdirs()
            for (name in listOf("朝", "昼", "夜")) {
                File(files, "$folder/$name.md").writeText("# 記録\n")
                open(name)
            }
            open("朝")
            onMain { desk.rename("$folder/夜明け") }
            until("the new name") { onMain { !desk.busy && desk.note.path == "$folder/夜明け.md" } }
            File(files, "$folder/昼.md").delete()
            back()
            assertEquals("$folder/夜.md", onMain { desk.note.path })
            back()
            assertEquals(onMain { desk.problem }, "$folder/夜明け.md", onMain { desk.note.path })
            onMain { desk.trash() }
            until("the deletion") { onMain { !desk.busy && desk.note.version.isEmpty() } }
            File(files, folder).deleteRecursively()
        }
    }

    @Test fun unsavedTextThatBecomesANoteLeavesNoDraft() {
        val path = "競合-" + UUID.randomUUID() + ".md"
        fun nodes(node: AccessibilityNodeInfo): List<AccessibilityNodeInfo> =
            listOf(node) + (0 until node.childCount).mapNotNull(node::getChild).flatMap(::nodes)
        started { desk ->
            val name = onMain { desk.vaultName }
            val file = File(instrumentation.targetContext.filesDir, "vaults/$name/$path")
            fun drafts() = Bridge(instrumentation.targetContext, name).list("drafts").objects()
                .filter { it.getString("path") == path }.map { it.getString("text") }
            file.writeText("# 原本\n")
            onMain { desk.go(path) }
            until("the note") { onMain { !desk.busy && desk.note.path == path } }
            file.writeText("# ほかのアプリの内容\n")
            until("typing") {
                instrumentation.uiAutomation.rootInActiveWindow?.let(::nodes).orEmpty().firstOrNull { it.isEditable }
                    ?.performAction(AccessibilityNodeInfo.ACTION_SET_TEXT, Bundle().apply {
                        putCharSequence(AccessibilityNodeInfo.ACTION_ARGUMENT_SET_TEXT_CHARSEQUENCE, "# 手元の内容\n")
                    }) == true
            }
            until("the draft") { onMain { desk.problem.isNotEmpty() } && drafts() == listOf("# 手元の内容\n") }
            onMain { desk.copyRecovery(desk.source) }
            until("the copy") { onMain { !desk.busy && desk.note.path != path && desk.note.version.isNotEmpty() } }
            assertEquals("# 手元の内容\n", onMain { desk.note.text })
            assertEquals("# ほかのアプリの内容\n", file.readText())
            assertEquals(emptyList<String>(), drafts())
            onMain { desk.trash() }
            until("the deletion") { onMain { !desk.busy && desk.note.version.isEmpty() } }
            file.delete()
        }
    }
}
