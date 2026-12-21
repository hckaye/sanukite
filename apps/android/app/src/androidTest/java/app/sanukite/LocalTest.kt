package app.sanukite

import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import org.junit.Assert.assertEquals
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import java.util.UUID

@RunWith(AndroidJUnit4::class)
class LocalTest {
    @Test fun pagedSearchReturnsShortJapaneseNameAliasAndBodyOnce() {
        val context = InstrumentationRegistry.getInstrumentation().targetContext
        val db = Bridge(context, "test-" + UUID.randomUUID())
        fun save(path: String, text: String) {
            db.obj("save", "path" to path, "text" to text, "version" to "")
        }
        save("讃岐.md", "讃岐の記録")
        save("別名.md", "---\naliases: [讃岐]\n---\n四国")
        save("本文.md", "旅先は讃岐")
        save("対象外.md", "東京")
        for (term in listOf("讃", "讃岐")) {
            fun load(page: SearchPage) = db.searchPage(term, UUID.randomUUID().toString(), page.cursor, limit = 2)
            val first = load(SearchPage.first)
            assertEquals(2, first.items.size)
            val second = load(checkNotNull(SearchPage.first.following(first)))
            assertEquals(listOf("本文.md"), second.items.map { it.path })
            assertEquals(setOf("讃岐.md", "別名.md", "本文.md"), (first.items + second.items).map { it.path }.toSet())
            assertTrue(second.next == null)
        }
    }

    @Test fun nativeLibraryLoadsAndEditsOnlyAfterApproval() {
        val context = InstrumentationRegistry.getInstrumentation().targetContext
        val db = Bridge(context, "test-" + UUID.randomUUID())
        val path = "仕事/日誌.md"
        val source = "# 日本語 👨🏽‍💻\n・香川\n・讃岐\n"
        val created = db.obj("save", "path" to path, "text" to source, "version" to "").note()
        fun read() = db.obj("read", "path" to path).note()
        val title = db.parse(source, path).outline.single()
        assertEquals(0, title.second)
        val started = System.nanoTime()
        val pending = db.command(created, BundledCommand.MARKDOWN_LIST, source.indexOf('・'), source.length)
        val elapsedUs = (System.nanoTime() - started) / 1_000
        assertEquals(created, read())
        val saved = db.obj("approve", "id" to pending.getString("id")).note()
        assertEquals(saved, read())
        assertEquals("# 日本語 👨🏽‍💻\n- 香川\n- 讃岐\n", saved.text)
        db.run("undo", "id" to pending.getString("id"))
        assertEquals(created.text, read().text)
        if (InstrumentationRegistry.getArguments().getString("sanukiteSync") == "true") {
            java.io.File(context.filesDir, "markdown-list-micros").writeText(elapsedUs.toString())
        }
    }

    @Test fun selectedTaskListDoesNotWriteOrCreateProposals() {
        val context = InstrumentationRegistry.getInstrumentation().targetContext
        val db = Bridge(context, "test-" + UUID.randomUUID())
        val path = "計画.md"
        val prefix = "- [ ] 選択外 👨🏽‍💻\n"
        val selection = "- [ ] <b>資料</b>\n- [x] 完了\n- [ ] 座席の予約\n"
        val text = prefix + selection + "- [ ] 選択外の続き\n"
        val note = db.obj("save", "path" to path, "text" to text, "version" to "").note()
        val result = CommandList(db.command(note, BundledCommand.TASK_LIST, prefix.length,
            prefix.length + selection.length))
        assertEquals(listOf("<b>資料</b>", "座席の予約"), result.items.map { it.title })
        assertTrue(result.source.isNotEmpty())
        assertTrue(!result.items.last().description.isNullOrBlank())
        assertEquals(note, db.obj("read", "path" to path).note())
        assertEquals(0, db.list("proposals").length())
    }

    @Test fun attachmentUpdateChecksVersionAcrossNativeBridge() {
        val context = InstrumentationRegistry.getInstrumentation().targetContext
        val db = Bridge(context, "test-" + UUID.randomUUID())
        val path = "添付/資料.PDF"
        assertTrue(managedPath(path, db.list("attachmentTypes").strings().toSet()))
        fun save(version: String, bytes: ByteArray) = bytes.inputStream().use {
            db.saveAttachment(path, version, it, bytes.size.toLong(), null)
        }
        val original = save("", byteArrayOf(0, 1, -1))
        val updated = byteArrayOf(0, -128, 127, 0)
        save(original, updated)
        assertTrue(runCatching { save(original, byteArrayOf(2)) }.exceptionOrNull() is IllegalStateException)
        assertArrayEquals(updated, db.vault.resolve(path).readBytes())
        assertEquals(listOf(path), db.list("list", "includeAttachments" to true).strings())
        assertTrue(db.vault.list().orEmpty().none { it.startsWith(".sanukite-") })
    }
}
