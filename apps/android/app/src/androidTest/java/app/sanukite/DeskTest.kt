package app.sanukite

import android.app.Application
import android.content.ClipData
import android.content.ClipboardManager
import android.content.pm.ActivityInfo
import android.graphics.Bitmap
import android.net.Uri
import android.os.Bundle
import android.os.SystemClock
import android.graphics.Typeface
import android.util.TypedValue
import android.view.InputDevice
import android.view.KeyEvent
import android.view.MotionEvent
import android.view.View
import android.view.ViewGroup
import android.view.accessibility.AccessibilityNodeInfo
import android.view.inputmethod.BaseInputConnection
import androidx.core.view.ContentInfoCompat
import androidx.core.view.ViewCompat
import androidx.core.view.descendants
import androidx.lifecycle.ViewModelProvider
import androidx.test.core.app.ActivityScenario
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import org.json.JSONObject
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import java.io.File
import java.io.RandomAccessFile
import java.util.UUID
import kotlinx.coroutines.MainScope
import kotlinx.coroutines.launch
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
    /** Waits until the list and the index know what other programs did with the files. */
    private fun indexed(desk: Desk) {
        onMain { desk.refreshLibrary() }
        until("the index") { onMain { !desk.indexing } }
    }
    /** Starts the app as after a restart: nothing of the closed one stays but its files and settings. */
    private fun started(work: (Desk) -> Unit) = ActivityScenario.launch(MainActivity::class.java).use { scenario ->
        lateinit var desk: Desk
        scenario.onActivity { desk = ViewModelProvider(it)[Desk::class.java] }
        until("the first note") { onMain { desk.ready && !desk.busy && !desk.indexing } }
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
                onMain { prefs.textFont(""); prefs.textSize(DEFAULT_SIZE) }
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

    @Test fun choicesOfEarlierVersionsStayAndOthersTakeTheUsualValue() {
        val store = instrumentation.targetContext.getSharedPreferences("choices-" + UUID.randomUUID(), 0)
        with(EditorPreferences(store)) {
            assertEquals(listOf(300, 4), listOf(saveDelay, indent))
            assertTrue(spelling && !limitWidth && smartLists && toolbar && codeFont.isEmpty())
            indentBy(3)
            autoSave(250)
            assertEquals(listOf(300, 4), listOf(saveDelay, indent))
            indentBy(2)
            checkSpelling(false)
        }
        store.edit().putInt("saveDelay", 5000).commit()
        with(EditorPreferences(store)) {
            assertEquals(listOf(5000, 2), listOf(saveDelay, indent))
            assertFalse(spelling)
        }
        store.edit().putInt("saveDelay", 7).commit()
        assertEquals(300, EditorPreferences(store).saveDelay)
        store.edit().clear().commit()
    }

    @Test fun theAiPanelKeepsItsKeyAndTellsWhyARequestFailed() {
        started { desk ->
            val chat = desk.agent
            val here = Connection("http://127.0.0.1:9/v1", Connection.CHAT, "model")
            try {
                onMain { runBlocking { chat.connect(here, "secret", save = true, known = listOf("model")) } }
                val context = instrumentation.targetContext
                val vault = Bridge(context, onMain { desk.vaultName })
                val later = AgentChat(context.applicationContext as Application, context.getSharedPreferences("desk", 0),
                    MainScope(), { vault }) { throw it }
                onMain { runBlocking { later.load() } }
                assertEquals(here to "secret", later.connection to later.currentKey())
                assertTrue("secret" !in context.getSharedPreferences("pairs", 0).all.toString())
                onMain { chat.prompt = "こんにちは"; chat.send() }
                assertTrue("The first message asks", onMain { chat.asking && !chat.busy && chat.turns.isEmpty() })
                onMain { chat.send(confirmed = true) }
                until("the failure") { onMain { chat.finished != null && !chat.busy } }
                onMain {
                    assertEquals(tr("Request failed"), chat.activity)
                    assertEquals("こんにちは", chat.turns.first().text)
                    assertTrue(chat.turns.last().text.length > 1 && !chat.compares && chat.files == 0)
                    chat.newChat()
                    assertTrue(chat.turns.isEmpty() && chat.finished == null)
                }
            } finally {
                onMain { runBlocking { chat.connect(Connection(), "", save = false, known = emptyList()) } }
            }
            assertTrue(!chat.savedKey)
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
            try { until("the top of the next panel", 10) { shown(tr("HTML apps and source")) && shown("$name/page-10.html") } }
            finally { pages.deleteRecursively() }
            onMain { desk.closePanel() }
        }
    }

    @Test fun theButtonsOfAConflictAreBelowItsFoldedComparison() {
        fun nodes(node: AccessibilityNodeInfo): List<AccessibilityNodeInfo> =
            listOf(node) + (0 until node.childCount).mapNotNull(node::getChild).flatMap(::nodes)
        fun window() = instrumentation.uiAutomation.rootInActiveWindow?.let(::nodes).orEmpty()
        fun shown(text: String) = window().any { it.text?.toString() == text }
        fun field() = window().any { node -> node.actionList.any { it.id == AccessibilityNodeInfo.ACTION_SET_TEXT } }
        /** A small screen has to scroll a little. */
        fun reach(what: String, test: () -> Boolean) = until(what, 20) {
            test() || run {
                val down = AccessibilityNodeInfo.AccessibilityAction.ACTION_SCROLL_DOWN
                window().firstOrNull { down in it.actionList }?.performAction(down.id)
                Thread.sleep(400)
                test()
            }
        }
        val rows = (1..400).joinToString(",") { """{"kind":"local","text":"行 $it"}""" }
        fun conflict(name: String) = JSONObject("""{"id":"$name","path":"$name.md","local":"一","remote":"二",
            "choices":["both","local","remote","manual"],"compare":{"summary":"違い $name","legend":"","rows":[$rows]}}""")
        started { desk ->
            onMain {
                desk.records = List(200) { conflict("競合 $it") }
                desk.panel = Panel.CONFLICT
            }
            try {
                until("the first conflict") { shown("違い 競合 0") && shown(tr("Show all lines ({0})", 400)) }
                for (button in listOf("Keep both", "Use this device’s", "Use the synced one", "Merge by hand"))
                    reach(button) { shown(tr(button)) }
                assertFalse("The field waits until it is chosen", field())
                val click = AccessibilityNodeInfo.AccessibilityAction.ACTION_CLICK
                // The words are inside of the button.
                var button: AccessibilityNodeInfo? = window().first { it.text?.toString() == tr("Merge by hand") }
                while (button != null && click !in button.actionList) button = button.parent
                assertTrue("It can be pressed", button?.performAction(click.id) == true)
                reach("the field") { field() }
            } finally { onMain { desk.closePanel(); desk.records = emptyList() } }
        }
    }

    @Test fun movingAFolderKeepsTheActiveNoteTabsAndHistory() {
        val folder = "移動-" + UUID.randomUUID()
        val renamed = "$folder-2"
        val copy = tr("{0} copy", "朝")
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
            action { desk.duplicate("$folder/朝.md") }
            action { desk.pinTab("$folder/朝.md") }
            action { desk.rename(renamed, folder, folder = true) }
            until("bookmark moved") { onMain { "$renamed/朝.md" in desk.bookmarks } }
            assertEquals("$renamed/$copy.md", onMain { desk.note.path })
            assertEquals(listOf("$renamed/朝.md", "$renamed/$copy.md"), onMain { desk.tabs.filter { it.startsWith(renamed) } })
            assertTrue(onMain { "$renamed/朝.md" in desk.pinned })
            action { desk.back() }
            assertEquals("$renamed/朝.md", onMain { desk.note.path })
            action { desk.forward() }
            assertEquals("$renamed/$copy.md", onMain { desk.note.path })
            action { desk.back() }
            action { desk.closeTab("$renamed/$copy.md") }
            assertTrue(onMain { desk.canReopen && "$renamed/$copy.md" !in desk.tabs })
            action { desk.reopenTab() }
            assertEquals("$renamed/$copy.md", onMain { desk.note.path })
            assertTrue(onMain { !desk.canGoForward })
            action { desk.back() }
            action { desk.trash("$renamed/$copy.md") }
            assertEquals("$renamed/朝.md", onMain { desk.note.path })
            action { desk.closeTab() }
            assertTrue(onMain { "$renamed/朝.md" !in desk.tabs && "$renamed/朝.md" !in desk.pinned })
            action { desk.reopenTab() }
            assertTrue("A tab comes back pinned", onMain { desk.note.path == "$renamed/朝.md" && "$renamed/朝.md" in desk.pinned })
            action { desk.trash() }
            assertTrue(onMain { "$renamed/朝.md" !in desk.pinned })
            action { desk.deleteFolder(renamed) }
            until("folder and bookmark removed") { onMain {
                desk.folderPaths.none { it.startsWith(folder) } && desk.bookmarks.none { it.startsWith(folder) }
            } }
        }
    }

    @Test fun aCopyLiesBesideTheNoteAndOpensAtOnce() {
        val folder = "複製-" + UUID.randomUUID()
        val name = tr("{0} copy", "朝")
        started { desk ->
            val files = File(instrumentation.targetContext.filesDir, "vaults/" + onMain { desk.vaultName } + "/" + folder)
            fun action(work: () -> Unit) {
                onMain(work)
                until("file operation") { onMain { !desk.busy } }
                assertEquals("", onMain { desk.problem })
            }
            files.mkdirs()
            File(files, "朝.md").writeText("# 朝\n")
            action { desk.go("$folder/朝.md") }
            for (expected in listOf("$name.md", "$name 1.md", "$name 2.md")) {
                action { desk.duplicate("$folder/朝.md") }
                assertEquals("$folder/$expected", onMain { desk.note.path })
                assertEquals("# 朝\n", File(files, expected).readText())
            }
            val tabs = onMain { desk.tabs.toList() }
            val at = tabs.indexOf("$folder/朝.md")
            onMain {
                assertTrue(desk.canMoveTab("$folder/朝.md", at + 1) && !desk.canMoveTab("$folder/朝.md", tabs.size))
                desk.pinTab("$folder/朝.md")
                assertTrue("A pinned tab stays among its kind", !desk.canMoveTab("$folder/朝.md", tabs.size - 1))
            }
            for (expected in listOf("朝.md", "$name.md", "$name 1.md", "$name 2.md")) action { desk.trash("$folder/$expected") }
            action { desk.deleteFolder(folder) }
        }
    }

    @Test fun aFolderThatIsNotThereIsNamedAndWritingGoesOn() {
        val name = "外-" + UUID.randomUUID().toString().take(8)
        val context = instrumentation.targetContext
        val trees = context.getSharedPreferences("trees", 0)
        started { desk ->
            val first = onMain { desk.vaultName }
            fun open(vault: String, create: Boolean = false) {
                onMain { desk.openVault(vault, create) }
                until("the vault $vault") { onMain { desk.ready && !desk.busy && desk.vaultName == vault } }
            }
            open(name, create = true)
            open(first)
            trees.edit().putString("folder/$name", "content://com.android.externalstorage.documents/tree/primary%3A" + Uri.encode(name)).commit()
            try {
                open(name)
                val said = tr("The folder “{0}” can’t be opened. This app has a copy of your notes, and you can go on writing.", name)
                until("the word about the folder") { onMain { desk.problem == said } }
                assertEquals(tr("Reconnect folder") to tr("Switch vault…"), onMain { desk.failure.action to desk.failure.other?.first })
                onMain { desk.createNote("続き.md") }
                until("a note") { onMain { !desk.busy && desk.note.path == "続き.md" } }
                assertTrue(File(context.filesDir, "vaults/$name/続き.md").isFile)
                onMain { desk.problem = ""; desk.lookAtFolder() }
                Thread.sleep(500)
                assertEquals("It is said once", "", onMain { desk.problem })
                onMain { desk.lookAtFolder(asked = true) }
                until("the answer") { onMain { desk.problem == said } }
                open(first)
                assertEquals("", onMain { desk.problem })
            } finally { trees.edit().remove("folder/$name").commit() }
            onMain { desk.hideVault(name) }
        }
    }

    @Test fun aDailyNotesFolderThatIsGoneIsNamedAndLeadsToItsSetting() {
        val folder = "日誌-" + UUID.randomUUID()
        started { desk ->
            val name = onMain { desk.vaultName }
            val db = Bridge(instrumentation.targetContext, name)
            val before = db.noteOptions()
            val place = File(instrumentation.targetContext.filesDir, "vaults/$name/$folder").apply { mkdirs() }
            try {
                db.noteOptions(before.copy(dailyFolder = folder))
                assertTrue(place.delete())
                onMain { desk.openDailyNote() }
                until("the word about the folder") { onMain { !desk.busy && desk.problem.isNotEmpty() } }
                assertEquals(tr("The daily notes folder “{0}” was not found.", folder) to tr("Choose a folder…"),
                    onMain { desk.problem to desk.failure.action })
                onMain { desk.failure.run() }
                assertEquals(Panel.SETTINGS, onMain { desk.panel })
                onMain { desk.problem = ""; desk.closePanel() }
            } finally { db.noteOptions(before) }
        }
    }

    @Test fun aVaultLeavesTheListButKeepsItsFiles() {
        val name = "片付け-" + UUID.randomUUID().toString().take(8)
        started { desk ->
            val first = onMain { desk.vaultName }
            onMain { desk.openVault(name, create = true) }
            until("the new vault") { onMain { desk.ready && !desk.busy && desk.vaultName == name && name in desk.vaults } }
            until("an empty list") { onMain { desk.emptyVault } }
            assertTrue(onMain { desk.vaultNameProblem(name) } != null)
            onMain { desk.hideVault(name) }
            assertTrue("The open vault stays", onMain { name in desk.vaults })
            onMain { desk.openVault(first) }
            until("the first vault") { onMain { desk.ready && !desk.busy && desk.vaultName == first && name in desk.vaults } }
            onMain { desk.hideVault(name) }
            assertTrue(onMain { name !in desk.vaults && name in desk.hiddenVaults })
            assertTrue(File(instrumentation.targetContext.filesDir, "vaults/$name").isDirectory)
            onMain { desk.news!!.run() }
            assertTrue(onMain { name in desk.vaults && desk.hiddenVaults.isEmpty() })
            onMain { desk.hideVault(name) }
        }
        started { desk ->
            until("the list") { onMain { desk.vaults.isNotEmpty() && !desk.indexing } }
            assertTrue(onMain { name !in desk.vaults && name in desk.hiddenVaults })
            onMain { desk.showVault(name) }
            assertTrue(onMain { name in desk.vaults })
            File(instrumentation.targetContext.filesDir, "vaults/$name").deleteRecursively()
        }
    }

    @Test fun deletingMovingAndRenamingCanBeTakenBack() {
        val folder = "取消-" + UUID.randomUUID()
        started { desk ->
            val files = File(instrumentation.targetContext.filesDir, "vaults/" + onMain { desk.vaultName })
            fun action(work: () -> Unit) {
                onMain(work)
                until("file operation") { onMain { !desk.busy } }
                assertEquals("", onMain { desk.problem })
            }
            fun undo() = action { desk.news!!.also { desk.news = null }.run() }
            action { desk.createFolder(folder) }
            File(files, "$folder/朝.md").writeText("# 朝\n")
            action { desk.go("$folder/朝.md") }
            onMain { desk.toggleBookmark("$folder/朝.md") }
            until("the bookmark") { onMain { "$folder/朝.md" in desk.bookmarks } }
            action { desk.rename("$folder/昼") }
            assertTrue(File(files, "$folder/昼.md").isFile)
            undo()
            assertEquals("$folder/朝.md", onMain { desk.note.path })
            assertTrue(File(files, "$folder/朝.md").isFile && !File(files, "$folder/昼.md").exists())
            assertEquals("Taking back offers nothing more", null, onMain { desk.news })
            action { desk.rename("朝-$folder") }
            undo()
            assertEquals("$folder/朝.md", onMain { desk.note.path })
            action { desk.trash() }
            assertTrue(!File(files, "$folder/朝.md").exists())
            undo()
            assertEquals("$folder/朝.md", onMain { desk.note.path })
            assertEquals("# 朝\n", File(files, "$folder/朝.md").readText())
            until("the bookmark again") { onMain { "$folder/朝.md" in desk.bookmarks } }
            action { desk.trash() }
            action { desk.deleteFolder(folder) }
            assertTrue(!File(files, folder).exists())
            undo()
            assertTrue(File(files, folder).isDirectory)
            action { desk.deleteFolder(folder) }
        }
    }

    @Test fun theLinksFollowANewNameAtOnceAndGoBackWithIt() {
        val folder = "旅-" + UUID.randomUUID()
        started { desk ->
            val files = File(instrumentation.targetContext.filesDir, "vaults/" + onMain { desk.vaultName })
            fun text(name: String) = File(files, "$folder/$name.md").readText()
            fun action(work: () -> Unit) {
                onMain(work)
                until("file operation") { onMain { !desk.busy } }
                assertEquals("", onMain { desk.problem })
            }
            fun undo() = action { desk.news!!.also { desk.news = null }.run() }
            action { desk.createFolder(folder) }
            File(files, "$folder/朝.md").writeText("# 朝\n")
            File(files, "$folder/一.md").writeText("[[$folder/朝]] と [[$folder/朝|あの朝]]\n")
            File(files, "$folder/二.md").writeText("[朝](朝.md)\n")
            action { desk.go("$folder/二.md") }
            action { desk.go("$folder/一.md") }
            onMain { desk.cursor = 3; desk.cursorEnd = 3 }
            action { desk.rename("$folder/昼", "$folder/朝.md") }
            assertEquals("[[$folder/昼]] と [[$folder/昼|あの朝]]\n", text("一"))
            assertEquals("[朝](昼.md)\n", text("二"))
            assertEquals("The open note is read again", text("一"), onMain { desk.source })
            assertEquals(Panel.CLOSED, onMain { desk.panel })
            assertEquals(tr("Renamed “{0}” and updated links in {1} notes.", "昼", 2), onMain { desk.news?.text })
            undo()
            assertEquals("[[$folder/朝]] と [[$folder/朝|あの朝]]\n", text("一"))
            assertEquals("[朝](朝.md)\n", text("二"))
            assertEquals(text("一"), onMain { desk.source })
            assertEquals("Taking back offers nothing more", null, onMain { desk.news })
            // A whole folder takes the links from outside of it along.
            File(files, "外-$folder.md").writeText("[[$folder/一]]\n")
            action { desk.rename("新-$folder", folder, folder = true) }
            assertEquals("[[新-$folder/一]]\n", File(files, "外-$folder.md").readText())
            assertEquals("新-$folder/一.md", onMain { desk.note.path })
            assertEquals(File(files, "新-$folder/一.md").readText(), onMain { desk.source })
            undo()
            assertEquals("[[$folder/一]]\n", File(files, "外-$folder.md").readText())
            assertEquals(text("一"), onMain { desk.source })
            assertEquals(0, Bridge(instrumentation.targetContext, onMain { desk.vaultName }).list("proposals").objects()
                .count { folder in it.getString("path") })
            action { desk.trash("外-$folder.md") }
            action { desk.deleteFolder(folder) }
        }
    }

    @Test fun aFolderGoesWithWhatIsInItAndComesBackWithItsTabs() {
        val folder = "片付け-" + UUID.randomUUID()
        started { desk ->
            val files = File(instrumentation.targetContext.filesDir, "vaults/" + onMain { desk.vaultName })
            fun action(work: () -> Unit) {
                onMain(work)
                until("file operation") { onMain { !desk.busy } }
                assertEquals("", onMain { desk.problem })
            }
            fun undo() = action { desk.news!!.also { desk.news = null }.run() }
            File(files, "$folder/図/空").mkdirs()
            File(files, "$folder/朝.md").writeText("# 朝\n")
            File(files, "$folder/昼.md").writeText("# 昼\n")
            File(files, "$folder/図/表.xlsx").writeText("表")
            assertEquals(FolderContents(2, 1, 2), onMain { runBlocking { desk.folderContents(folder) } })
            action { desk.go("$folder/朝.md") }
            action { desk.go("$folder/昼.md") }
            val tabs = onMain { desk.pinTab("$folder/朝.md"); desk.toggleBookmark("$folder/朝.md"); desk.tabs.toList() }
            until("the bookmark") { onMain { "$folder/朝.md" in desk.bookmarks } }
            action { desk.deleteFolder(folder) }
            assertFalse(File(files, folder).exists())
            assertTrue(onMain { desk.tabs.none { it.startsWith(folder) } && !desk.note.path.startsWith(folder) })
            assertEquals(tr("Deleted “{0}”.", folder), onMain { desk.news?.text })
            val listed = onMain { runBlocking { desk.deletedFolders() } }.single { it.path == folder }
            assertEquals(3, listed.files)
            val missing = onMain { runBlocking { desk.missingNotes() } }.filter { it.startsWith(folder) }
            assertEquals(listOf("$folder/図/表.xlsx", "$folder/昼.md", "$folder/朝.md"), missing.sorted())
            assertEquals("表".toByteArray().size.toLong(), onMain { runBlocking { desk.missingNote("$folder/図/表.xlsx") } }.second)
            undo()
            assertEquals(tabs, onMain { desk.tabs.toList() })
            assertEquals("$folder/昼.md", onMain { desk.note.path })
            assertTrue(onMain { "$folder/朝.md" in desk.pinned })
            assertTrue(File(files, "$folder/図/空").isDirectory && File(files, "$folder/図/表.xlsx").readText() == "表")
            until("the bookmark again") { onMain { "$folder/朝.md" in desk.bookmarks } }
            // A newer file of the same name stays.
            action { desk.deleteFolder(folder) }
            File(files, folder).mkdirs()
            File(files, "$folder/朝.md").writeText("新しい朝\n")
            val id = onMain { runBlocking { desk.deletedFolders() } }.single { it.path == folder }.id
            action { desk.restoreFolder(id, list = true) }
            assertEquals(tr("1 file has a newer file in its place and was not restored."), onMain { desk.news?.text })
            assertEquals("新しい朝\n", File(files, "$folder/朝.md").readText())
            assertEquals("# 昼\n", File(files, "$folder/昼.md").readText())
            action { desk.deleteFolder(folder) }
        }
    }

    @Test fun aLargeFileGetsAnotherNameGoesAndComesBack() {
        val folder = "動画-" + UUID.randomUUID()
        val size = 50L * 1024 * 1024 + 1
        started { desk ->
            val files = File(instrumentation.targetContext.filesDir, "vaults/" + onMain { desk.vaultName })
            fun action(work: () -> Unit) {
                onMain(work)
                until("file operation") { onMain { !desk.busy } }
                assertEquals("", onMain { desk.problem })
            }
            fun undo() = action { desk.news!!.also { desk.news = null }.run() }
            action { desk.createFolder(folder) }
            RandomAccessFile(File(files, "$folder/海.mp4"), "rw").use { it.setLength(size) }
            action { desk.rename("$folder/浜", "$folder/海.mp4") }
            assertEquals(size, File(files, "$folder/浜.mp4").length())
            undo()
            assertEquals(size, File(files, "$folder/海.mp4").length())
            action { desk.trash("$folder/海.mp4") }
            assertFalse(File(files, "$folder/海.mp4").exists())
            assertEquals(size, onMain { runBlocking { desk.missingNote("$folder/海.mp4") } }.second)
            undo()
            assertEquals(size, File(files, "$folder/海.mp4").length())
            // For good, as nobody wants it on the device of the next test.
            action { desk.trash("$folder/海.mp4") }
            runBlocking { desk.eraseMissing(desk.missingNote("$folder/海.mp4").first) }
            action { desk.deleteFolder(folder) }
        }
    }

    @Test fun anAttachmentIsRenamedMovedAndDeletedLikeANote() {
        val folder = "添付-" + UUID.randomUUID()
        started { desk ->
            val files = File(instrumentation.targetContext.filesDir, "vaults/" + onMain { desk.vaultName })
            fun action(work: () -> Unit) {
                onMain(work)
                until("file operation") { onMain { !desk.busy } }
                assertEquals("", onMain { desk.problem })
            }
            fun undo() = action { desk.news!!.also { desk.news = null }.run() }
            fun rows(shown: Boolean) = onMain { Library(desk.entries, desk.folderPaths, shown) }.visible(emptySet())
                .filter { it.path.startsWith(folder) }.map { it.path }
            action { desk.createFolder(folder) }
            File(files, "$folder/浜辺.pdf").writeText("%PDF-1.4")
            onMain { desk.refreshLibrary() }
            until("the list") { rows(true) == listOf(folder, "$folder/浜辺.pdf") }
            assertEquals(listOf(folder, "$folder/"), rows(false))
            action { desk.rename("$folder/海", "$folder/浜辺.pdf") }
            assertTrue(File(files, "$folder/海.pdf").isFile && !File(files, "$folder/浜辺.pdf").exists())
            undo()
            assertTrue(File(files, "$folder/浜辺.pdf").isFile)
            action { desk.openAttachment("$folder/浜辺.pdf") }
            until("the preview") { onMain { desk.attachment?.path == "$folder/浜辺.pdf" } }
            onMain { desk.closePanel() }
            action { desk.trash("$folder/浜辺.pdf") }
            assertFalse(File(files, "$folder/浜辺.pdf").exists())
            assertTrue("$folder/浜辺.pdf" in runBlocking { desk.missingNotes() })
            assertEquals(8L, runBlocking { desk.missingNote("$folder/浜辺.pdf") }.second)
            undo()
            assertEquals("%PDF-1.4", File(files, "$folder/浜辺.pdf").readText())
            action { desk.trash("$folder/浜辺.pdf") }
            action { desk.deleteFolder(folder) }
        }
    }

    @Test fun openTabsAndPinsSurviveARestart() {
        val first = "固定-" + UUID.randomUUID() + ".md"
        val second = "作業-" + UUID.randomUUID() + ".md"
        started { desk ->
            onMain { desk.createNote(first) }
            until("first tab") { onMain { !desk.busy && desk.note.path == first } }
            onMain { desk.pinTab(first); desk.createNote(second) }
            until("second tab") { onMain { !desk.busy && desk.note.path == second } }
        }
        started { desk ->
            assertEquals(second, onMain { desk.note.path })
            assertTrue(onMain { first in desk.pinned && first in desk.tabs && second in desk.tabs })
            onMain { desk.trash(first) }
            until("remove pinned tab") { onMain { !desk.busy && first !in desk.tabs } }
            onMain { desk.trash(second) }
            until("remove second tab") { onMain { !desk.busy && second !in desk.tabs } }
        }
    }

    @Test fun readingEmbedsAreInlineAndUnlinkedAliasesOpenAtTheMatch() {
        ActivityScenario.launch(MainActivity::class.java).use { scenario ->
            lateinit var desk: Desk
            lateinit var root: ViewGroup
            scenario.onActivity {
                root = it.findViewById(android.R.id.content)
                desk = ViewModelProvider(it)[Desk::class.java]
            }
            until("editor") { onMain { desk.ready && !desk.busy && root.descendants.any { it is NativeEditor } } }
            val editor = onMain { root.descendants.filterIsInstance<NativeEditor>().first() }
            val db = Bridge(instrumentation.targetContext, onMain { desk.vaultName })
            val id = UUID.randomUUID().toString().take(8)
            val title = "資料$id"
            val alias = "別名$id"
            val reference = "$title.md"
            val page = "本文$id.md"
            val other = "言及$id.md"
            val original = "🌸\n![[$title]]\n![[$title#概要]]\n![[未作成$id]]\n"
            fun save(path: String, text: String) = db.obj("save", "path" to path, "version" to "", "text" to text)
            save(reference, "---\naliases: [$alias]\n---\n# 概要\n要点\n# 続き\n![[本文$id]]")
            save(page, original)
            save(other, "🌸 今日の $alias を調べる")
            db.run("index")
            onMain { desk.go(page) }
            until("page") { onMain { !desk.busy && desk.note.path == page } }
            onMain { desk.mode = Mode.READ }
            fun previews() = editor.text.getSpans(0, editor.length(), NoteEmbedSpan::class.java)
            until("two resolved notes") { onMain { previews().size == 2 } }
            onMain {
                val cards = previews().map { it.note }.sortedBy { it.link.start }
                assertEquals("# 概要\n要点", cards[1].text)
                assertTrue(cards[0].text.contains("![[本文$id]]"))
                assertEquals("概要\n要点", cards[1].excerpt?.text)
                assertEquals("概要\n要点\n続き\n本文$id", cards[0].excerpt?.text)
                assertEquals(original, editor.text.toString())
                assertTrue(!desk.dirty)
                desk.mode = Mode.RAW
            }
            until("original Markdown") { onMain { previews().isEmpty() && editor.text.toString() == original } }
            onMain { desk.go(reference) }
            until("linked note") { onMain { desk.note.path == reference && !desk.busy } }
            val hit = runBlocking { desk.mentions(reference, SearchPage.first) }.items.single { it.path == other }
            assertTrue(hit.snippet.contains(alias))
            onMain { desk.go(hit.path, mention = hit) }
            until("alias selection") { onMain {
                desk.note.path == other && !desk.busy && editor.text.toString() == desk.source &&
                    editor.selectionStart >= 0 && editor.selectionEnd >= editor.selectionStart &&
                    editor.text.substring(editor.selectionStart, editor.selectionEnd) == alias
            } }
            for (path in listOf(other, reference, page)) {
                onMain { desk.trash(path) }
                until("remove test note") { onMain { !desk.busy && path !in desk.tabs } }
            }
        }
    }

    @Test fun propertyChangeIsOneNativeUndoAndRejectsStaleEdits() {
        ActivityScenario.launch(MainActivity::class.java).use { scenario ->
            lateinit var desk: Desk
            lateinit var root: ViewGroup
            scenario.onActivity {
                root = it.findViewById(android.R.id.content)
                desk = ViewModelProvider(it)[Desk::class.java]
            }
            val path = "属性-" + UUID.randomUUID() + ".md"
            val text = "📌 本文\n"
            until("editor") { onMain { desk.ready && !desk.busy } }
            File(instrumentation.targetContext.filesDir, "vaults/" + onMain { desk.vaultName } + "/" + path).writeText(text)
            onMain { desk.go(path) }
            until("editable note") { onMain { !desk.busy && root.descendants.filterIsInstance<NativeEditor>()
                .any { it.isEnabled && it.text.toString() == text } } }
            val editor = onMain { root.descendants.filterIsInstance<NativeEditor>().first() }
            val before = onMain {
                desk.panel = Panel.PROPERTIES
                editor.setSelection(text.length)
                PropertySource(desk)
            }
            val change = runBlocking { desk.changeProperty(before, NoteProperty("種類", "text", "旅"), null, false) }
            assertTrue(onMain { editor.applyProperty(before, change) })
            val after = onMain { editor.text.toString() }
            assertTrue(after.endsWith(text))
            assertEquals("旅", runBlocking { desk.properties(after).single { it.name == "種類" }.value })
            assertTrue(onMain { editor.onTextContextMenuItem(android.R.id.undo) })
            onMain { editor.snapshot() }
            assertEquals(text, onMain { desk.source })
            assertTrue(onMain { !editor.applyProperty(before, change) })
            onMain { desk.closePanel(); desk.trash() }
            until("clean up properties") { onMain { !desk.busy && path !in desk.tabs } }
        }
    }

    @Test fun keysAndCommandsWriteMarkdownInOneStepAlsoWhileAWordIsComposed() {
        ActivityScenario.launch(MainActivity::class.java).use { scenario ->
            lateinit var desk: Desk
            lateinit var root: ViewGroup
            scenario.onActivity {
                root = it.findViewById(android.R.id.content)
                desk = ViewModelProvider(it)[Desk::class.java]
            }
            until("the first note") { onMain { desk.ready && !desk.busy } }
            val path = "書式-" + UUID.randomUUID() + ".md"
            File(instrumentation.targetContext.filesDir, "vaults/" + onMain { desk.vaultName } + "/" + path).writeText("- 牛乳")
            onMain { desk.go(path) }
            until("editable note") { onMain { !desk.busy && root.descendants.filterIsInstance<NativeEditor>()
                .any { it.isEnabled && it.text.toString() == "- 牛乳" } } }
            val editor = onMain { root.descendants.filterIsInstance<NativeEditor>().first() }
            fun press(key: Int) = onMain { editor.onKeyDown(key, KeyEvent(KeyEvent.ACTION_DOWN, key)) }
            fun text() = onMain { editor.text.toString() }
            onMain { editor.requestFocus(); editor.setSelection(editor.length()) }
            assertTrue(press(KeyEvent.KEYCODE_ENTER))
            assertEquals("- 牛乳\n- ", text())
            assertTrue(press(KeyEvent.KEYCODE_TAB))
            assertEquals("- 牛乳\n    - ", text())
            onMain { editor.onTextContextMenuItem(android.R.id.undo) }
            assertEquals("- 牛乳\n- ", text())
            onMain {
                editor.append("卵")
                BaseInputConnection.setComposingSpans(editor.text)
                editor.setSelection(editor.length() - 1, editor.length())
                assertTrue(editor.composing)
                assertTrue(editor.format("bold"))
                assertTrue(!editor.composing)
            }
            assertEquals("- 牛乳\n- **卵**", text())
            onMain { assertEquals("卵", editor.text.substring(editor.selectionStart, editor.selectionEnd)) }
            onMain { editor.onTextContextMenuItem(android.R.id.undo) }
            assertEquals("- 牛乳\n- 卵", text())
            onMain { editor.snapshot(); desk.trash() }
            until("the deletion") { onMain { !desk.busy && path !in desk.tabs } }
        }
    }

    @Test fun aTagIsTakenFromTheListAndEscLeavesItClosed() {
        withNote("本文\n") { desk, editor, _ ->
            val tag = "札" + UUID.randomUUID().toString().take(8)
            val db = Bridge(instrumentation.targetContext, onMain { desk.vaultName })
            val other = "札-" + UUID.randomUUID() + ".md"
            val saved = db.obj("save", "path" to other, "text" to "#$tag\n", "version" to "")
            fun press(key: Int) = onMain { editor.locateLink(); editor.onKeyDown(key, KeyEvent(KeyEvent.ACTION_DOWN, key)) }
            fun type(words: String) = onMain { editor.text.insert(editor.selectionStart, words) }
            fun text() = onMain { editor.text.toString() }
            fun offered() = onMain { desk.settledMatching && desk.canComplete }
            fun quiet(what: String) {
                until("the looks") { onMain { desk.annotationsReady } }
                Thread.sleep(1_000)
                assertFalse(what, offered())
            }
            onMain { editor.requestFocus(); editor.setSelection(editor.length()) }
            type("#札")
            until("the tags") { offered() && onMain { desk.matching.any { it.label == "#$tag" && it.detail == "1" } } }
            type(tag.drop(1).take(6))
            until("the one tag") { offered() && onMain { desk.matching.map { it.insert } == listOf(tag) } }
            assertTrue(press(KeyEvent.KEYCODE_ENTER))
            assertEquals("本文\n#$tag", text())
            onMain { editor.onTextContextMenuItem(android.R.id.undo) }
            assertEquals("One step takes it back", "本文\n#" + tag.take(7), text())
            onMain { editor.onTextContextMenuItem(android.R.id.redo) }
            quiet("A complete tag")
            press(KeyEvent.KEYCODE_ENTER)
            assertEquals("本文\n#$tag\n", text())
            for (sign in listOf("#札", "[[札")) {
                type(sign)
                until("the list") { offered() }
                assertTrue(press(KeyEvent.KEYCODE_ESCAPE))
                type(tag.drop(1).take(3))
                quiet("After Esc")
                val before = text()
                press(KeyEvent.KEYCODE_ENTER)
                assertEquals(before + "\n", text())
            }
            type("#札")
            until("the next tag") { offered() }
            db.run("delete", "path" to other, "version" to saved.getString("version"))
        }
    }

    @Test fun aTableGetsRowsAndColumnsAndALineChangesItsPlace() {
        withNote("1. 朝\n2. 昼\n\n| a | b |\n| --- | --- |\n| 1 | 2 |\n") { desk, editor, _ ->
            val before = onMain { editor.text.toString() }
            fun caret(words: String) = onMain { editor.setSelection(editor.text.indexOf(words) + words.length) }
            fun settled() = until("the looks") { onMain { desk.annotationsReady && editor.isEnabled } }
            caret("| 1")
            assertTrue(onMain { editor.inTable })
            assertTrue(onMain { editor.format("rowBelow") })
            assertEquals("1. 朝\n2. 昼\n\n| a | b |\n| --- | --- |\n| 1 | 2 |\n|  |  |\n", onMain { editor.text.toString() })
            // Enter with a cell selected goes to the next row and leaves the words as they are.
            onMain { editor.setSelection(editor.text.indexOf("1 | 2"), editor.text.indexOf("1 | 2") + 1) }
            val rows = onMain { editor.text.toString() }
            assertTrue(onMain { editor.onKeyDown(KeyEvent.KEYCODE_ENTER, KeyEvent(KeyEvent.ACTION_DOWN, KeyEvent.KEYCODE_ENTER)) })
            assertEquals(rows to rows.indexOf("|  |") + 2, onMain { editor.text.toString() to editor.selectionEnd })
            caret("| a")
            onMain { desk.news = null; editor.changeTable(TableEdit.ROW_DELETE) }
            assertEquals(tr("The heading row cannot be deleted.") to rows, onMain { desk.news?.text to editor.text.toString() })
            onMain { desk.news = null }
            caret("| 1")
            settled()
            assertTrue(onMain { editor.format("alignRight") })
            onMain { repeat(2) { editor.onTextContextMenuItem(android.R.id.undo) } }
            assertEquals(before, onMain { editor.text.toString() })
            settled()
            caret("| a")
            onMain {
                editor.text.insert(editor.selectionEnd, "b")
                assertTrue("A new letter does not hide the table", editor.inTable && !desk.annotationsReady)
                editor.onTextContextMenuItem(android.R.id.undo)
            }
            settled()
            caret("朝")
            assertFalse(onMain { editor.inTable })
            assertFalse("Nothing happens outside of a table", onMain { editor.format("rowBelow") })
            assertTrue(onMain { editor.format("lineDown") })
            assertEquals("1. 昼\n2. 朝\n\n", onMain { editor.text.substring(0, 11) })
            assertEquals("朝", onMain { editor.text.substring(editor.selectionStart - 1, editor.selectionStart) })
            onMain { editor.onTextContextMenuItem(android.R.id.undo) }
            assertEquals(before, onMain { editor.text.toString() })
            onMain { editor.snapshot() }
            until("the end") { onMain { !desk.dirty } }
        }
    }

    @Test fun aTaskIsTickedRightAfterALetterAndNotOnceTheCaretHasLeft() {
        withNote("- [ ] 牛乳\n- [ ] 卵\n") { desk, editor, _ ->
            fun text() = onMain { editor.text.toString() }
            fun settled() = until("the looks") { onMain { desk.annotationsReady && editor.isEnabled } }
            onMain {
                editor.setSelection(8)
                editor.text.insert(8, "2")
                assertFalse(desk.annotationsReady)
                assertTrue(editor.activate(links = false))
            }
            until("the tick") { text() == "- [x] 牛乳2\n- [ ] 卵\n" }
            settled()
            onMain {
                editor.text.insert(8, "3")
                assertTrue(editor.activate(links = false))
                editor.setSelection(editor.length() - 1)
            }
            settled()
            Thread.sleep(500)
            assertEquals("- [x] 牛乳32\n- [ ] 卵\n", text())
            onMain { editor.snapshot() }
            until("the end") { onMain { !desk.dirty } }
        }
    }

    @Test fun aSyncThatNobodyAskedForWaitsForTheWriting() {
        withNote("朝\n") { desk, editor, _ ->
            until("nothing to wait for") { onMain { desk.canSyncAlone } }
            onMain {
                editor.append("昼")
                assertFalse("The text is not read or not saved yet", desk.canSyncAlone)
                editor.snapshot()
            }
            until("the save") { onMain { !desk.dirty && desk.canSyncAlone } }
            // Without a service there is nothing to keep up.
            val done = onMain { MainScope().launch { desk.keepSyncing() } }
            until("the end of it", 5) { done.isCompleted }
            assertFalse(onMain { desk.syncRunning })
        }
    }

    @Test fun turningTheDeviceKeepsTheUndoHistory() {
        ActivityScenario.launch(MainActivity::class.java).use { scenario ->
            lateinit var desk: Desk
            lateinit var root: ViewGroup
            scenario.onActivity {
                root = it.findViewById(android.R.id.content)
                desk = ViewModelProvider(it)[Desk::class.java]
            }
            fun editor() = root.descendants.filterIsInstance<NativeEditor>().first()
            until("editor") { onMain { desk.ready && !desk.busy && root.descendants.any { it is NativeEditor } && editor().isEnabled } }
            val path = "回転-" + UUID.randomUUID() + ".md"
            File(instrumentation.targetContext.filesDir, "vaults/" + onMain { desk.vaultName } + "/" + path).writeText("朝")
            onMain { desk.go(path) }
            until("the note") { onMain { !desk.busy && editor().isEnabled && editor().text.toString() == "朝" } }
            onMain { editor().append("食") }
            var width = 0
            scenario.onActivity {
                width = it.resources.configuration.screenWidthDp
                it.requestedOrientation = ActivityInfo.SCREEN_ORIENTATION_LANDSCAPE
            }
            // A device that is wide already stays as it is.
            until("the other side up", 15) {
                var now = 0
                scenario.onActivity { now = it.resources.configuration.screenWidthDp }
                now != width || width >= 600
            }
            onMain {
                assertEquals("朝食", editor().text.toString())
                assertTrue(editor().onTextContextMenuItem(android.R.id.undo))
                assertEquals("朝", editor().text.toString())
                editor().snapshot()
            }
            scenario.onActivity { it.requestedOrientation = ActivityInfo.SCREEN_ORIENTATION_UNSPECIFIED }
            onMain { desk.trash() }
            until("the deletion") { onMain { !desk.busy && path !in desk.tabs } }
        }
    }

    @Test fun theUndoHistoryComesBackWithItsTabUntilTheFileChangesElsewhere() {
        val names = List(2) { "履歴-$it-" + UUID.randomUUID() + ".md" }
        ActivityScenario.launch(MainActivity::class.java).use { scenario ->
            lateinit var desk: Desk
            lateinit var root: ViewGroup
            scenario.onActivity {
                root = it.findViewById(android.R.id.content)
                desk = ViewModelProvider(it)[Desk::class.java]
            }
            until("the first note") { onMain { desk.ready && !desk.busy } }
            val files = File(instrumentation.targetContext.filesDir, "vaults/" + onMain { desk.vaultName })
            names.forEach { File(files, it).writeText("# 朝\n") }
            val editor = onMain { root.descendants.filterIsInstance<NativeEditor>().first() }
            fun open(name: String, text: String) {
                onMain { desk.go(name) }
                until(name) { onMain { !desk.busy && editor.isEnabled && desk.note.path == name && editor.text.toString() == text } }
            }
            open(names[0], "# 朝\n")
            onMain { editor.append("食事"); editor.snapshot() }
            open(names[1], "# 朝\n")
            onMain { editor.onTextContextMenuItem(android.R.id.undo) }
            assertEquals("Another tab has a history of its own", "# 朝\n", onMain { editor.text.toString() })
            open(names[0], "# 朝\n食事")
            onMain { editor.onTextContextMenuItem(android.R.id.undo); editor.snapshot() }
            assertEquals("# 朝\n", onMain { editor.text.toString() })
            onMain { editor.append("散歩"); editor.snapshot() }
            onMain { desk.rename("新-" + names[0], names[0]) }
            until("the new name") { onMain { !desk.busy && desk.note.path == "新-" + names[0] } }
            open(names[1], "# 朝\n")
            File(files, "新-" + names[0]).writeText("# ほかの内容\n")
            open("新-" + names[0], "# ほかの内容\n")
            onMain { editor.onTextContextMenuItem(android.R.id.undo) }
            assertEquals("# ほかの内容\n", onMain { editor.text.toString() })
            for (name in listOf("新-" + names[0], names[1])) {
                onMain { desk.trash(name) }
                until("the deletion of $name") { onMain { !desk.busy && name !in desk.tabs } }
            }
        }
    }

    @Test fun theReadingViewBesideTheSourceFollowsItAndTicksItsTasks() {
        val path = "並べて-" + UUID.randomUUID() + ".md"
        ActivityScenario.launch(MainActivity::class.java).use { scenario ->
            lateinit var desk: Desk
            lateinit var root: ViewGroup
            lateinit var reader: NativeEditor
            scenario.onActivity {
                root = it.findViewById(android.R.id.content)
                desk = ViewModelProvider(it)[Desk::class.java]
            }
            until("the first note") { onMain { desk.ready && !desk.busy } }
            val file = File(instrumentation.targetContext.filesDir, "vaults/" + onMain { desk.vaultName } + "/" + path)
            file.writeText("# 朝\n- [ ] 牛乳\n")
            onMain { desk.go(path) }
            val editor = onMain { root.descendants.filterIsInstance<NativeEditor>().first() }
            until("the note") { onMain { !desk.busy && editor.isEnabled && editor.text.toString() == "# 朝\n- [ ] 牛乳\n" } }
            // A phone has no room for both. The view itself works without it.
            scenario.onActivity { reader = NativeEditor(it, desk, editor) }
            fun mirrored() = onMain {
                reader.update(-0x1000000, -0xffff01, Typeface.DEFAULT, Typeface.MONOSPACE)
                desk.annotationsReady && reader.text.toString() == editor.text.toString()
            }
            until("the reading view") { mirrored() }
            assertTrue(onMain { !desk.dirty && reader.keyListener == null })
            onMain { editor.append("- [ ] 卵\n") }
            until("the new line") { mirrored() && onMain { "卵" in reader.text } }
            onMain {
                reader.setSelection(reader.text.indexOf("卵"))
                assertTrue(reader.activate())
                assertEquals("# 朝\n- [ ] 牛乳\n- [x] 卵\n", editor.text.toString())
            }
            until("the saved task") { file.readText() == "# 朝\n- [ ] 牛乳\n- [x] 卵\n" }
            onMain { desk.trash() }
            until("the deletion") { onMain { !desk.busy && path !in desk.tabs } }
        }
    }

    @Test fun theReadingViewTicksTasksAndStaysWhileLinksAreFollowed() {
        val first = "閲覧-" + UUID.randomUUID()
        val second = "$first-2"
        ActivityScenario.launch(MainActivity::class.java).use { scenario ->
            lateinit var desk: Desk
            lateinit var root: ViewGroup
            scenario.onActivity {
                root = it.findViewById(android.R.id.content)
                desk = ViewModelProvider(it)[Desk::class.java]
            }
            until("the first note") { onMain { desk.ready && !desk.busy } }
            val files = File(instrumentation.targetContext.filesDir, "vaults/" + onMain { desk.vaultName })
            File(files, "$first.md").writeText("- [ ] 共有\n\n[[$second]]\n")
            File(files, "$second.md").writeText("着いた\n")
            Bridge(instrumentation.targetContext, onMain { desk.vaultName }).run("index")
            onMain { desk.go("$first.md") }
            val editor = onMain { root.descendants.filterIsInstance<NativeEditor>().first() }
            onMain { desk.mode = Mode.READ }
            until("the reading view") { onMain { !desk.busy && editor.isEnabled && desk.note.path == "$first.md" &&
                desk.annotationsReady && desk.structure.links.isNotEmpty() && !editor.isCursorVisible } }
            onMain { editor.setSelection(0) }
            until("the ticked task") { onMain { "[x]" in editor.text || editor.activate() } && onMain { "[x]" in editor.text } }
            until("the saved task") { File(files, "$first.md").readText() == "- [x] 共有\n\n[[$second]]\n" }
            until("the link") { onMain {
                editor.setSelection(editor.text.indexOf("[[") + 3)
                desk.annotationsReady && editor.activate()
            } }
            until("the other note") { onMain { !desk.busy && desk.note.path == "$second.md" } }
            assertEquals(Mode.READ, onMain { desk.mode })
            onMain { desk.go() }
            until("a blank note") { onMain { !desk.busy && desk.note.version.isEmpty() } }
            assertEquals(Mode.LIVE, onMain { desk.mode })
            onMain { desk.back() }
            until("the way back") { onMain { !desk.busy && desk.note.path == "$second.md" } }
            assertEquals(Mode.READ, onMain { desk.mode })
            onMain { desk.trash("$first.md") }
            until("the first deletion") { onMain { !desk.busy && "$first.md" !in desk.tabs } }
            onMain { desk.trash("$second.md") }
            until("the second deletion") { onMain { !desk.busy && "$second.md" !in desk.tabs } }
        }
    }

    /** Opens a note that this test wrote and gives its editor. */
    private fun withNote(text: String, work: (Desk, NativeEditor, File) -> Unit) = ActivityScenario.launch(MainActivity::class.java).use { scenario ->
        lateinit var desk: Desk
        lateinit var root: ViewGroup
        scenario.onActivity {
            root = it.findViewById(android.R.id.content)
            desk = ViewModelProvider(it)[Desk::class.java]
        }
        until("the first note") { onMain { desk.ready && !desk.busy && !desk.indexing && root.descendants.any { it is NativeEditor } } }
        val path = "試験-" + UUID.randomUUID() + ".md"
        val file = File(instrumentation.targetContext.filesDir, "vaults/" + onMain { desk.vaultName } + "/" + path)
        file.writeText(text)
        onMain { desk.go(path) }
        val editor = onMain { root.descendants.filterIsInstance<NativeEditor>().first() }
        until("the note") { onMain { !desk.busy && editor.isEnabled && desk.annotationsReady && editor.text.toString() == text } }
        work(desk, editor, file)
        onMain { desk.trash(path) }
        until("the deletion") { onMain { !desk.busy && path !in desk.tabs } }
    }

    @Test fun aJumpLandsNearTheTopAndTheViewsKeepThePlace() {
        val text = (1..120).joinToString("\n") { if (it % 6 == 0) "# 見出し $it" else "本文 $it の **太字** と `記号`" }
        withNote(text) { desk, editor, _ ->
            val mode = onMain { desk.mode }
            val place = text.indexOf("# 見出し 90")
            fun near() = onMain {
                val lines = editor.layout
                val page = editor.height - editor.totalPaddingTop - editor.totalPaddingBottom
                lines != null && page > 0 && lines.getLineTop(lines.getLineForOffset(place)) - editor.scrollY in 0..page / 4
            }
            try {
                onMain { desk.mode = Mode.LIVE; desk.jump(place) }
                until("the heading", 10, ::near)
                Thread.sleep(1500)
                assertTrue("It stays there", near())
                for (next in listOf(Mode.READ, Mode.RAW, Mode.LIVE)) {
                    onMain { desk.mode = next }
                    Thread.sleep(1500)
                    assertTrue("The same place in $next", near())
                }
                val path = onMain { desk.note.path }
                onMain { desk.go() }
                until("a blank note") { onMain { !desk.busy && desk.note.version.isEmpty() } }
                onMain { desk.go(path) }
                until("the note again") { onMain { !desk.busy && desk.note.path == path } }
                until("its place", 10, ::near)
                Thread.sleep(1500)
                assertTrue("The same place in the tab", near())
            } finally { onMain { desk.mode = mode } }
        }
    }

    /** A finger comes down at the first of these heights, is at the next ones 10 ms apart, and leaves. */
    private fun NativeEditor.finger(across: Float, heights: List<Float>) {
        val down = SystemClock.uptimeMillis()
        fun send(action: Int, step: Int) {
            val touch = MotionEvent.obtain(down, down + 10L * step, action, across, heights[step.coerceAtMost(heights.lastIndex)], 0)
            dispatchTouchEvent(touch)
            touch.recycle()
        }
        send(MotionEvent.ACTION_DOWN, 0)
        for (step in 1..heights.lastIndex) send(MotionEvent.ACTION_MOVE, step)
        send(MotionEvent.ACTION_UP, heights.size)
    }

    @Test fun aTapOpensALinkUntilTheCaretIsInIt() {
        val target = "行き先-" + UUID.randomUUID()
        val text = "前の行\n\n[[$target|行き先]] の後\n\n終わり\n"
        withNote(text) { desk, editor, file ->
            val mode = onMain { desk.mode }
            val first = onMain { desk.note.path }
            val other = File(file.parentFile, "$target.md")
            val link = text.indexOf("[[")
            val word = text.indexOf("行き先]]")
            fun tap() {
                val lines = editor.layout
                val line = lines.getLineForOffset(word)
                editor.finger(editor.totalPaddingLeft + lines.getPrimaryHorizontal(word + 1) + 2,
                    listOf(editor.totalPaddingTop - editor.scrollY + (lines.getLineTop(line) + lines.getLineBottom(line)) / 2f))
            }
            fun signs(shown: Boolean) = until("the signs", 10) {
                onMain { editor.isEnabled && desk.annotationsReady && editor.text.getSpans(link, link + 1, HiddenSpan::class.java).isEmpty() == shown }
            }
            try {
                other.writeText("着いた\n")
                onMain { desk.refreshLibrary(); desk.mode = Mode.LIVE; editor.requestFocus(); editor.setSelection(text.indexOf("終")) }
                until("the list") { onMain { !desk.indexing && "$target.md" in desk.notePaths } }
                signs(shown = false)
                Thread.sleep(1000)
                val caret = onMain { tap(); editor.selectionStart }
                assertEquals("The caret stays", text.indexOf("終"), caret)
                until("the other note") { onMain { !desk.busy && desk.note.path == "$target.md" && first !in desk.tabs } }
                onMain { desk.back() }
                until("the way back") { onMain { !desk.busy && desk.note.path == first && editor.text.toString() == text } }
                signs(shown = false)
                Thread.sleep(1000)
                // The time between the two is that of a finger.
                onMain { tap(); Thread.sleep(80); tap() }
                Thread.sleep(1000)
                assertEquals("Two taps open nothing", first, onMain { desk.note.path })
                assertTrue(onMain { editor.selectionStart >= link && editor.selectionEnd <= text.indexOf(" の後") })
                onMain { editor.setSelection(word + 1) }
                signs(shown = true)
                Thread.sleep(1000)
                onMain { tap() }
                Thread.sleep(1000)
                assertEquals("A tap into the open source places the caret", first, onMain { desk.note.path })
            } finally {
                other.delete()
                onMain { desk.mode = mode; desk.refreshLibrary() }
            }
        }
    }

    @Test fun aFlickCarriesThePageOnUntilAFingerStopsIt() {
        val text = (1..600).joinToString("\n") { "行 $it" }
        withNote(text) { desk, editor, _ ->
            val mode = onMain { desk.mode }
            try {
                for (next in listOf(Mode.LIVE, Mode.READ)) {
                    onMain { desk.mode = next; desk.jump(0) }
                    // Until then the editor holds the place that it jumped to.
                    Thread.sleep(1500)
                    val (width, height) = onMain { editor.width to editor.height }
                    val way = List(11) { height * (.7f - .03f * it) }
                    val start = onMain { editor.scrollY }
                    val dragged = onMain { editor.finger(width / 2f, way + List(20) { way.last() }); editor.scrollY }
                    assertTrue("The page follows the finger in $next", dragged > start)
                    Thread.sleep(500)
                    assertEquals("A finger that rests before it leaves throws nothing in $next", dragged, onMain { editor.scrollY })
                    val left = onMain { editor.finger(width / 2f, way); editor.scrollY }
                    until("a page that goes further than the finger in $next", 5) { onMain { editor.scrollY > left + height / 3 } }
                    val stopped = onMain { editor.finger(width / 2f, listOf(height / 2f, height / 2f)); editor.scrollY }
                    Thread.sleep(500)
                    assertEquals("A finger stops it in $next", stopped, onMain { editor.scrollY })
                    onMain { editor.finger(width / 2f, way); desk.jump(0) }
                    Thread.sleep(1500)
                    assertTrue("A jump ends it in $next", onMain { editor.scrollY < height / 3 })
                }
                assertEquals(text, onMain { editor.text.toString() })
                assertFalse(onMain { desk.dirty })
            } finally { onMain { desk.mode = mode } }
        }
    }

    @Test fun theSourceAndTheReadingViewBesideItLeadEachOther() {
        val text = (1..200).joinToString("\n") { if (it % 9 == 0) "## 見出し $it" else "本文 $it の **太字**" }
        withNote(text) { desk, editor, _ ->
            lateinit var reader: NativeEditor
            // A phone has no room for both, so the second view only gets a size.
            onMain {
                reader = NativeEditor(editor.context, desk, editor)
                reader.layoutParams = ViewGroup.LayoutParams(editor.width, editor.height)
            }
            fun size() {
                reader.measure(View.MeasureSpec.makeMeasureSpec(editor.width, View.MeasureSpec.EXACTLY),
                    View.MeasureSpec.makeMeasureSpec(editor.height, View.MeasureSpec.EXACTLY))
                reader.layout(0, 0, editor.width, editor.height)
            }
            fun update() {
                size()
                reader.update(-0x1000000, -0xffff01, Typeface.DEFAULT, Typeface.MONOSPACE)
            }
            try {
                until("the reading view") { onMain { update(); reader.text.toString() == text && reader.layout != null } }
                onMain {
                    size()
                    editor.reader = reader
                }
                fun NativeEditor.top() = layout.getLineForVertical(scrollY)
                // Until then the editor holds the place where the note was opened.
                Thread.sleep(1500)
                onMain {
                    editor.scrollTo(0, editor.layout.getLineTop(60))
                    assertEquals("The source leads", reader.layout.getLineForOffset(editor.layout.getLineStart(60)), reader.top())
                    val before = editor.scrollY
                    val finger = MotionEvent.PointerProperties().apply { id = 0; toolType = MotionEvent.TOOL_TYPE_MOUSE }
                    val place = MotionEvent.PointerCoords().apply { x = 50f; y = 50f; setAxisValue(MotionEvent.AXIS_VSCROLL, -9f) }
                    val now = SystemClock.uptimeMillis()
                    val wheel = MotionEvent.obtain(now, now, MotionEvent.ACTION_SCROLL, 1, arrayOf(finger), arrayOf(place), 0, 0, 1f, 1f, 0, 0,
                        InputDevice.SOURCE_MOUSE, 0)
                    reader.onGenericMotionEvent(wheel)
                    wheel.recycle()
                    assertTrue("The reading view scrolled", reader.top() > reader.layout.getLineForOffset(editor.layout.getLineStart(60)))
                    assertTrue("The source went along", editor.scrollY > before)
                    assertEquals("The reading view leads", editor.layout.getLineForOffset(reader.layout.getLineStart(reader.top())), editor.top())
                }
            } finally { onMain { editor.reader = null } }
        }
    }

    @Test fun markedWordsAndPropertiesHaveTheirLooks() {
        val text = "---\ntitle: 朝\n---\n\n文 ==印== だ\n\n終わり\n"
        withNote(text) { desk, editor, _ ->
            val mode = onMain { desk.mode }
            fun <T : Any> drawn(at: Int, kind: Class<T>) = onMain { editor.text.getSpans(at, at + 1, kind).isNotEmpty() }
            try {
                for (view in listOf(Mode.LIVE, Mode.READ)) {
                    onMain { desk.mode = view; editor.setSelection(text.indexOf("終")) }
                    until("the marked word in $view", 10) { drawn(text.indexOf("印"), MarkSpan::class.java) }
                    assertTrue("Its signs are gone", drawn(text.indexOf("=="), HiddenSpan::class.java))
                    assertFalse("No block of code", drawn(5, BlockSpan::class.java))
                    assertTrue("A line below the properties", drawn(text.indexOf("---\n\n"), RuleSpan::class.java))
                }
                onMain { desk.mode = Mode.RAW }
                until("the source", 10) { !drawn(text.indexOf("印"), MarkSpan::class.java) }
                assertEquals(text, onMain { editor.text.toString() })
            } finally { onMain { desk.mode = mode } }
        }
    }

    @Test fun aHeadingLooksLikeOneWhileItIsWritten() {
        withNote("前\n") { desk, editor, _ ->
            val mode = onMain { desk.mode }
            fun large(at: Int) = onMain { editor.text.getSpans(at, at + 1, android.text.style.RelativeSizeSpan::class.java).isNotEmpty() }
            try {
                onMain { desk.mode = Mode.LIVE; editor.append("# 題") }
                until("its look", 10) { large(4) }
                onMain {
                    editor.append("名")
                    assertTrue("The next letter has it at once", editor.text.getSpans(5, 6, android.text.style.RelativeSizeSpan::class.java).isNotEmpty())
                    editor.append("\n次")
                }
                until("the line below", 10) { onMain { desk.annotationsReady } && !large(7) }
                assertTrue(large(5))
                until("the saved note", 20) { onMain { !desk.dirty } }
            } finally { onMain { desk.mode = mode } }
        }
    }

    @Test fun escapeGoesBackOneStepAndNeverToTheNoteBefore() {
        withNote("# 題\n") { desk, editor, _ ->
            val mode = onMain { desk.mode }
            fun escape() = onMain { editor.rootView.dispatchKeyEvent(KeyEvent(KeyEvent.ACTION_DOWN, KeyEvent.KEYCODE_ESCAPE)) }
            try {
                val path = onMain { desk.note.path }
                onMain { desk.mode = Mode.READ; desk.findOpen = true }
                assertTrue(escape())
                assertFalse("The find bar is closed", onMain { desk.findOpen })
                // The keys go back to the text, and then nothing is left to go back from.
                repeat(3) { assertTrue(escape()) }
                until("the keys in the text", 10) { onMain { editor.hasFocus() } }
                assertEquals(path to Mode.READ, onMain { desk.note.path to desk.mode })
            } finally { onMain { desk.findOpen = false; desk.mode = mode } }
        }
    }

    @Test fun livePreviewShowsOnlyTheMarksOfTheLineWithTheCaret() {
        val text = "# 題\n\n- [ ] 牛乳\n- 卵\n\n終わり\n"
        withNote(text) { desk, editor, _ ->
            val mode = onMain { desk.mode }
            fun <T : Any> drawn(at: Int, kind: Class<T>) = onMain { editor.text.getSpans(at, at + 1, kind).isNotEmpty() }
            fun hidden(at: Int) = drawn(at, HiddenSpan::class.java)
            fun glyph(at: Int) = drawn(at, GlyphSpan::class.java)
            val box = text.indexOf("[ ]")
            val bullet = text.indexOf("- 卵")
            try {
                onMain { desk.mode = Mode.LIVE; editor.setSelection(text.indexOf("終")) }
                until("the drawn marks", 10) { hidden(0) && hidden(box - 2) && glyph(box) && glyph(bullet) }
                onMain { editor.setSelection(text.indexOf("題")) }
                until("the mark of the heading", 10) { !hidden(0) && glyph(box) }
                assertTrue("The heading keeps its look", drawn(text.indexOf("題"), android.text.style.RelativeSizeSpan::class.java))
                onMain { editor.setSelection(text.indexOf("牛") + 1) }
                until("the heading again", 10) { hidden(0) }
                assertTrue("The caret does not touch the box", hidden(box - 2) && glyph(box))
                onMain { editor.setSelection(box + 3) }
                until("the source of the box", 10) { !hidden(box - 2) && !glyph(box) && glyph(bullet) }
                onMain { desk.mode = Mode.RAW }
                until("the source", 10) { !hidden(0) && !glyph(bullet) }
                assertEquals(text, onMain { editor.text.toString() })
                assertFalse(onMain { desk.dirty })
            } finally { onMain { desk.mode = mode } }
        }
        withNote("海&amp;山\n\n終わり\n") { desk, editor, _ ->
            val mode = onMain { desk.mode }
            fun letters() = onMain { editor.text.getSpans(1, 6, LetterSpan::class.java).map { it.letters } }
            try {
                onMain { desk.mode = Mode.LIVE; editor.setSelection(editor.length()) }
                until("the character", 10) { letters() == listOf("&") }
                onMain { editor.setSelection(0) }
                until("its name", 10) { letters().isEmpty() }
            } finally { onMain { desk.mode = mode } }
        }
    }

    @Test fun aTableHasNoGapAndLongCodeStaysOnItsGround() {
        val code = "let a = " + "abc ".repeat(60)
        val text = "---\nkey: 1\n---\n| 場所 | メモ |\n|--|--|\n| 北 | 浜 |\n\n```\n$code\n```\n\n1. ${"あ".repeat(120)}\n\n終わり\n"
        withNote(text) { desk, editor, _ ->
            val mode = onMain { desk.mode }
            fun height(part: String) = onMain { editor.layout?.let { lines ->
                val line = lines.getLineForOffset(text.indexOf(part))
                lines.getLineBottom(line) - lines.getLineTop(line)
            } ?: -1 }
            fun fits(part: String) = onMain { editor.layout?.let { lines ->
                val first = lines.getLineForOffset(text.indexOf(part))
                lines.lineCount > first + 1 && lines.getLineEnd(first) < text.indexOf(part) + part.length &&
                    lines.getLineRight(first) <= lines.width + 1
            } ?: false }
            try {
                for (next in listOf(Mode.READ, Mode.LIVE)) {
                    onMain { desk.mode = next; editor.setSelection(text.indexOf("終")) }
                    until("no gap in the table in $next", 10) { height("|--|") == 0 && height("| 北") > 0 }
                    until("the edges of the code in $next", 10) { height("```\nlet") < height("終") && height("```\n\n") < height("終") }
                    until("no line for the first dashes in $next", 10) { height("---\nkey") == 0 }
                    until("the long line of code in $next", 10) { fits(code) }
                }
                onMain { desk.mode = Mode.READ }
                until("the long item of a list", 10) { fits("あ".repeat(120)) }
            } finally { onMain { desk.mode = mode } }
        }
    }

    @Test fun livePreviewDrawsBlocksUntilTheCaretReachesThem() {
        val picture = "図-" + UUID.randomUUID() + ".png"
        val text = "| 場所 | メモ |\n|--|--|\n| **北** | 浜 |\n\n文 \$x\$ と\n\n![[$picture]]\n\n終わり\n"
        withNote(text) { desk, editor, file ->
            val mode = onMain { desk.mode }
            fun <T : Any> drawn(kind: Class<T>) = onMain { editor.text.getSpans(0, editor.length(), kind).size }
            fun table() = drawn(TableRowSpan::class.java)
            fun formula() = drawn(FormulaSpan::class.java)
            fun picture() = drawn(PictureSpan::class.java)
            fun caret(at: Int) = onMain { editor.setSelection(at) }
            val image = File(file.parentFile, picture)
            try {
                onMain { desk.mode = Mode.LIVE; editor.requestFocus(); editor.setSelection(text.indexOf("終")) }
                until("the table and the formula") { table() == 3 && formula() == 1 }
                assertEquals("A missing picture stays source", 0, picture())
                image.outputStream().use { Bitmap.createBitmap(8, 8, Bitmap.Config.ARGB_8888).compress(Bitmap.CompressFormat.PNG, 100, it) }
                onMain { desk.refreshLibrary() }
                until("the picture") { picture() == 1 }
                caret(text.indexOf("北"))
                until("the source of the table", 10) { table() == 0 && formula() == 1 && picture() == 1 }
                caret(text.indexOf("文"))
                until("the table again", 10) { table() == 3 && formula() == 1 }
                caret(text.indexOf("\$x"))
                until("the source of the formula", 10) { formula() == 0 && table() == 3 }
                onMain { editor.writing = false }
                until("the finished page", 10) { formula() == 1 && table() == 3 && picture() == 1 }
                onMain {
                    val lines = editor.layout
                    val line = lines.getLineForOffset(text.indexOf("| **"))
                    val y = editor.totalPaddingTop - editor.scrollY + (lines.getLineTop(line) + lines.getLineBottom(line)) / 2f
                    val now = SystemClock.uptimeMillis()
                    for (action in listOf(MotionEvent.ACTION_DOWN, MotionEvent.ACTION_UP)) {
                        val touch = MotionEvent.obtain(now, now + 10L * action, action, editor.totalPaddingLeft + 6f, y, 0)
                        editor.dispatchTouchEvent(touch)
                        touch.recycle()
                    }
                }
                assertEquals("The end of the cell", text.indexOf("**北**") + 5, onMain { editor.selectionStart })
                until("the table under the finger", 10) { table() == 0 }
                onMain { desk.mode = Mode.RAW }
                until("the source", 10) { table() + formula() + picture() == 0 }
                assertEquals(text, onMain { editor.text.toString() })
                assertFalse(onMain { desk.dirty })
            } finally {
                image.delete()
                onMain { desk.mode = mode; desk.refreshLibrary() }
            }
        }
    }

    @Test fun aTabThatIsLeftLetsGoOfItsPicturesAndShowsThemAgain() {
        val picture = "図-" + UUID.randomUUID() + ".png"
        withNote("朝\n\n![[$picture]]\n") { desk, editor, file ->
            val mode = onMain { desk.mode }
            val path = onMain { desk.note.path }
            val image = File(file.parentFile, picture)
            fun shown() = onMain { editor.text.getSpans(0, editor.length(), PictureSpan::class.java).firstOrNull { it.bitmap != null } }
            try {
                image.outputStream().use { Bitmap.createBitmap(8, 8, Bitmap.Config.ARGB_8888).compress(Bitmap.CompressFormat.PNG, 100, it) }
                onMain { desk.refreshLibrary() }
                for (next in listOf(Mode.LIVE, Mode.READ)) {
                    onMain { desk.mode = next }
                    until("the picture in $next") { shown() != null }
                    Thread.sleep(500)
                    val span = shown()!!
                    onMain { desk.go() }
                    until("a blank note") { onMain { !desk.busy && desk.note.version.isEmpty() && editor.length() == 0 } }
                    assertEquals("The tab keeps the picture of $next", null, onMain { span.bitmap })
                    onMain { desk.go(path) }
                    until("the note again") { onMain { !desk.busy && desk.note.path == path } }
                    until("the picture again in $next") { shown() != null }
                }
            } finally {
                image.delete()
                onMain { desk.mode = mode; desk.refreshLibrary() }
            }
        }
    }

    @Test fun aTapOpensTheOneOfTwoPicturesOnALineThatItTouches() {
        val names = List(2) { "図-" + UUID.randomUUID() + ".png" }
        withNote(names.joinToString(" ", postfix = "\n") { "![[$it|40]]" }) { desk, editor, file ->
            val mode = onMain { desk.mode }
            val files = names.map { File(file.parentFile, it) }
            fun pictures() = editor.text.getSpans(0, editor.length(), PictureSpan::class.java).sortedBy { editor.text.getSpanStart(it) }
            try {
                for (next in files) next.outputStream().use { Bitmap.createBitmap(40, 40, Bitmap.Config.ARGB_8888).compress(Bitmap.CompressFormat.PNG, 100, it) }
                onMain { desk.refreshLibrary(); desk.mode = Mode.READ }
                until("both pictures") { onMain { pictures().count { it.bitmap != null } == 2 } }
                // Until then the editor holds its place.
                Thread.sleep(1000)
                for (which in listOf(1, 0)) {
                    onMain {
                        val lines = editor.layout
                        val start = editor.text.getSpanStart(pictures()[which])
                        assertEquals("They share a line", 0, lines.getLineForOffset(start))
                        val y = editor.totalPaddingTop - editor.scrollY + lines.getLineBottom(0) / 2f
                        editor.finger(editor.totalPaddingLeft + lines.getPrimaryHorizontal(start) + 8f, listOf(y))
                    }
                    until("the picture") { onMain { !desk.busy && desk.panel == Panel.ATTACHMENT } }
                    assertEquals(names[which], onMain { desk.attachment?.file?.name })
                    onMain { desk.closePanel() }
                    until("the note") { onMain { desk.panel == Panel.CLOSED && editor.isEnabled } }
                }
            } finally {
                files.forEach { it.delete() }
                onMain { desk.mode = mode; desk.refreshLibrary() }
            }
        }
    }

    @Test fun theReadingViewLoadsPicturesAndNotesAsTheyComeNear() {
        val id = UUID.randomUUID().toString()
        val text = (1..30).joinToString("\n\n") { "$it\n\n![[図-$id-$it.png|200]]\n\n![[旅-$id-$it]]" } + "\n"
        withNote(text) { desk, editor, file ->
            val mode = onMain { desk.mode }
            val files = (1..30).flatMap { listOf(File(file.parentFile, "図-$id-$it.png"), File(file.parentFile, "旅-$id-$it.md")) }
            fun pictures() = editor.text.getSpans(0, editor.length(), PictureSpan::class.java).toList()
            fun notes() = editor.text.getSpans(0, editor.length(), NoteEmbedSpan::class.java).toList()
            try {
                for (next in files) if (next.name.endsWith(".md")) next.writeText("# 題\n一\n二\n")
                    else next.outputStream().use { Bitmap.createBitmap(40, 40, Bitmap.Config.ARGB_8888).compress(Bitmap.CompressFormat.PNG, 100, it) }
                onMain { desk.refreshLibrary(); editor.setSelection(0); desk.mode = Mode.READ }
                until("the first ones") { onMain { pictures().isNotEmpty() && notes().isNotEmpty() } }
                Thread.sleep(1000)
                assertTrue("The others wait", onMain { pictures().size < 30 && notes().size < 30 })
                until("the last ones") {
                    onMain { editor.scrollTo(0, (editor.layout.height - editor.height / 2).coerceAtLeast(0)) }
                    Thread.sleep(300)
                    onMain { pictures().any { it.link.target.contains("$id-30") && it.bitmap != null } && notes().any { it.note.link.target.endsWith("$id-30") } }
                }
                // On the way there, each one came near.
                until("all of them", 60) {
                    onMain { editor.scrollTo(0, (editor.scrollY - editor.height / 2).coerceAtLeast(0)) }
                    Thread.sleep(300)
                    onMain { pictures().size == 30 && notes().size == 30 }
                }
                until("the memory of those far away", 10) { onMain { pictures().count { it.bitmap != null } < 30 } }
                assertEquals(text, onMain { editor.text.toString() })
                assertFalse(onMain { desk.dirty })
            } finally {
                files.forEach { it.delete() }
                onMain { desk.mode = mode; desk.refreshLibrary() }
            }
        }
    }

    @Test fun manyLargePicturesNearbyStayWithinTheirMemory() {
        val id = UUID.randomUUID().toString()
        val text = (1..30).joinToString(" ") { "![[図-$id-$it.png|40]]" } + "\n"
        withNote(text) { desk, editor, file ->
            val mode = onMain { desk.mode }
            val files = (1..30).map { File(file.parentFile, "図-$id-$it.png") }
            fun pictures() = editor.text.getSpans(0, editor.length(), PictureSpan::class.java).toList()
            try {
                val large = Bitmap.createBitmap(1024, 1024, Bitmap.Config.ARGB_8888)
                files.first().outputStream().use { large.compress(Bitmap.CompressFormat.PNG, 100, it) }
                files.drop(1).forEach { files.first().copyTo(it) }
                onMain { desk.refreshLibrary(); desk.mode = Mode.READ }
                var most = 0L
                until("a place for every picture") {
                    val (count, bytes) = onMain { pictures().size to pictures().mapNotNull { it.bitmap }.sumOf { it.allocationByteCount.toLong() } }
                    most = maxOf(most, bytes)
                    count == 30
                }
                until("the pictures that fit") { onMain { pictures().count { it.bitmap != null } >= 3 } }
                Thread.sleep(1000)
                val drawn = onMain { pictures().mapNotNull { it.bitmap } }
                most = maxOf(most, drawn.sumOf { it.allocationByteCount.toLong() })
                assertTrue("$most bytes", most <= PICTURE_MEMORY)
                assertTrue("Some are there", drawn.size >= 3)
            } finally {
                files.forEach { it.delete() }
                onMain { desk.mode = mode; desk.refreshLibrary() }
            }
        }
    }

    @Test fun aFormulaInACellIsDrawnInBothViews() {
        val text = "| 場所 |\n|--|\n| 浜 |\n| \$\\begin{matrix}1\\\\2\\\\3\\\\4\\end{matrix}\$ と |\n\n終わり\n"
        withNote(text) { desk, editor, _ ->
            val mode = onMain { desk.mode }
            fun heights() = onMain {
                editor.text.getSpans(0, editor.length(), TableRowSpan::class.java).filter { it.row != null }.sortedBy { it.row }.map {
                    val lines = android.graphics.Paint.FontMetricsInt()
                    it.getSize(editor.paint, editor.text, editor.text.getSpanStart(it), editor.text.getSpanEnd(it), lines)
                    lines.descent - lines.ascent
                }
            }
            try {
                for (view in listOf(Mode.LIVE, Mode.READ)) {
                    onMain { desk.mode = view; desk.formulas.clear(); editor.setSelection(editor.length()) }
                    until("the picture in the cell: $view") { heights().let { it.size == 3 && it[2] > it[1] * 3 / 2 } }
                    assertEquals(text, onMain { editor.text.toString() })
                }
            } finally { onMain { desk.mode = mode } }
        }
    }

    @Test fun theFormulasOfAnEmbeddedNoteAreDrawnInBothViews() {
        val name = "式-" + UUID.randomUUID()
        val text = "前\n\n![[$name]]\n\n終わり\n"
        withNote(text) { desk, editor, file ->
            val mode = onMain { desk.mode }
            val other = File(file.parentFile, "$name.md")
            fun card() = onMain { editor.text.getSpans(0, editor.length(), NoteEmbedSpan::class.java).singleOrNull() }
            fun height(card: NoteEmbedSpan) = onMain {
                val lines = android.graphics.Paint.FontMetricsInt()
                card.getSize(editor.paint, editor.text, 0, 0, lines)
                lines.descent - lines.ascent
            }
            try {
                other.writeText("# 題 \$x\$\n> \$\$\n> \\begin{matrix}1\\\\2\\\\3\\\\4\\\\5\\\\6\\end{matrix}\n> \$\$\n\n終 \$\\nope\$\n")
                onMain { desk.refreshLibrary() }
                for (view in listOf(Mode.LIVE, Mode.READ)) {
                    onMain { desk.mode = view; desk.formulas.clear(); editor.setSelection(editor.length()) }
                    until("the pictures in the card: $view") { card()?.look?.math?.map { it != null } == listOf(true, true, false) }
                    val drawn = card()!!
                    val source = onMain { NoteEmbedSpan(drawn.note, drawn.look.copy(math = listOf(null, null, null)), android.text.TextPaint(editor.paint),
                        0, 0, android.graphics.Typeface.MONOSPACE, editor.lineSpacingMultiplier) }
                    assertTrue("The rows of the matrix take room: $view", height(drawn) > height(source))
                    assertEquals(text, onMain { editor.text.toString() })
                }
            } finally {
                other.delete()
                onMain { desk.mode = mode; desk.refreshLibrary() }
            }
        }
    }

    @Test fun aCalloutFoldsWithoutAChangeToTheNoteAndCommentsAreNotRead() {
        val text = "前\n\n> [!tip]-\n> 中身\n>\n> 次\n\n%%\n私用\n%%\n\n終わり\n"
        withNote(text) { desk, editor, _ ->
            val mode = onMain { desk.mode }
            fun height(part: String) = onMain { editor.layout?.let { lines ->
                val line = lines.getLineForOffset(text.indexOf(part))
                lines.getLineBottom(line) - lines.getLineTop(line)
            } ?: -1 }
            try {
                onMain { desk.mode = Mode.READ }
                until("the folded lines", 10) { height("> 中身") == 0 && height(">\n") == 0 && height("私用") == 0 && height("終") > 0 }
                assertTrue(onMain { editor.text.getSpans(0, text.length, CapitalSpan::class.java).size == 1 })
                onMain { editor.setSelection(text.indexOf("[!tip]")); assertTrue(editor.activate()) }
                until("the open lines", 10) { height("> 中身") > 0 && height(">\n") > 0 }
                onMain { assertTrue(editor.activate()) }
                until("the folded lines again", 10) { height("> 中身") == 0 }
                onMain { desk.mode = Mode.LIVE; editor.requestFocus(); editor.setSelection(text.indexOf("終")) }
                until("the comment", 10) { height("私用") > 0 && height("> 中身") == 0 }
                onMain { editor.setSelection(text.indexOf("次")) }
                until("the callout around the caret", 10) { height("> 中身") > 0 }
                onMain { editor.setSelection(text.indexOf("終")) }
                until("the callout without it", 10) { height("> 中身") == 0 }
                onMain { desk.findOpen = true }
                until("everything that can be found", 10) { height("> 中身") > 0 }
                assertEquals(text, onMain { editor.text.toString() })
                assertFalse(onMain { desk.dirty })
            } finally { onMain { desk.findOpen = false; desk.mode = mode } }
        }
    }

    @Test fun theReadingViewCanBeCopiedAndMovesWithTheKeys() {
        val text = "# 題\n\n**太字**&amp;の文。[[先]]\n\n" + (1..200).joinToString("\n\n") { "段落 $it" } + "\n"
        withNote(text) { desk, editor, _ ->
            val mode = onMain { desk.mode }
            fun press(key: Int) = onMain { editor.dispatchKeyEvent(KeyEvent(KeyEvent.ACTION_DOWN, key)) }
            try {
                onMain { desk.mode = Mode.READ; editor.requestFocus() }
                until("the hidden marks", 10) { onMain { editor.text.getSpans(0, 1, HiddenSpan::class.java).isNotEmpty() } }
                val at = text.indexOf("**")
                onMain {
                    editor.setSelection(at, text.indexOf("文。") + 2)
                    assertTrue(editor.onTextContextMenuItem(android.R.id.copy))
                    val copied = editor.context.getSystemService(android.content.ClipboardManager::class.java).primaryClip
                    assertEquals("太字&の文。", copied?.getItemAt(0)?.text.toString())
                }
                assertTrue(press(KeyEvent.KEYCODE_PAGE_DOWN))
                until("the next page", 10) { onMain { editor.scrollY > 0 } }
                assertTrue(press(KeyEvent.KEYCODE_MOVE_HOME))
                until("the start", 10) { onMain { editor.scrollY == 0 } }
                // Nothing that is typed, pasted or cut reaches the note.
                onMain {
                    editor.dispatchKeyEvent(KeyEvent(KeyEvent.ACTION_DOWN, KeyEvent.KEYCODE_A))
                    editor.onTextContextMenuItem(android.R.id.paste)
                    editor.onTextContextMenuItem(android.R.id.pasteAsPlainText)
                    editor.setSelection(at, at + 4)
                    editor.onTextContextMenuItem(android.R.id.cut)
                }
                assertEquals(text, onMain { editor.text.toString() })
                assertFalse(onMain { desk.dirty })
            } finally { onMain { desk.mode = mode } }
        }
    }

    @Test fun aNoteFromAListOpensInTheTabOfTheOpenOneAndThePinnedOneStays() {
        withNote("一\n") { desk, editor, file ->
            val first = onMain { desk.note.path }
            val others = List(2) { "$it-$first" }
            others.forEach { File(file.parentFile, it).writeText("ほか\n") }
            fun step(what: String, run: () -> Unit) {
                onMain(run)
                until(what) { onMain { !desk.busy && editor.isEnabled && editor.text.toString() == desk.source } }
                assertEquals("", onMain { desk.problem })
            }
            val tabs = onMain { desk.tabs.toList() }
            fun changed(to: String) = tabs.map { if (it == first) to else it }
            // What was just written is saved before the tab changes its note.
            step("the other note") { editor.append("書いた"); desk.visit(others[0]) }
            assertEquals(others[0], onMain { desk.note.path })
            assertEquals(changed(others[0]), onMain { desk.tabs.toList() })
            assertEquals("一\n書いた", file.readText())
            step("the way back") { desk.back() }
            assertEquals(first, onMain { desk.note.path })
            assertEquals(tabs, onMain { desk.tabs.toList() })
            step("the step before") { editor.onTextContextMenuItem(android.R.id.undo); editor.snapshot() }
            assertEquals("The way back keeps the steps to undo", "一\n", onMain { editor.text.toString() })
            step("the way forward") { desk.forward() }
            assertEquals(changed(others[0]), onMain { desk.tabs.toList() })
            step("a new tab") { desk.visit(others[1], newTab = true) }
            assertEquals(changed(others[0]) + others[1], onMain { desk.tabs.toList() })
            step("the tab that has the note") { desk.visit(others[0]) }
            assertEquals(changed(others[0]) + others[1], onMain { desk.tabs.toList() })
            onMain { desk.pinTab(others[0]) }
            step("another note") { desk.visit(first) }
            assertTrue(onMain { desk.note.path == first && others[0] in desk.pinned && desk.tabs.containsAll(others + first) })
            // A new note stands beside the others, and a note from a list takes its place.
            step("a new note") { desk.go() }
            step("the note") { desk.visit(first) }
            assertEquals(tabs.size + 2, onMain { desk.tabCount })
            for (path in others) step("the deletion") { desk.trash(path) }
        }
    }

    @Test fun theIndexIsReadForWhoeverAsksWhileTheListIsOnItsWay() {
        val name = "途中-" + UUID.randomUUID()
        started { desk ->
            val vault = onMain { desk.vaultName }
            val file = File(instrumentation.targetContext.filesDir, "vaults/$vault/$name.md")
            file.writeText("本文\n")
            try {
                onMain { desk.refreshLibrary(index = false); desk.refreshLibrary() }
                until("the index") { onMain { !desk.indexing } }
                assertTrue(onMain { "$name.md" in desk.notePaths })
                assertEquals(listOf("$name.md"), Bridge(instrumentation.targetContext, vault).list("resolve", "target" to name).strings())
            } finally {
                file.delete()
                indexed(desk)
            }
        }
    }

    @Test fun aSearchGivesWayToTheNoteAndComesBackWithIt() {
        val word = "合言葉" + UUID.randomUUID().toString().take(8)
        withNote("前の本文\n") { desk, _, file ->
            val folder = onMain { desk.note.path.substringBeforeLast('/', "") }
            val other = File(file.parentFile, "$word.md")
            other.writeText("本文\n")
            val path = childPath(folder, other.name)
            val first = onMain { desk.note.path }
            try {
                onMain { desk.refreshLibrary() }
                until("the index") { onMain { !desk.indexing && path in desk.notePaths } }
                onMain { desk.showNotes(search = false, term = word) }
                until("the result") { onMain { desk.found.first == word && desk.hits.any { it.path == path } } }
                onMain {
                    desk.search(word + "無")
                    assertTrue("The rows stay until the next answer", desk.hits.any { it.path == path })
                }
                until("the empty answer") { onMain { desk.found.first == word + "無" && desk.hits.isEmpty() } }
                onMain { desk.search(word) }
                until("the result again") { onMain { desk.found.first == word && !desk.searchLoading } }
                val sheet = onMain { desk.panel == Panel.NOTES }
                onMain { desk.go(path, SearchPosition(word, desk.found.second, 0, 0, sheet, path)) }
                until("the note") { onMain { !desk.busy && desk.note.path == path } }
                assertEquals("", onMain { desk.query })
                onMain { desk.back() }
                until("the search") { onMain { !desk.busy && desk.note.path == first && desk.query == word && desk.hits.any { it.path == path } } }
                assertEquals(sheet, onMain { desk.panel == Panel.NOTES })
            } finally {
                onMain { desk.search(""); desk.closePanel() }
                other.delete()
            }
        }
    }

    @Test fun aStepBackLeavesAPageForTheSheetThatLedToIt() {
        started { desk ->
            onMain {
                desk.panel = Panel.SETTINGS
                desk.panel = Panel.ABOUT
                desk.panel = Panel.LICENCES
            }
            for (panel in listOf(Panel.ABOUT, Panel.SETTINGS, Panel.CLOSED)) {
                instrumentation.waitForIdleSync()
                Thread.sleep(500)
                instrumentation.sendKeyDownUpSync(KeyEvent.KEYCODE_BACK)
                until(panel.name, 10) { onMain { desk.panel == panel } }
            }
        }
    }

    @Test fun linesThatChangedElsewhereAreJoinedWithTheTextThatIsBeingWritten() {
        withNote("一\n二\n三\n四\n五\n") { desk, editor, file ->
            onMain { desk.recoveries() }
            until("the versions") { onMain { desk.panel == Panel.RECOVERY } }
            file.writeText("零\n一\n二\n三\n四\n五\n")
            onMain { editor.setSelection(editor.length()); editor.append("六"); editor.snapshot() }
            until("both changes") { onMain { !desk.dirty } && file.readText() == "零\n一\n二\n三\n四\n五\n六" }
            until("the text") { onMain { editor.text.toString() == "零\n一\n二\n三\n四\n五\n六" } }
            assertEquals("Still behind the same letter", 13, onMain { editor.selectionStart })
            assertEquals("A sheet stays open", Panel.RECOVERY, onMain { desk.panel })
            assertEquals("", onMain { desk.problem })
            onMain { assertTrue(editor.onTextContextMenuItem(android.R.id.undo)) }
            assertEquals("一\n二\n三\n四\n五\n六", onMain { editor.text.toString() })
            onMain { desk.closePanel(); editor.snapshot() }
            until("the end") { onMain { !desk.dirty } }
        }
    }

    @Test fun replacingEveryMatchLeavesTheCaretAtItsWords() {
        withNote("波\n".repeat(200) + "岸\n" + "波\n".repeat(200)) { desk, editor, _ ->
            onMain { desk.findOpen = true; editor.setSelection(401) }
            val text = onMain { editor.text.toString() }
            val (after, places) = replaceEvery(text, TextQuery("波"), "さざ波", 10_000, listOf(401))!!
            assertTrue(onMain { editor.replaceMatches(desk.revision, after, places[0], places[0], editor.spot()?.copy(line = places[0])) })
            assertEquals("岸", onMain { editor.text.substring(editor.selectionStart - 1, editor.selectionStart) })
            until("the saved note") { onMain { !desk.dirty && desk.annotationsReady } }
            assertTrue("The line with the caret is on the page", onMain {
                editor.layout.let { it.getLineTop(it.getLineForOffset(editor.selectionStart)) - editor.scrollY } in 0..editor.height
            })
            onMain { assertTrue(editor.onTextContextMenuItem(android.R.id.undo)); desk.findOpen = false }
            assertEquals(text, onMain { editor.text.toString() })
            onMain { editor.snapshot() }
            until("the end") { onMain { !desk.dirty } }
        }
    }

    @Test fun aPictureWrittenIntoANoteTakesOneShortPlace() {
        val file = "data:image/png;base64," + "iVBOR/+=".repeat(10_000)
        withNote("前\n![浜]($file)\n後\n") { desk, editor, _ ->
            fun covers() = onMain { editor.text.getSpans(0, editor.length(), AddressSpan::class.java).map {
                editor.text.substring(editor.text.getSpanStart(it), editor.text.getSpanEnd(it))
            } }
            assertEquals(listOf(file), covers())
            for (mode in Mode.entries) {
                onMain { desk.mode = mode }
                until("the other view") { onMain { desk.annotationsReady && editor.layout != null && editor.layout.lineCount < 10 } }
                assertEquals(listOf(file), covers())
            }
            onMain { desk.mode = Mode.RAW; editor.append("$file\n") }
            assertEquals(listOf(file, file), covers())
            onMain { assertTrue(editor.onTextContextMenuItem(android.R.id.undo)); editor.snapshot(); desk.mode = Mode.LIVE }
            until("the end") { onMain { !desk.dirty } }
        }
    }

    @Test fun aNoteAndAViewAppearWithTheirLooks() {
        withNote("# 題\n**本文**\n") { desk, editor, _ ->
            val (path, mode) = onMain { desk.note.path to desk.mode }
            try {
                onMain { desk.mode = Mode.LIVE; desk.go() }
                until("a blank note") { onMain { !desk.busy && desk.note.version.isEmpty() && editor.isEnabled } }
                onMain { desk.go(path) }
                var ready = false
                until("the text") { onMain { (editor.length() > 0).also { ready = desk.annotationsReady } } }
                // Only a device that is busy with something else takes longer than the page waits.
                assertTrue("The looks come with the text", ready || onMain { desk.parseTook } > 50)
                until("the note") { onMain { !desk.busy && editor.isEnabled } }
                onMain { editor.append("次"); editor.snapshot(); desk.toggleReading() }
                until("the other view") { onMain { desk.mode == Mode.READ } }
                onMain { desk.toggleReading(); desk.toggleReading(); desk.toggleReading() }
                until("the view before") { onMain { desk.mode == Mode.LIVE && desk.annotationsReady } }
                until("the saved note") { onMain { !desk.dirty } }
            } finally { onMain { desk.mode = mode } }
        }
    }

    @Test fun aKeyBetweenTwoNotesStaysOutOfTheOneThatOpens() {
        withNote("開いたノート\n") { desk, editor, file ->
            val path = onMain { desk.note.path }
            onMain { desk.go() }
            until("a blank note") { onMain { !desk.busy && desk.note.version.isEmpty() && editor.isEnabled && editor.length() == 0 } }
            val usual = onMain { desk.hand }
            try {
                // The key comes when the other note is open and its text is not on the screen yet.
                onMain { desk.hand = { editor.append("前のノートの文字") }; desk.go(path) }
                until("the note") { onMain { !desk.busy && editor.isEnabled && desk.annotationsReady && desk.note.path == path } }
            } finally { onMain { desk.hand = usual } }
            assertEquals("開いたノート\n", onMain { editor.text.toString() })
            assertEquals("開いたノート\n", onMain { desk.source })
            assertFalse(onMain { desk.dirty })
            assertEquals("開いたノート\n", file.readText())
        }
    }

    @Test fun aChangeFromOutsideKeepsTheCaretAtItsWordsAndTheStepsToUndo() {
        withNote("一\n二番\n") { desk, editor, file ->
            onMain { editor.setSelection(editor.length()); editor.append("三"); editor.snapshot() }
            until("the saved note") { onMain { !desk.dirty } && file.readText() == "一\n二番\n三" }
            onMain { editor.setSelection(4); desk.recoveries() }
            until("the versions") { onMain { desk.panel == Panel.RECOVERY } }
            // Returning to a version takes the same way as a change that sync brings.
            onMain { desk.returnTo(Version(desk.note.path, "零\n一\n二番\n三\n四")) }
            until("the other text") { onMain { !desk.busy && editor.isEnabled && editor.text.toString() == "零\n一\n二番\n三\n四" } }
            assertEquals("Still behind the same word", 6, onMain { editor.selectionStart })
            onMain { assertTrue(editor.onTextContextMenuItem(android.R.id.undo)) }
            assertEquals("一\n二番\n三", onMain { editor.text.toString() })
            onMain { assertTrue(editor.onTextContextMenuItem(android.R.id.undo)) }
            assertEquals("The steps before it are still there", "一\n二番\n", onMain { editor.text.toString() })
            onMain { editor.snapshot() }
            until("the end") { onMain { !desk.dirty } }
        }
    }

    @Test fun aLinkIsMarkedUntilItsNoteExists() {
        val target = "未作成-" + UUID.randomUUID()
        withNote("[[$target]]\n") { desk, _, file ->
            until("the answer") { onMain { target in desk.missing } }
            val other = File(file.parentFile, "$target.md")
            other.writeText("# 本文\n")
            onMain { desk.refreshLibrary() }
            until("the found note") { onMain { target !in desk.missing } }
            other.delete()
            onMain { desk.refreshLibrary() }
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
            // A tab beside it takes its place, or a blank note.
            until("the deletion") { onMain { !desk.busy && desk.note.path != path && path !in desk.tabs } }
        }
        started { desk ->
            assertEquals("", onMain { desk.problem })
            assertTrue(onMain { desk.note.path != path })
            val preview = runBlocking {
                assertTrue(path in desk.missingNotes())
                desk.missingNote(path).first
            }
            assertEquals("# 本文\n", preview.text)
            onMain { desk.restoreMissing(preview) }
            until("restoration") { onMain { !desk.busy && desk.note.path == path } }
            assertEquals(preview, onMain { desk.note })
            assertTrue(path !in runBlocking { desk.missingNotes() })
        }
    }

    @Test fun aNoteThatIsGoneSaysSoAndATabThatComesBackHasItsPlace() {
        val folder = "消失-" + UUID.randomUUID()
        started { desk ->
            val files = File(instrumentation.targetContext.filesDir, "vaults/" + onMain { desk.vaultName })
            File(files, folder).mkdirs()
            val paths = listOf("一", "二", "三").map { "$folder/$it.md" }
            fun open(path: String) {
                onMain { desk.go(path) }
                until("the way to $path") { onMain { !desk.busy } }
            }
            for (path in paths) {
                File(files, path).writeText("---\na: b\n---\n本文\n")
                open(path)
                assertEquals(path, onMain { desk.note.path })
                assertEquals("The caret is below the properties", 13, onMain { desk.cursor })
                // The index knows only the first of these notes, which all have the same text.
                if (path == paths[0]) indexed(desk)
            }
            onMain { desk.closeTab(paths[1]) }
            until("the closed tab") { onMain { !desk.busy && paths[1] !in desk.tabs } }
            onMain { desk.reopenTab() }
            until("the tab again") { onMain { !desk.busy && desk.note.path == paths[1] } }
            assertEquals(paths, onMain { desk.tabs.filter { it.startsWith(folder) } })
            File(files, paths[2]).delete()
            open(paths[2])
            assertEquals(tr("“{0}” was deleted.", "三") to "", onMain { desk.news?.text to desk.problem })
            assertEquals(paths[1], onMain { desk.note.path })
            assertTrue(onMain { paths[2] !in desk.tabs })
            for (path in paths.take(2)) {
                onMain { desk.trash(path) }
                until("the deletion of $path") { onMain { !desk.busy && path !in desk.tabs } }
            }
            File(files, folder).deleteRecursively()
        }
    }

    @Test fun aNoteIsFollowedToItsNewNameAndComesBackWhenItIsDeletedElsewhere() {
        withNote("一\n二番\n") { desk, editor, file ->
            val path = onMain { desk.note.path }
            val other = File(file.parentFile, "別名-" + file.name)
            fun text() = onMain { editor.text.toString() }
            onMain { editor.requestFocus(); editor.setSelection(3); editor.text.insert(3, "つ"); editor.snapshot() }
            until("the saved note") { onMain { !desk.dirty } && file.readText() == "一\n二つ番\n" }
            // Gone for a moment only.
            val kept = file.readBytes()
            assertTrue(file.delete())
            onMain { desk.sync() }
            Thread.sleep(500)
            file.writeBytes(kept)
            Thread.sleep(3000)
            assertEquals(path to null, onMain { desk.note.path to desk.news })
            assertTrue(file.renameTo(other))
            onMain { desk.sync() }
            until("the new name") { onMain { desk.note.path == other.name } }
            assertEquals(tr("“{0}” is now “{1}”.", Entry(path).title, Entry(other.name).title), onMain { desk.news?.text })
            assertEquals("一\n二つ番\n" to 4, text() to onMain { editor.selectionStart })
            assertTrue(onMain { editor.isFocused && other.name in desk.tabs && path !in desk.tabs })
            onMain { assertTrue(editor.onTextContextMenuItem(android.R.id.undo)) }
            assertEquals("The steps to undo are still there", "一\n二番\n", text())
            onMain { editor.snapshot() }
            until("the next save") { onMain { !desk.dirty } && other.readText() == "一\n二番\n" }
            // What is typed before anyone looked goes along as well.
            assertTrue(other.renameTo(file))
            onMain { editor.append("三"); editor.snapshot() }
            until("the text at the new place") { onMain { !desk.dirty && desk.note.path == path } && file.readText() == "一\n二番\n三" }
            assertEquals("", onMain { desk.problem })
            onMain { editor.setSelection(3) }
            assertTrue(file.delete())
            onMain { desk.sync() }
            until("the note beside it") { onMain { desk.note.path != path && !desk.busy } }
            assertTrue("Nobody writes into another note", onMain { !editor.isFocused && path !in desk.tabs })
            onMain { desk.news!!.also { desk.news = null }.run() }
            until("the note again") { onMain { !desk.busy && desk.note.path == path && editor.isEnabled } }
            assertEquals("一\n二番\n三" to 3, text() to onMain { editor.selectionStart })
            assertEquals("一\n二番\n三", file.readText())
        }
    }

    @Test fun theOldNameOfAMovedNoteBelongsToTheNextNoteThere() {
        withNote("一\n") { desk, _, file ->
            val path = onMain { desk.note.path }
            val other = File(file.parentFile, "別名-" + file.name)
            fun delete(gone: String) {
                onMain { desk.trash(gone) }
                until("the answer") { onMain { !desk.busy } }
            }
            try {
                assertTrue(file.renameTo(other))
                onMain { desk.asking = Entry(path) to FileAction.RENAME; desk.sync() }
                until("the new name") { onMain { desk.note.path == other.name } }
                assertEquals("The question goes along", other.name, onMain { desk.asking?.first?.path })
                onMain { desk.asking = null }
                file.writeText("二\n")
                delete(path)
                assertEquals(false to "一\n", file.exists() to other.readText())
                delete(path)
                assertEquals("Nothing else has this name", "一\n", other.readText())
                assertEquals(other.name, onMain { desk.note.path })
            } finally {
                onMain { desk.problem = "" }
                delete(other.name)
            }
        }
    }

    @Test fun theKeyboardRestsWhenANoteVanishesDuringASearch() {
        withNote("一\n二\n") { desk, editor, file ->
            val path = onMain { desk.note.path }
            onMain { editor.requestFocus(); desk.findOpen = true }
            until("the field") { onMain { !editor.isFocused } }
            assertTrue(file.delete())
            onMain { desk.sync() }
            until("the note beside it") { onMain { desk.note.path != path && !desk.busy && !desk.findOpen } }
            Thread.sleep(1000)
            assertFalse("Nobody searches in another note", onMain { editor.isFocused })
            onMain { desk.findOpen = true }
            until("the field again") { onMain { desk.findOpen && !editor.isFocused } }
            Thread.sleep(500)
            onMain { desk.findOpen = false }
            until("the text") { onMain { editor.isFocused } }
        }
    }

    @Test fun theTabsOfAFolderGoAlongAndAClosedOneComesBackWithItsFile() {
        val (old, new) = UUID.randomUUID().let { "前-$it" to "後-$it" }
        started { desk ->
            val files = File(instrumentation.targetContext.filesDir, "vaults/" + onMain { desk.vaultName })
            File(files, old).mkdirs()
            val names = listOf("一", "二", "三")
            for (name in names) {
                File(files, "$old/$name.md").writeText("# $name\n")
                onMain { desk.go("$old/$name.md") }
                until(name) { onMain { !desk.busy && desk.note.path == "$old/$name.md" } }
            }
            try {
                indexed(desk)
                onMain { desk.pinTab("$old/一.md") }
                assertTrue(File(files, old).renameTo(File(files, new)))
                // Nothing tells that this one is the same note.
                File(files, "$new/二.md").writeText("# 別\n")
                onMain { desk.sync(); desk.refreshLibrary() }
                until("the folder") { onMain { listOf("一", "三").all { "$new/$it.md" in desk.tabs } && desk.tabs.none { it.startsWith(old) } } }
                assertTrue(onMain { "$new/二.md" !in desk.tabs })
                assertEquals("$new/三.md", onMain { desk.note.path })
                assertTrue(onMain { "$new/一.md" in desk.pinned })
                assertEquals("", onMain { desk.problem })
                val file = File(files, "$new/一.md")
                val kept = file.readBytes()
                assertTrue(file.delete())
                onMain { desk.refreshLibrary() }
                until("the lost tab") { onMain { "$new/一.md" !in desk.tabs } }
                file.writeBytes(kept)
                onMain { desk.reopenTab() }
                until("the tab again") { onMain { !desk.busy && desk.note.path == "$new/一.md" } }
                assertTrue(onMain { "$new/一.md" in desk.pinned })
            } finally {
                for (name in names) {
                    onMain { desk.trash("$new/$name.md") }
                    until("the deletion of $name") { onMain { !desk.busy } }
                }
                File(files, new).deleteRecursively()
            }
        }
    }

    @Test fun aDeletedNoteIsNotTheOneOfItsNameWhereAnotherNoteWent() {
        val (old, new) = UUID.randomUUID().let { "前-$it" to "後-$it" }
        started { desk ->
            val files = File(instrumentation.targetContext.filesDir, "vaults/" + onMain { desk.vaultName })
            for (folder in listOf(old, new)) File(files, folder).mkdirs()
            val names = listOf("一", "二", "三")
            for (name in names.drop(1)) File(files, "$new/$name.md").writeText("# 別の$name\n")
            for (name in names) {
                File(files, "$old/$name.md").writeText("# $name\n")
                onMain { desk.go("$old/$name.md") }
                until(name) { onMain { !desk.busy && desk.note.path == "$old/$name.md" } }
            }
            try {
                indexed(desk)
                assertTrue(File(files, "$old/一.md").renameTo(File(files, "$new/一.md")))
                onMain { desk.sync(); desk.refreshLibrary() }
                until("the note in the other folder") { onMain { "$new/一.md" in desk.tabs && "$old/一.md" !in desk.tabs } }
                // One in a tab, and the open one.
                for (name in names.drop(1)) assertTrue(File(files, "$old/$name.md").delete())
                onMain { desk.sync(); desk.refreshLibrary() }
                until("the deleted notes") { onMain { !desk.busy && desk.tabs.none { it.startsWith(old) } } }
                assertEquals(tr("“{0}” was deleted.", "三"), onMain { desk.news?.text })
                assertEquals(listOf("$new/一.md"), onMain { desk.tabs.filter { it.startsWith(new) } })
                assertTrue(onMain { desk.note.path != "$new/三.md" })
            } finally {
                for (name in names) {
                    onMain { desk.trash("$new/$name.md") }
                    until("the deletion of $name") { onMain { !desk.busy } }
                }
                for (folder in listOf(old, new)) File(files, folder).deleteRecursively()
            }
        }
    }

    @Test fun aDraftOfTheEarlierNameGoesWithTheSave() {
        withNote("一\n") { desk, editor, file ->
            val path = onMain { desk.note.path }
            val other = File(file.parentFile, "別名-" + file.name)
            val db = Bridge(instrumentation.targetContext, onMain { desk.vaultName })
            fun drafts() = db.list("drafts").objects().filter { file.name in it.getString("path") }
            assertTrue(file.renameTo(other))
            onMain { editor.append("二"); editor.snapshot() }
            until("the text at the new place") { onMain { !desk.dirty && desk.note.path == other.name } && other.readText() == "一\n二" }
            until("no draft") { drafts().isEmpty() }
            assertEquals("", onMain { desk.problem })
            assertTrue(other.renameTo(file))
            onMain { desk.sync() }
            until("the first name") { onMain { desk.note.path == path } }
        }
    }

    @Test fun whatWasTypedToMergeStaysAfterARestart() {
        val file = File(instrumentation.targetContext.noBackupFilesDir, "merges/試験-${UUID.randomUUID()}.json")
        val open = listOf("a" to "海.md", "b" to "山.md")
        with(Merges(file)) {
            show(open, read())
            assertFalse(changed)
            put("a", "海.md", "合わせた\n文")
            assertTrue(changed)
            write(take())
            assertFalse(changed)
        }
        with(Merges(file)) {
            show(open, read())
            assertEquals("合わせた\n文" to null, this["a"] to this["b"])
            remove("a")
            write(take())
        }
        assertFalse(file.exists())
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
            until("the tab beside it") { onMain { !desk.busy && desk.note.path == "$folder/夜.md" } }
            onMain { desk.trash() }
            until("the deletion") { onMain { !desk.busy && "$folder/夜.md" !in desk.tabs } }
            File(files, folder).deleteRecursively()
        }
    }

    @Test fun aNoteThatCannotBeReadIsPassedOverAndNamedOnce() {
        val folder = "飛ばす-" + UUID.randomUUID()
        started { desk ->
            val files = File(instrumentation.targetContext.filesDir, "vaults/" + onMain { desk.vaultName } + "/" + folder)
            fun path(name: String) = "$folder/$name.md"
            fun step(what: String, run: () -> Unit) {
                onMain(run)
                until(what) { onMain { !desk.busy } }
            }
            fun spoil(name: String) = File(files, "$name.md").writeBytes(byteArrayOf(0x82.toByte(), 0xA0.toByte()))
            fun named(name: String) = onMain { desk.problem.contains("$name”") || desk.problem.contains("$name」") }
            files.mkdirs()
            for (name in listOf("一", "二", "三", "四")) {
                File(files, "$name.md").writeText("# 記録\n")
                step(name) { desk.go(path(name)) }
            }
            spoil("三")
            step("the way back") { desk.back() }
            assertEquals(path("二"), onMain { desk.note.path })
            assertTrue("The note is named", named("三"))
            onMain { desk.problem = "" }
            step("the way forward") { desk.forward() }
            assertEquals(path("四"), onMain { desk.note.path })
            step("the tab before") { desk.nextTab(-1) }
            assertEquals(path("二"), onMain { desk.note.path })
            step("the tab after") { desk.nextTab(1) }
            assertEquals(path("四"), onMain { desk.note.path })
            spoil("二")
            step("the closed tab") { desk.closeTab() }
            assertEquals(path("一"), onMain { desk.note.path })
            assertFalse("Each one is named once", named("三"))
            assertTrue(named("二"))
            assertTrue(onMain { path("二") in desk.tabs && path("三") in desk.tabs })
            onMain { desk.problem = "" }
            // Whoever chooses it is told again.
            step("its tab") { desk.go(path("三")) }
            assertTrue(onMain { desk.problem.isNotEmpty() && desk.note.path == path("一") })
            onMain { desk.problem = "" }
            File(files, "一.md").delete()
            until("another page", 20) { onMain { desk.sync(); !desk.busy && desk.note.path != path("一") } }
            assertEquals("", onMain { desk.problem })
            for (name in listOf("二", "三")) {
                File(files, "$name.md").delete()
                step("the tab of a note that is gone") { desk.closeTab(path(name)) }
            }
            files.deleteRecursively()
        }
    }

    @Test fun aNoteThatCannotBeSavedDoesNotHoldThePerson() {
        val path = "足止め-" + UUID.randomUUID() + ".md"
        ActivityScenario.launch(MainActivity::class.java).use { scenario ->
            lateinit var desk: Desk
            lateinit var root: ViewGroup
            scenario.onActivity {
                root = it.findViewById(android.R.id.content)
                desk = ViewModelProvider(it)[Desk::class.java]
            }
            until("the first note") { onMain { desk.ready && !desk.busy } }
            val name = onMain { desk.vaultName }
            val file = File(instrumentation.targetContext.filesDir, "vaults/$name/$path")
            file.writeText("# 原本\n")
            onMain { desk.go(path) }
            val editor = onMain { root.descendants.filterIsInstance<NativeEditor>().first() }
            until("the note") { onMain { !desk.busy && editor.isEnabled && editor.text.toString() == "# 原本\n" } }
            file.writeText("# ほかのアプリの内容\n")
            onMain { editor.append("手元の行"); editor.snapshot(); desk.saveNow() }
            until("the word about the save") { onMain { desk.failure.action != null } }
            val said = onMain { desk.problem }
            onMain { desk.exportPdf() }
            until("the PDF") { onMain { !desk.makingPdf } }
            onMain { checkNotNull(desk.pdf).file.delete(); desk.pdf = null }
            assertEquals("A PDF does not take the word away", said to true, onMain { desk.problem to (desk.failure.action != null) })
            onMain { desk.go() }
            until("another note") { onMain { !desk.busy && desk.note.version.isEmpty() } }
            assertTrue(onMain { desk.failure.action } != null)
            assertEquals("# ほかのアプリの内容\n", file.readText())
            val drafts = Bridge(instrumentation.targetContext, name).list("drafts").objects().filter { it.getString("path") == path }
            assertEquals(listOf("# 原本\n手元の行"), drafts.map { it.getString("text") })
            drafts.forEach { Bridge(instrumentation.targetContext, name).run("discard", "id" to it.getString("id")) }
            onMain { desk.problem = ""; desk.trash(path) }
            until("the deletion") { onMain { !desk.busy } && !file.exists() }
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
            val copy = onMain { desk.note.path }
            for (name in listOf(copy, path)) {
                onMain { desk.trash(name) }
                until("the deletion of $name") { onMain { !desk.busy && name !in desk.tabs } }
            }
        }
    }

    @Test fun aLinkThatIsLetGoOverTheTextNeverSplitsAnother() {
        val name = "落とす-" + UUID.randomUUID()
        val start = "# 本文\n\n前 [[行き先|名前]] 後\n終わり"
        ActivityScenario.launch(MainActivity::class.java).use { scenario ->
            lateinit var desk: Desk
            lateinit var root: ViewGroup
            scenario.onActivity {
                root = it.findViewById(android.R.id.content)
                desk = ViewModelProvider(it)[Desk::class.java]
            }
            until("the first note") { onMain { desk.ready && !desk.busy } }
            File(instrumentation.targetContext.filesDir, "vaults/" + onMain { desk.vaultName } + "/$name.md").writeText(start)
            onMain { desk.go("$name.md") }
            val editor = onMain { root.descendants.filterIsInstance<NativeEditor>().first() }
            /** Lets go over the letter at a place, or [below] the text. */
            fun drop(at: Int, below: Boolean = false): String {
                until("the looks") { onMain { !desk.busy && desk.annotationsReady && editor.text.toString() == desk.source && editor.layout != null } }
                return onMain {
                    val lines = editor.layout
                    val line = lines.getLineForOffset(at)
                    val y = if (below) lines.height + 9f else (lines.getLineTop(line) + lines.getLineBottom(line)) / 2f
                    editor.drop("[[新]]", editor.totalPaddingLeft + lines.getPrimaryHorizontal(at) + 1, editor.totalPaddingTop - editor.scrollY + y)
                    editor.text.toString()
                }
            }
            until("the note") { onMain { desk.note.path == "$name.md" && editor.text.toString() == start } }
            assertEquals("$start[[新]]", drop(0, below = true))
            val blank = drop(start.indexOf("\n\n") + 1)
            assertEquals(start.replaceFirst("\n\n", "\n[[新]]\n") + "[[新]]", blank)
            val split = drop(blank.indexOf("名前") + 1)
            assertTrue(split, "[[行き先|名前]]" in split && split.length == blank.length + 5)
            onMain { editor.snapshot(); desk.trash() }
            until("the deletion") { onMain { !desk.busy && desk.note.path != "$name.md" } }
        }
    }

    @Test fun linksToFilesKeepATableAndCodeInOneStepToUndo() {
        val text = "| 絵 | 名 |\n|--|--|\n| 一 | 海 |\n\n```\nx\n```\n終わり"
        withNote(text) { desk, editor, _ ->
            fun put(at: Int) = onMain {
                editor.setSelection(at)
                editor.insertLinks("![[浜.png]]\n![[空.png]]")
                val now = editor.text.toString()
                assertEquals("The caret is behind the links", "![[空.png]]", now.substring(0, editor.selectionStart).takeLast(10))
                editor.onTextContextMenuItem(android.R.id.undo)
                assertEquals(text, editor.text.toString())
                now
            }
            assertEquals(text.replace("一", "一 ![[浜.png]] ![[空.png]]"), put(text.indexOf("一") + 1))
            assertEquals(text.replace("海 |\n", "海 |\n\n![[浜.png]]\n![[空.png]]\n"), put(text.indexOf("海 |") + 3))
            assertEquals(text.replace("x\n```", "x\n```\n![[浜.png]]\n![[空.png]]"), put(text.indexOf("\n終わり")))
            onMain { editor.snapshot() }
            until("the end") { onMain { !desk.dirty } }
        }
    }

    @Test fun aCopiedPageIsPastedAsMarkdownWhereThatIsRead() {
        val text = "前\n後\n\n```\nx\n```\n\n| a | b |\n|--|--|\n| 1 | 2 |\n\n`短い` 終わり\n"
        val page = "<h1>題</h1><ul><li>一</li><li><b>二</b></li></ul>"
        val words = "題 一 二"
        val markdown = "# 題\n\n- 一\n- **二**"
        withNote(text) { desk, editor, _ ->
            val prefs = desk.preferences
            val clipboard = editor.context.getSystemService(ClipboardManager::class.java)
            fun copy(clip: ClipData) = onMain { clipboard.setPrimaryClip(clip) }
            /** Pastes over a part of the note, gives the text and the place of the caret, and takes the step back. */
            fun paste(from: Int, to: Int = from, expected: String, id: Int = android.R.id.paste) {
                onMain { editor.requestFocus(); editor.setSelection(from, to); editor.onTextContextMenuItem(id) }
                until("the pasted words") { onMain { editor.text.toString() == text.replaceRange(from, to, expected) } }
                assertEquals("The caret is behind them", from + expected.length, onMain { editor.selectionStart })
                onMain { editor.onTextContextMenuItem(android.R.id.undo); editor.snapshot() }
                assertEquals("One step takes it back", text, onMain { editor.text.toString() })
                until("the looks") { onMain { desk.annotationsReady } }
            }
            try {
                copy(ClipData.newHtmlText("", words, page))
                paste(2, expected = markdown)
                paste(0, 1, markdown)
                paste(2, expected = words, id = android.R.id.pasteAsPlainText)
                for (place in listOf("x\n", " | 2", "い` ")) paste(text.indexOf(place) + 1, expected = words)
                paste(text.indexOf(" 終わり") + 1, expected = markdown)
                onMain { prefs.readPages(false) }
                paste(2, expected = words)
                onMain { prefs.readPages(true) }
                // The words say as much here, and an address takes the place of a word as it always did.
                copy(ClipData.newHtmlText("", "ただの文", "<p>ただの<span>文</span></p>"))
                paste(2, expected = "ただの文")
                copy(ClipData.newHtmlText("", "https://example.com/", "<a href=\"https://example.com/\"><b>例</b></a>"))
                paste(2, 3, "https://example.com/")
                onMain { editor.snapshot() }
                until("the end") { onMain { !desk.dirty } }
            } finally { onMain { prefs.readPages(true) } }
        }
    }

    @Test fun twoBracketsInCodeOfferNoNotes() {
        withNote("```sh\nm = \n```\n\n終わり ") { desk, editor, _ ->
            fun type(at: Int, words: String) {
                onMain { editor.requestFocus(); editor.setSelection(at); editor.text.insert(at, words) }
                until("the looks") { onMain { desk.annotationsReady && editor.text.toString() == desk.source } }
            }
            val name = "[[新しい-" + UUID.randomUUID()
            type(onMain { editor.length() }, name)
            until("the list") { onMain { desk.canComplete } }
            type(onMain { editor.text.indexOf("m = ") } + 4, name)
            until("the end of the list") { onMain { !desk.canComplete } }
            Thread.sleep(500)
            assertFalse(onMain { desk.canComplete })
            onMain { editor.snapshot() }
            until("the end") { onMain { !desk.dirty } }
        }
    }

    @Test fun aSuggestionForANoteThatIsGoneSaysSo() {
        val name = "提案-" + UUID.randomUUID()
        started { desk ->
            val file = File(instrumentation.targetContext.filesDir, "vaults/" + onMain { desk.vaultName } + "/$name.md")
            file.writeText("・一つ\n・二つ\n")
            onMain { desk.go("$name.md") }
            until("the note") { onMain { !desk.busy && desk.note.path == "$name.md" } }
            onMain { desk.panel = Panel.COMMANDS; desk.command(BundledCommand.MARKDOWN_LIST, 0, 8) }
            until("the suggestion") { onMain { !desk.busy && desk.proposal != null } }
            val id = onMain { desk.proposal!!.getString("id") }
            onMain { desk.closePanel(); desk.go() }
            until("another note") { onMain { !desk.busy && desk.note.path != "$name.md" } }
            assertTrue(file.delete())
            onMain { desk.openReview(false) }
            until("the list") { onMain { !desk.busy && desk.panel == Panel.REVIEW } }
            assertFalse(onMain { desk.allSelected })
            onMain { desk.selectProposal(id, true); desk.processReview("approve") }
            until("the answer") { onMain { !desk.busy && id in desk.reviewStatus } }
            assertEquals(tr("Pending · {0}", tr("“{0}” was deleted.", name)), onMain { desk.reviewStatus[id] })
            onMain { desk.processReview("reject") }
            until("the rejection") { onMain { !desk.busy && id in desk.reviewDone } }
            onMain { desk.closePanel() }
        }
    }

    @Test fun aPhotoAndAPastedPictureBecomeLinksInTheText() {
        val path = "写真-" + UUID.randomUUID() + ".md"
        val context = instrumentation.targetContext
        ActivityScenario.launch(MainActivity::class.java).use { scenario ->
            lateinit var desk: Desk
            lateinit var root: ViewGroup
            scenario.onActivity {
                root = it.findViewById(android.R.id.content)
                desk = ViewModelProvider(it)[Desk::class.java]
            }
            until("the first note") { onMain { desk.ready && !desk.busy } }
            val vault = File(context.filesDir, "vaults/" + onMain { desk.vaultName })
            File(vault, path).writeText("# 本文\n")
            onMain { desk.go(path) }
            val editor = onMain { root.descendants.filterIsInstance<NativeEditor>().first() }
            until("the note") { onMain { !desk.busy && editor.isEnabled && editor.text.toString() == "# 本文\n" } }
            val bytes = UUID.randomUUID().toString().toByteArray()
            val photo = File(context.cacheDir, "camera/${UUID.randomUUID()}.jpg").apply { parentFile!!.mkdirs(); writeBytes(bytes) }
            onMain { editor.setSelection(editor.length()); desk.pick(Picked(emptyList(), photo)) }
            until("the link") { onMain { !desk.attaching && "]]" in editor.text } }
            val link = onMain { editor.text.toString() }.substringAfter("![[").substringBefore("]]")
            assertArrayEquals(bytes, File(vault, link).readBytes())
            until("the end of the copy") { !photo.exists() }
            // A file of this app that another app names is refused, and the text of its address is not pasted.
            val own = Uri.parse("content://${context.packageName}.attachments/vaults/x.png")
            val clip = ClipData.newRawUri("", own)
            onMain { ViewCompat.performReceiveContent(editor, ContentInfoCompat.Builder(clip, ContentInfoCompat.SOURCE_CLIPBOARD).build()) }
            until("the refusal") { onMain { desk.news?.text == tr("Couldn’t read the shared content.") } }
            assertEquals("A refused file is news that leaves", "", onMain { desk.problem })
            assertFalse("content:" in onMain { editor.text.toString() })
            onMain { editor.snapshot(); desk.trash(path) }
            until("the deletion") { onMain { !desk.busy } && !File(vault, path).exists() }
            File(vault, link).delete()
        }
    }

    @Test fun filesWithWordsThatAreSharedTogetherBecomeOneNoteEach() {
        val name = "共有-" + UUID.randomUUID()
        val context = instrumentation.targetContext
        started { desk ->
            val vault = File(context.filesDir, "vaults/" + onMain { desk.vaultName })
            val photo = File(context.cacheDir, "shared/${UUID.randomUUID()}/$name.jpg").apply { parentFile!!.mkdirs(); writeText(name) }
            // One that cannot be stored does not hold back the others.
            val gone = File(context.cacheDir, "shared/${UUID.randomUUID()}/$name 欠.jpg")
            onMain { desk.receive(Inbox.Shared(listOf("# $name 朝\n\n本文", "# $name 昼"), listOf(gone, photo))) }
            until("the last note") { onMain { !desk.busy && desk.note.path == "$name 昼.md" } }
            assertEquals(tr("{0}: {1}", "$name 欠.jpg", tr("Couldn’t read the file.")), onMain { desk.news?.text })
            val link = onMain { desk.attachmentFolder }.let { if (it.isEmpty()) "$name.jpg" else "$it/$name.jpg" }
            assertEquals("# $name 朝\n\n本文\n\n![[$link]]\n", File(vault, "$name 朝.md").readText())
            assertEquals("# $name 昼\n", File(vault, "$name 昼.md").readText())
            until("the list") { onMain { desk.entries.any { it.path == "$name 朝.md" } } }
            for (path in listOf("$name 朝.md", "$name 昼.md")) {
                onMain { desk.trash(path) }
                until("the deletion of $path") { onMain { !desk.busy } && !File(vault, path).exists() }
            }
            File(vault, link).delete()
        }
    }

    @Test fun unsavedSourceIsOfferedAgainAfterTheAppEnded() {
        val path = "色-" + UUID.randomUUID() + ".css"
        val saved = "p { color: teal }\n"
        val edited = "p { color: navy }\n"
        val newer = "p { color: red }\n"
        val again = tr("Your unsaved changes from last time are here.")
        lateinit var file: File
        started { desk -> file = File(instrumentation.targetContext.filesDir, "vaults/" + onMain { desk.vaultName } + "/" + path) }
        file.writeText(saved)
        /** Starts the app, opens the source and ends the app again. */
        fun opened(work: (Desk, () -> String) -> Unit) = started { desk ->
            onMain { desk.openSource(path) }
            until("the source") { onMain { desk.panel == Panel.APP && desk.sourceField != null } }
            work(desk) { onMain { desk.sourceField!!.text.toString() } }
        }
        fun kept(desk: Desk) = onMain { desk.keptSources.find(desk.vaultName, path)?.text }
        try {
            opened { desk, text ->
                onMain { desk.keepSource() }
                assertEquals(null, kept(desk))
                onMain { desk.sourceField!!.setText(edited) }
                assertEquals(edited, text())
            }
            opened { desk, text ->
                assertEquals(edited to again, text() to onMain { desk.sourceNotice })
                assertTrue(onMain { desk.sourceDirty && desk.sourceShown })
                assertEquals(saved, file.readText())
                onMain { desk.saveSource(edited) }
                until("the save") { onMain { !desk.sourceDirty } }
                assertEquals(edited to null, file.readText() to kept(desk))
                onMain { desk.sourceField!!.setText(saved) }
            }
            // What came into the file since is not written over, and who discards the changes is not asked again.
            file.writeText(newer)
            opened { desk, text ->
                assertEquals(saved, text())
                assertTrue(onMain { desk.sourceNotice.startsWith(again + "\n") })
                onMain { desk.saveSource(saved) }
                until("the refusal") { onMain { desk.problem.isNotEmpty() } }
                assertEquals(newer to saved, file.readText() to kept(desk))
                onMain { desk.problem = ""; desk.closePanel(); desk.settleSource(false, "") }
                assertEquals(Panel.CLOSED to null, onMain { desk.panel } to kept(desk))
            }
            opened { desk, text ->
                assertEquals(newer to "", text() to onMain { desk.sourceNotice })
                assertFalse(onMain { desk.sourceDirty })
                onMain { desk.closePanel() }
            }
        } finally { file.delete() }
    }

    @Test fun sourceThatChangedOutsideGoesIntoACopyAndCtrlSSaves() {
        val path = "色-" + UUID.randomUUID() + ".css"
        started { desk ->
            val file = File(instrumentation.targetContext.filesDir, "vaults/" + onMain { desk.vaultName } + "/" + path)
            val copy = File(file.parentFile, copyPath(path, emptySet()))
            fun text() = onMain { desk.sourceField?.text?.toString() }
            try {
                file.writeText("p { color: teal }\n")
                onMain { desk.openSource(path) }
                until("the source") { text() == "p { color: teal }\n" }
                onMain {
                    desk.sourceField!!.setText("p { color: navy }\n")
                    desk.sourceField!!.rootView.dispatchKeyEvent(
                        KeyEvent(0, 0, KeyEvent.ACTION_DOWN, KeyEvent.KEYCODE_S, 0, KeyEvent.META_CTRL_ON))
                }
                until("the save") { onMain { !desk.sourceDirty } }
                assertEquals("p { color: navy }\n", file.readText())
                file.writeText("p { color: red }\n")
                onMain { desk.sourceField!!.setText("p { color: gold }\n"); desk.checkSource() }
                until("the offer") { onMain { desk.sourceClash } }
                onMain { desk.saveSource("p { color: gold }\n") }
                until("the refusal") { onMain { desk.problem.isNotEmpty() } }
                onMain { desk.copySource("p { color: gold }\n") }
                until("the copy") { text() == "p { color: red }\n" }
                assertEquals("p { color: gold }\n" to "p { color: red }\n", copy.readText() to file.readText())
                onMain {
                    assertFalse(desk.sourceDirty || desk.sourceClash)
                    assertEquals(tr("Saved as {0}", copy.name) to "", desk.sourceNotice to desk.problem)
                    desk.closePanel()
                }
            } finally { file.delete(); copy.delete() }
        }
    }

    @Test fun aLastNoteThatCannotBeReadIsNamedAndAnotherOneOpens() {
        val path = "読めない-" + UUID.randomUUID() + ".md"
        lateinit var file: File
        started { desk ->
            file = File(instrumentation.targetContext.filesDir, "vaults/" + onMain { desk.vaultName } + "/" + path)
            file.writeText("本文\n")
            onMain { desk.go(path) }
            until("the note") { onMain { !desk.busy && desk.note.path == path } }
        }
        file.writeBytes(byteArrayOf(0x82.toByte(), 0xA0.toByte()))
        try {
            started { desk ->
                onMain {
                    val reason = runCatching { Bridge(instrumentation.targetContext, desk.vaultName).obj("read", "path" to path) }
                        .exceptionOrNull()!!.forDisplay()
                    assertEquals(unreadable(path, reason, desk.note.path.takeIf { desk.note.version.isNotEmpty() }), desk.problem)
                    assertTrue(desk.note.path != path)
                    desk.problem = ""
                }
                file.delete()
                onMain { desk.closeTab(path) }
                until("the tab is closed") { onMain { !desk.busy && path !in desk.tabs } }
            }
        } finally { file.delete() }
    }

    @Test fun aNameIsCheckedBeforeItIsUsedAndANoteWithoutOneCanBeClosed() {
        val name = "名前-" + UUID.randomUUID()
        started { desk ->
            fun wrong(path: String, from: String? = null) = runBlocking { desk.nameProblem(path, from) }
            assertEquals(null, wrong("$name.md"))
            for (path in listOf("$name?.md", ".$name.md", "$name..md")) assertTrue(path, !wrong(path).isNullOrBlank())
            var done = false
            onMain { desk.createNote("$name.md") { done = true } }
            until("the note") { onMain { !desk.busy && desk.note.path == "$name.md" } }
            assertTrue(done && !wrong("$name.md").isNullOrBlank())
            assertEquals("A note can keep its name", null, wrong("$name.md", "$name.md"))
            assertEquals(0, runBlocking { desk.linkingNotes("$name.md") })
            onMain { done = false; desk.createNote("$name.md") { done = true } }
            until("the refusal") { onMain { !desk.busy && desk.problem.isNotEmpty() } }
            assertFalse("The dialog stays open", done)
            onMain { desk.problem = ""; desk.go() }
            until("a note without a name") { onMain { !desk.busy && desk.note.version.isEmpty() } }
            assertTrue(onMain { desk.unnamedTab && desk.tabCount == desk.tabs.size + 1 })
            onMain { desk.closeTab() }
            until("the note before it") { onMain { !desk.busy && desk.note.path == "$name.md" } }
            onMain { desk.trash() }
            until("the deletion") { onMain { !desk.busy && "$name.md" !in desk.tabs } }
        }
    }

    @Test fun aTabMovesOnlyAmongItsOwnKind() {
        val folder = "タブ-" + UUID.randomUUID()
        started { desk ->
            val place = File(instrumentation.targetContext.filesDir, "vaults/" + onMain { desk.vaultName } + "/" + folder)
            place.mkdirs()
            val paths = listOf("一", "二", "三").map { "$folder/$it.md" }
            for (path in paths) {
                File(place, path.substringAfterLast('/')).writeText("# 本文\n")
                onMain { desk.go(path) }
                until(path) { onMain { !desk.busy && desk.note.path == path } }
            }
            fun order() = onMain { desk.tabs.filter { it in paths } }
            assertEquals(paths, order())
            onMain { desk.moveTab(paths[2], desk.tabs.indexOf(paths[0])) }
            assertEquals(listOf(paths[2], paths[0], paths[1]), order())
            onMain { desk.pinTab(paths[0]); desk.moveTab(paths[1], desk.tabs.indexOf(paths[0])) }
            assertEquals(listOf(paths[0], paths[2], paths[1]), order())
            onMain { desk.moveTab(paths[1], -1); desk.pinTab(paths[0]) }
            for (path in paths) {
                onMain { desk.trash(path) }
                until("the deletion of $path") { onMain { !desk.busy && path !in desk.tabs } }
            }
            place.deleteRecursively()
        }
    }

    @Test fun theListKeepsTheOrderThatIsChosen() {
        val folder = "順-" + UUID.randomUUID()
        started { desk ->
            val place = File(instrumentation.targetContext.filesDir, "vaults/" + onMain { desk.vaultName } + "/" + folder)
            place.mkdirs()
            for ((name, age) in listOf("2" to 1, "10" to 3, "1" to 2)) File(place, "$name.md").run {
                writeText("# 本文\n")
                setLastModified(System.currentTimeMillis() - age * 3_600_000L)
            }
            fun shown() = onMain { Library(desk.hits, desk.folderPaths).visible(emptySet()) }
                .filter { it.parent == folder }.map { it.title }
            try {
                onMain { desk.refreshLibrary() }
                until("the names") { shown() == listOf("1", "2", "10") }
                onMain { desk.sortBy(SortOrder.NAME_DESCENDING) }
                until("the names from the end") { shown() == listOf("10", "2", "1") }
                onMain { desk.sortBy(SortOrder.CHANGED) }
                until("the latest change") { shown() == listOf("2", "1", "10") }
            } finally {
                place.deleteRecursively()
                onMain { desk.sortBy(SortOrder.NAME) }
            }
        }
    }

    @Test fun aNoteReturnsToAnEarlierVersionAndBack() {
        val path = "版-" + UUID.randomUUID() + ".md"
        started { desk ->
            val name = onMain { desk.vaultName }
            val file = File(instrumentation.targetContext.filesDir, "vaults/$name/$path")
            val db = Bridge(instrumentation.targetContext, name)
            var note = db.obj("save", "path" to path, "text" to "# 一\n", "version" to "").note()
            note = db.obj("save", "path" to path, "text" to "# 二\n", "version" to note.version).note()
            onMain { desk.go(path) }
            until("the note") { onMain { !desk.busy && desk.note.path == path } }
            onMain { desk.recoveries() }
            until("the versions") { onMain { desk.panel == Panel.RECOVERY } }
            val first = onMain { desk.versions }.first { it.path == path && it.text == "# 一\n" }
            assertEquals(listOf("local" to "# 二", "remote" to "# 一"),
                runBlocking { desk.compare(note.text, first.text) }.rows)
            onMain { desk.returnTo(first) }
            until("the return") { onMain { !desk.busy && desk.note.text == "# 一\n" } }
            assertEquals("# 一\n", file.readText())
            assertEquals(Panel.CLOSED, onMain { desk.panel })
            val undo = onMain { desk.news }!!
            assertEquals(tr("Undo"), undo.action)
            onMain { undo.run() }
            until("the way back") { onMain { !desk.busy && desk.note.text == "# 二\n" } }
            assertEquals("# 二\n", file.readText())
            // A second press finds other text than the one that it may replace.
            onMain { undo.run() }
            until("the refusal") { onMain { !desk.busy && desk.problem.isNotEmpty() } }
            assertEquals("# 二\n", file.readText())
            onMain { desk.problem = ""; desk.trash(path) }
            until("the deletion") { onMain { !desk.busy } && !file.exists() }
        }
    }
}
