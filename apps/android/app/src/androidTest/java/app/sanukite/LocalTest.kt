package app.sanukite

import android.graphics.Bitmap
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import org.junit.Assert.assertEquals
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.json.JSONObject
import uniffi.sanukite.call
import java.io.File
import java.util.UUID

@RunWith(AndroidJUnit4::class)
class LocalTest {
    @Test fun androidMessagesAreAvailableWithoutOpeningAVault() {
        fun messages(language: String): JSONObject {
            val request = JSONObject().put("op", "messages").put("platform", "android").put("language", language)
            return JSONObject(call(request.toString())).getJSONObject("data")
        }
        val japanese = messages("ja")
        assertEquals("設定", japanese.getString("Settings"))
        assertEquals("新規ノート", japanese.getString("New note"))
        assertEquals("本文のフォント", japanese.getString("Text font"))
        assertEquals("「{0}」を削除しますか？", japanese.getString("Delete “{0}”?"))
        assertEquals(0, messages("en").length())
    }

    @Test fun theCoreDecidesWhatAKeyDoesToTheLinesAroundTheCaret() {
        assertEquals(EditLines("- 牛乳\n- ", "", ""), editLines("enter", EditLines("- 牛乳", "", "")))
        assertEquals(EditLines("", "", ""), editLines("enter", EditLines("  - [ ] ", "", "")))
        assertEquals(null, editLines("enter", EditLines("文章", "", "")))
        assertEquals(EditLines("**", "太字", "**"), editLines("bold", EditLines("", "太字", "")))
        assertEquals(EditLines("- [ ] ", "朝\n- [ ] 昼", ""), editLines("tasks", EditLines("", "朝\n昼", "")))
    }

    @Test fun linksToFilesKeepTheBlockThatTheyMeet() {
        val table = "| 絵 | 名 |\n|--|--|\n"
        val links = "![[浜|60.png]]\n![[空.png]]"
        fun put(before: String, after: String) = editLines("insert", EditLines(before, "", after), links = links)
        assertEquals(EditLines("$table| ![[浜\\|60.png]] ![[空.png]]", "", " | 海 |\n"), put("$table| ", " | 海 |\n"))
        assertEquals(EditLines("$table| 一 | 海 |\n\n$links", "", ""), put("$table| 一 | 海 |\n", ""))
        assertEquals(EditLines("```\nx\n```\n$links", "", "\n終わり"), put("```\nx\n```", "\n終わり"))
    }

    @Test fun codeIsToldFromPropertiesAndText() {
        val db = Bridge(InstrumentationRegistry.getInstrumentation().targetContext, "code-" + UUID.randomUUID())
        fun inCode(text: String) = db.parse(text, "旅.md").inCode(text, text.lastIndexOf("[["))
        for (code in listOf("# 朝\n\n```\nm = [[", "```sh\n[[ -f x ]]\n```\n", "朝 `m = [[`", "- 一\n\n      [[", "> ~~~\n> [[\n> ~~~"))
            assertTrue(code, inCode(code))
        for (text in listOf("朝 [[", "```\nx\n```\n[[", "`x` [[", "---\ncover: [[浜\n---\n", "> ```\n> x\n[["))
            assertEquals(text, false, inCode(text))
    }

    @Test fun theAddressesOfANoteAreFoundInTextAndTables() {
        val text = "🌸 [朝](https://example.com/a) と https://example.com/b\n\n| 名 |\n|--|\n| [夜](https://example.com/c) |\n"
        val parsed = Bridge(InstrumentationRegistry.getInstrumentation().targetContext, "web-" + UUID.randomUUID()).parse(text, "旅.md")
        assertEquals(listOf("https://example.com/a", "https://example.com/b", "https://example.com/c"), parsed.web.map { it.target })
        assertEquals("https://example.com/b", text.substring(parsed.web[1].start, parsed.web[1].end))
        assertEquals("https://example.com/c", parsed.tables.single().rows[1].single().pieces.single().web)
        assertEquals(null, parsed.destinations.at(text.indexOf("朝")))
    }

    @Test fun theCellsOfATableTellTheirLooksAndWhatLivePreviewDraws() {
        val text = "> | 場所 | メモ |\n> |--|--:|\n> | **北**の浜 | [[日誌]]と`6:15` |\n\n文 \$x\$\n\n\$\$\ny\n\$\$\n\n![[旅]]\n"
        val parsed = Bridge(InstrumentationRegistry.getInstrumentation().targetContext, "cells-" + UUID.randomUUID()).parse(text, "旅.md")
        val table = parsed.tables.single()
        assertEquals(listOf(CellPiece("北", listOf("strong")), CellPiece("の浜", emptyList())), table.rows[1][0].pieces)
        assertEquals(listOf(CellPiece("日誌", emptyList(), target = "日誌"), CellPiece("と", emptyList()), CellPiece("6:15", listOf("code"))),
            table.rows[1][1].pieces)
        assertEquals(emptyList<CellPiece>(), table.rows[0][0].pieces)
        assertEquals(emptyList<String>(), table.formulas)
        assertEquals(listOf("| **北**の浜", "`6:15`"), listOf(text.substring(text.indexOf("| **"), table.ends[1][0]),
            text.substring(text.indexOf("`6"), table.ends[1][1])))
        assertEquals(listOf(text.substring(0, text.indexOf("\n\n")), "\$x\$", "\$\$\ny\n\$\$", "![[旅]]"),
            parsed.drawable.map { text.substring(it.start, it.end) })
    }

    @Test fun aCellTellsItsFormulasAndTheCoreDrawsThem() {
        val db = Bridge(InstrumentationRegistry.getInstrumentation().targetContext, "formulas-" + UUID.randomUUID())
        val table = db.parse("| 式 \$a\$ |\n|--|\n| \$\\frac{1}{2}\$ と `\$b\$` |\n", "旅.md").tables.single()
        assertEquals(listOf("a", "\\frac{1}{2}"), table.formulas)
        assertEquals("式 a", table.rows[0][0].text)
        val drawn = db.formulas((table.formulas + "\\nope{").map { FormulaLook(it, false, 40f, 0xFF112233.toInt()) }, 300)
        assertEquals(listOf(true, true, false), drawn.map { it != null })
        assertTrue(drawn[1]!!.bitmap.height > drawn[0]!!.bitmap.height)
    }

    @Test fun aMovedNoteIsFoundByWhatTheIndexKnowsAndADeletedOneIsNot() {
        val db = Bridge(InstrumentationRegistry.getInstrumentation().targetContext, "moved-" + UUID.randomUUID())
        fun write(path: String, text: String) = File(db.vault, path).run { parentFile!!.mkdirs(); writeText(text) }
        for (name in listOf("一", "二", "三")) write("前/$name.md", "# $name\n")
        write("後/三.md", "# 別\n")
        db.run("index")
        assertEquals("前/一.md", db.whereabouts("前/一.md", null))
        for (name in listOf("一", "二")) assertTrue(File(db.vault, "前/$name.md").renameTo(File(db.vault, "後/$name.md")))
        assertEquals("Nobody has read it", "後/一.md", db.whereabouts("前/一.md", null))
        assertEquals("It changed since it was read", "後/二.md", db.whereabouts("前/二.md", Note("前/二.md", "二\n", "0".repeat(64))))
        assertTrue(File(db.vault, "前/三.md").delete())
        assertEquals("Another note has its name there", null, db.whereabouts("前/三.md", null))
    }

    @Test fun dailyNotesKeepTheirContentsAndTemplatesUseTheActiveNoteTitle() {
        val context = InstrumentationRegistry.getInstrumentation().targetContext
        val db = Bridge(context, "daily-" + UUID.randomUUID())
        fun today() = db.obj("dailyNote", "date" to "2026-12-26", "time" to "09:30").note()
        val blank = today()
        assertEquals("2026-12-26.md", blank.path)
        assertEquals("", blank.text)
        val template = "Templates/日誌.md"
        db.obj("save", "path" to template, "version" to "", "text" to "# {{title}}\n{{date}} {{time}}")
        assertEquals(listOf(template), db.list("templateList").strings())
        val body = db.obj("templateText", "path" to template, "title" to Entry(blank.path).title,
            "date" to "2026-12-26", "time" to "09:30").getString("text")
        assertEquals("# 2026-12-26\n2026-12-26 09:30", body)
        db.obj("save", "path" to blank.path, "version" to blank.version, "text" to body)
        assertEquals(body, today().text)
        val chosen = "雛形/朝.md"
        db.obj("save", "path" to chosen, "version" to "", "text" to "朝 {{time}}")
        db.run("createFolder", "path" to "日誌")
        val custom = NoteOptions("日誌", chosen, "雛形", "YYYY/MM/YYYY-MM-DD")
        assertEquals(custom, db.noteOptions(custom))
        assertEquals(custom, db.noteOptions())
        assertEquals(listOf(chosen), db.list("templateList").strings())
        val diary = today()
        assertEquals("日誌/2026/12/2026-12-26.md", diary.path)
        assertEquals("朝 09:30", diary.text)
        db.obj("save", "path" to diary.path, "version" to diary.version, "text" to "追記")
        assertEquals("追記", today().text)
        db.noteOptions(NoteOptions())
        assertEquals(body, today().text)
    }

    @Test fun aNoteBecomesAPdfWithThePicturesThatOnlyAndroidReads() {
        val context = InstrumentationRegistry.getInstrumentation().targetContext
        val db = Bridge(context, "pdf-" + UUID.randomUUID())
        val asked = mutableListOf<String>()
        val pdf = db.exportPdf("", "# 旅の記録\n\n本文 ${'$'}x^2${'$'}\n\n![[写真.heic]]\n\n![[ない.png]]\n", "", "", context.cacheDir) {
            asked += it
            if (it == "写真.heic") Bitmap.createBitmap(4, 4, Bitmap.Config.ARGB_8888) else null
        }
        assertEquals("旅の記録.pdf", pdf.name)
        assertEquals(1, pdf.pages)
        assertEquals("", pdf.unknown)
        assertEquals(setOf("写真.heic", "ない.png"), asked.toSet())
        assertEquals(listOf("ない.png"), pdf.missing)
        assertEquals("%PDF-", String(pdf.file.readBytes(), 0, 5, Charsets.US_ASCII))
    }

    @Test fun onlyLocalMarkdownNamesCanStartANoteFromALink() {
        val context = InstrumentationRegistry.getInstrumentation().targetContext
        val db = Bridge(context, "links-" + UUID.randomUUID())
        fun path(target: String) = db.obj("newLinkPath", "target" to target).opt("path") as? String
        assertEquals("仕事/会議.md", path("仕事/会議"))
        assertEquals("会議.md", path("会議.md"))
        for (unsafe in listOf("../secret", "https://example.org", "資料.pdf", "#見出し")) {
            assertEquals(unsafe, null, path(unsafe))
        }
    }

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

    @Test fun nestedTagsAndGraphOpenTheSameIndexedNotes() {
        val context = InstrumentationRegistry.getInstrumentation().targetContext
        val db = Bridge(context, "links-" + UUID.randomUUID())
        db.obj("save", "path" to "出発.md", "text" to "日程 #旅/東京\n[[東京]]\n", "version" to "")
        db.obj("save", "path" to "東京.md", "text" to "到着", "version" to "")
        db.run("index")
        val tags = db.list("tags", "query" to "旅", "limit" to 500).objects()
        assertEquals(1, tags.single { it.getString("tag") == "旅" }.getInt("count"))
        assertEquals(listOf("出発.md"), db.searchPage("tag:#旅", UUID.randomUUID().toString()).items.map { it.path })
        val graph = NoteGraph.parse(db.obj("graph", "path" to "出発.md", "depth" to 1, "limit" to 100))
        assertEquals(setOf("出発.md", "東京.md"), graph.nodes.map { it.path }.toSet())
        assertTrue(graph.edges.isNotEmpty())
    }

    @Test fun nativeLibraryLoadsAndEditsOnlyAfterApproval() {
        val context = InstrumentationRegistry.getInstrumentation().targetContext
        val db = Bridge(context, "test-" + UUID.randomUUID())
        val path = "仕事/日誌.md"
        val source = "# 日本語 👨🏽‍💻\n・香川\n・讃岐\n"
        val created = db.obj("save", "path" to path, "text" to source, "version" to "").note()
        fun read() = db.obj("read", "path" to path).note()
        val title = db.parse(source, path).outline.single()
        assertEquals(0 to "日本語 👨🏽‍💻", title.start to title.plain)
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

    @Test fun aSecondFileWithTheSameNameGetsANumber() {
        val context = InstrumentationRegistry.getInstrumentation().targetContext
        val db = Bridge(context, "test-" + UUID.randomUUID())
        val bytes = ByteArray(100_000) { it.toByte() }
        val path = db.attach("添付/図.png", bytes.inputStream(), bytes.size.toLong())
        assertEquals("添付/図.png", path)
        assertArrayEquals(bytes, db.vault.resolve(path).readBytes())
        assertEquals(path, db.attach(path, bytes.inputStream()))
        assertEquals("添付/図 2.png", db.attach(path, byteArrayOf(1).inputStream()))
        assertArrayEquals(bytes, db.vault.resolve(path).readBytes())
    }

    @Test fun linkCandidatesAndAttachmentsComeFromTheCore() {
        val context = InstrumentationRegistry.getInstrumentation().targetContext
        val db = Bridge(context, "test-" + UUID.randomUUID())
        fun save(path: String, text: String) {
            db.obj("save", "path" to path, "text" to text, "version" to "")
        }
        save("仕事/会議.md", "---\naliases: [定例]\n---\n# 議題\n")
        save("私用/会議.md", "# 町内会\n")
        save("日記.md", "# 今日\n")
        val names = db.linkCandidates("会議", "日記.md", null)
        assertEquals(listOf("仕事/会議", "私用/会議"), names.map { it.insert })
        assertEquals(listOf("仕事", "私用"), names.map { it.detail })
        assertEquals(listOf("仕事/会議|定例"), db.linkCandidates("定例", "日記.md", null).map { it.insert })
        assertEquals(listOf("仕事/会議#議題"), db.linkCandidates("定例#", "日記.md", null).map { it.insert })
        assertEquals(listOf("#下書き"), db.linkCandidates("#下", "日記.md", "# 今日\n## 下書き\n").map { it.insert })
        assertEquals(listOf("#今日"), db.linkCandidates("#", "日記.md", null).map { it.insert })

        save("旅.md", "#計画/夏休み #計画\n")
        save("宿.md", "#計画\n")
        assertEquals(listOf("計画" to "2", "計画/夏休み" to "1"), db.tagCandidates("今日は #計", "日記.md").map { it.insert to it.detail })
        assertTrue("A complete one leaves Enter alone", db.tagCandidates("#計画", "日記.md").isEmpty())
        assertTrue(db.tagCandidates("[議題](#計", "日記.md").isEmpty())

        val png = byteArrayOf(0x89.toByte(), 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0, 0)
        png.inputStream().use { db.saveAttachment("添付/図.png", "", it, png.size.toLong(), null) }
        val found = db.attachment("図.png|300")
        assertEquals("添付/図.png", found.path)
        assertEquals("png", found.type)
        assertEquals(png.size.toLong(), found.size)
        assertArrayEquals(png, found.file.readBytes())
        assertTrue(found.file.canonicalFile.startsWith(db.vault.canonicalFile))
        assertTrue(runCatching { db.attachment("日記.md") }.isFailure)
        assertTrue(runCatching { db.attachment("ない.pdf") }.isFailure)
        // The provider must cover every Vault file the core can return.
        val shared = androidx.core.content.FileProvider.getUriForFile(context, context.packageName + ".attachments", found.file)
        assertArrayEquals(png, context.contentResolver.openInputStream(shared)!!.use { it.readBytes() })
    }

    @Test fun htmlPagesGetScriptsOnlyForTheAllowedVersionAndSourcesKeepTheirBytes() {
        val context = InstrumentationRegistry.getInstrumentation().targetContext
        val db = Bridge(context, "test-" + UUID.randomUUID())
        val folder = java.io.File(db.vault, "読書/本棚").apply { mkdirs() }
        val html = "<!doctype html>\r\n<link rel=\"stylesheet\" href=\"style.css\">\r\n<p>本棚 📚</p>\r\n<script src=\"main.js\"></script>\r\n"
        java.io.File(folder, "index.html").writeText(html)
        java.io.File(folder, "style.css").writeText("p { color: teal }\n")
        java.io.File(folder, "main.js").writeText("document.title = '動いた'\n")
        assertEquals(listOf("読書/本棚/index.html", "読書/本棚/main.js", "読書/本棚/style.css"), db.sources().sorted())

        val page = db.openPage("読書/本棚/index.html")
        assertEquals("index.html", page.start)
        assertTrue(page.scripts)
        assertEquals(listOf("読書/本棚/index.html", "読書/本棚/main.js", "読書/本棚/style.css"), page.files.sorted())
        // A page gets its scripts once somebody allowed this version, and only where they are asked for.
        assertEquals(listOf(true, false), listOf(page.canGrant, page.granted))
        assertTrue(db.asset(page, "/index.html", scripts = true, shim = true).policy.contains("script-src 'none'"))
        assertTrue(runCatching { db.obj("appPick", "session" to page.session, "path" to "読書記録.md") }.isFailure)
        db.obj("appGrant", "session" to page.session)
        val running = db.asset(page, "/index.html", scripts = true, shim = true)
        assertTrue(running.policy.contains("script-src 'self'"))
        assertTrue(String(running.bytes).startsWith("<!doctype html><script>"))
        db.openPage("読書/本棚/index.html").let { again -> assertTrue(again.granted); db.closePage(again) }

        val served = db.asset(page, "/index.html")
        assertEquals("text/html; charset=utf-8", served.type)
        assertArrayEquals(html.toByteArray(), served.bytes)
        assertTrue(served.policy.contains("script-src 'none'"))
        assertTrue(runCatching { db.asset(page, "/../../%E8%AA%AD%E6%9B%B8%E8%A8%98%E9%8C%B2.md") }.isFailure)
        assertTrue(db.pageCurrent(page))

        // Opening and closing changes nothing. A saved source keeps the line endings of the file.
        val source = db.source("読書/本棚/index.html")
        assertEquals(html.replace("\r\n", "\n"), source.text)
        assertArrayEquals(html.toByteArray(), java.io.File(folder, "index.html").readBytes())
        val saved = db.saveSource(source, source.text.replace("本棚 📚", "本棚 📚 と積読"))
        assertEquals(html.replace("本棚 📚", "本棚 📚 と積読"), java.io.File(folder, "index.html").readText())
        assertTrue(!db.pageCurrent(page))
        db.openPage("読書/本棚/index.html").let { changed -> assertEquals(false, changed.granted); db.closePage(changed) }
        assertTrue(runCatching { db.saveSource(source, "古い版からの保存") }.isFailure)
        assertEquals(saved.text, db.source("読書/本棚/index.html").text)
        db.closePage(page)
        assertTrue(runCatching { db.asset(page, "/index.html") }.isFailure)
    }

    @Test fun renameSuggestsLinkUpdatesThatWaitForApproval() {
        val context = InstrumentationRegistry.getInstrumentation().targetContext
        val db = Bridge(context, "test-" + UUID.randomUUID())
        fun save(path: String, text: String) = db.obj("save", "path" to path, "text" to text, "version" to "").note()
        fun text(path: String) = db.obj("read", "path" to path).note().text
        val base = save("旧名.md", "# 本文\n")
        save("参照A.md", "[[旧名]] を参照\n")
        save("参照B.md", "[[旧名]] も参照\n")
        val renamed = db.obj("rename", "path" to base.path, "version" to base.version, "to" to "新名.md",
            "suggestLinks" to true)
        assertEquals("新名.md", renamed.note().path)
        val suggested = renamed.getJSONArray("proposals").objects().map(::Proposal)
        assertEquals(setOf("参照A.md", "参照B.md"), suggested.map { it.path }.toSet())
        assertEquals("[[旧名]] を参照\n", text("参照A.md"))
        assertEquals(suggested.map { it.id }.toSet(), db.proposals(false).map { it.id }.toSet())
        val first = suggested.first { it.path == "参照A.md" }
        assertEquals(listOf("local" to "[[旧名]] を参照", "remote" to "[[新名]] を参照"),
            Comparison(db.obj("compare", "before" to first.before, "after" to first.after)).rows)
        assertEquals("[[新名]] を参照\n", db.obj("approve", "id" to first.id).note().text)
        db.run("reject", "id" to suggested.first { it.path == "参照B.md" }.id)
        assertTrue(db.proposals(false).isEmpty())
        assertEquals("[[旧名]] も参照\n", text("参照B.md"))
        assertEquals(listOf(first.id), db.proposals(true).map { it.id })
        assertEquals("[[旧名]] を参照\n", db.obj("undo", "id" to first.id).note().text)
        assertTrue(db.proposals(true).isEmpty())
    }
}
