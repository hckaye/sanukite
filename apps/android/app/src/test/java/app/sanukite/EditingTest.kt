package app.sanukite

import org.junit.Assert.*
import org.junit.Test

class EditingTest {
    @Test fun longJapaneseCompositionOnlyReadsTheChangedText() {
        val paragraph = "資料 👨🏽‍💻 e\u0301\n".repeat(24_000)
        val original = paragraph + "かな" + paragraph
        val buffer = EditBuffer().apply { load(original) }
        val native = StringBuilder(original)
        for (replacement in listOf("か", "かな", "仮名", "仮名📎")) {
            val count = native.length - 2 * paragraph.length
            native.replace(paragraph.length, paragraph.length + count, replacement)
            buffer.changed(paragraph.length, count, replacement.length, native.length)
        }
        val captured = buffer.capture(native.length) { start, end ->
            assertEquals(paragraph.length, start)
            assertEquals("仮名📎".length, end - start)
            native.substring(start, end)
        }
        assertTrue(buffer.accept(captured.revision, captured.join(), true))
        assertEquals(native.toString(), buffer.text)
        assertTrue(buffer.composing)
        assertTrue(buffer.accept(captured.revision, buffer.text, false))
        assertFalse(buffer.composing)
    }

    @Test fun delayedCaptureCannotReplaceLaterKeystrokesOrAnExternalReload() {
        val buffer = EditBuffer().apply { load("alpha") }
        buffer.changed(1, 0, 1, 6)
        val first = buffer.capture(6, "a!lpha"::substring)
        buffer.changed(5, 1, 1, 6)
        assertFalse(buffer.captured(first.revision))
        assertFalse(buffer.captured(buffer.revision))
        assertFalse(buffer.accept(first.revision, first.join(), false))
        val second = buffer.capture(6, "a!lph?"::substring)
        assertEquals("a!lph?", second.join())
        buffer.load("別の版")
        assertFalse(buffer.accept(second.revision, second.join(), false))
        assertEquals("別の版", buffer.text)
    }

    @Test fun undoPasteAndDisjointReplacementsRetainBothUntouchedEnds() {
        val buffer = EditBuffer().apply { load("0123456789") }
        buffer.changed(3, 4, 0, 6)
        buffer.changed(3, 0, 4, 10)
        buffer.changed(7, 1, 3, 12)
        buffer.changed(0, 2, 1, 11)
        assertEquals("A23456abc89", buffer.capture(11, "A23456abc89"::substring).join())
        buffer.changed(0, 11, 0, 0)
        assertEquals("", buffer.capture(0, ""::substring).join())
    }

    @Test fun aLongEnclosingBlockAndNestedMarksSurviveWindowQueries() {
        val lines = List(20_000) { Span("strong", it * 50, it * 50 + 20) }
        val quote = Span("quote", 5, 999_990)
        val task = Span("task", 900_012, 900_015)
        val marks = MarkIndex(lines + quote + task)
        val visible = mutableListOf<Span>()
        marks.forEach(899_970, 900_050) { visible += it }
        assertEquals(listOf(quote, lines[18_000], task), visible)
        assertEquals(task, marks.at(900_013) { it.kind == "task" })
        assertNull(marks.at(900_015) { it.kind == "task" })
    }

    @Test fun linkQueryStopsAtCharactersTheCoreRefuses() {
        val text = "前文 [[讃岐#見出"
        assertEquals("讃岐#見出", linkQuery(text, text.length))
        assertEquals("", linkQuery("[[", 2))
        assertEquals("讃", linkQuery(text, text.indexOf('岐')))
        assertNull(linkQuery("[[完了]] 続き", 9))
        assertNull(linkQuery("[[名前|別", 6))
        assertNull(linkQuery("[[一行目\n二行目", 9))
        assertNull(linkQuery("リンクなし", 3))
        assertNull(linkQuery("[[" + "あ".repeat(100), 102))
        assertNull(linkQuery("[[a", 9))
    }

    @Test fun onlySupportedAttachmentTargetsLeaveTheNoteResolver() {
        assertEquals("png", linkExtension("添付/図.PNG|300"))
        assertEquals("pdf", linkExtension("資料.pdf#page=2"))
        assertEquals("", linkExtension("フォルダ.v2/ノート"))
        assertTrue(attachmentLink("添付/図.PNG|300"))
        assertTrue(attachmentLink("録音.m4a"))
        assertFalse(attachmentLink("v1.2 メモ"))
        assertFalse(attachmentLink("ノート.md"))
        assertFalse(attachmentLink("ノート#見出し.png"))
        assertEquals("video/x-matroska", mediaType("mkv"))
        assertNull(mediaType("html"))
        assertTrue(PREVIEW_IMAGES.all { mediaType(it)!!.startsWith("image/") })
    }

    @Test fun linksToHtmlAppsAndSourcesResolveByPathFolderOrName() {
        val all = listOf("読書/本棚/index.html", "読書/本棚/main.js", "読書/style.css", "別/本棚/index.html", "設定.json")
        assertEquals(listOf("設定.json"), sourceTargets("設定.json", "読書/読書記録.md", all))
        assertEquals(listOf("読書/本棚/index.html"), sourceTargets("本棚/index.html|表示", "読書/読書記録.md", all))
        assertEquals(listOf("読書/本棚/index.html"), sourceTargets("/読書/本棚/index.html#top", "メモ.md", all))
        assertEquals(listOf("読書/本棚/index.html", "別/本棚/index.html"), sourceTargets("index.html", "メモ.md", all))
        assertEquals(listOf("読書/本棚/index.html"), sourceTargets("./読書/本棚/index.html#top", "メモ.md", all))
        assertEquals(emptyList<String>(), sourceTargets("./本棚/index.html", "読書/読書記録.md", all))
        assertEquals(emptyList<String>(), sourceTargets("無い.css", "メモ.md", all))
        assertEquals(emptyList<String>(), sourceTargets("読書/本棚/index", "メモ.md", all))
        assertTrue(pageFile("本棚/INDEX.HTM"))
        assertFalse(pageFile("本棚/main.js"))
        assertFalse(attachmentLink("本棚/index.html"))
    }

    @Test fun pageAddressesEscapeEverySegmentAndSplitTheMediaType() {
        assertEquals("https://ab12.sanukite-app.invalid/%E6%9C%AC%E6%A3%9A/a%20b%23c%3F.html",
            pageAddress("ab12.sanukite-app.invalid", "本棚/a b#c?.html"))
        assertEquals("https://h/index.html", pageAddress("h", "index.html"))
        assertEquals("text/html" to "utf-8", contentType("text/html; charset=utf-8"))
        assertEquals("image/png" to null, contentType("image/png"))
    }

    @Test fun proposalDiffShowsOnlyTheReplacedLines() {
        val before = "# 題\n[[旧名]] を参照\n末尾\n"
        val after = "# 題\n[[新名]] を参照\n末尾\n"
        assertEquals("2 行目からの置換\n\n− [[旧名]] を参照\n+ [[新名]] を参照\n", replacement(before, after))
        assertEquals("1 行目からの置換\n\n+ 追加\n", replacement("同じ", "追加\n同じ"))
        assertEquals("2 行目からの置換\n\n− 削除\n", replacement("同じ\n削除\n", "同じ\n"))
        val long = replacement("a\n".repeat(5_000), "b\n".repeat(5_000), limit = 200)
        assertTrue(long.endsWith("…（以下省略）") && long.length < 260)
    }
}
