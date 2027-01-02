package app.sanukite

import android.view.KeyEvent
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

    @Test fun placesStayAtTheirWordsWhenEveryMatchIsReplaced() {
        val text = "一 波 二 波 三"
        fun moved(value: String, vararg places: Int) = replaceEvery(text, TextQuery("波"), value, 100, places.toList())
        assertEquals("一 さざ波 二 さざ波 三" to listOf(0, 2, 5, 6, 11, 13), moved("さざ波", 0, 2, 3, 4, 7, 9))
        assertEquals("一  二  三" to listOf(2, 2, 7), moved("", 2, 3, 9))
        val words = replaceEvery("abcd abcd", TextQuery("abcd"), "xy", 100, listOf(1, 3, 4, 7, 9))
        assertEquals("xy xy" to listOf(1, 2, 2, 5, 5), words)
        assertNull(replaceEvery(text, TextQuery("波"), "さざ波", 5, listOf(1)))
    }

    @Test fun aHeadingIsFoundAgainInTheOutlineOfTheNextText() {
        fun outline(vararg titles: String) = titles.mapIndexed { at, title -> Heading(title, title, at * 10) }
        val before = outline("朝", "メモ", "昼", "メモ")
        assertEquals(40, outline("朝", "食事", "メモ", "昼", "メモ").again(before, 3)?.start)
        assertEquals("One of two is left", 10, outline("朝", "メモ", "昼").again(before, 3)?.start)
        assertEquals("It has another name now", 20, outline("朝", "メモ", "昼食", "メモ").again(before, 2)?.start)
        assertNull(outline("朝").again(before, 2))
        assertNull(outline("朝").again(before, 9))
    }

    @Test fun aFileInsideANoteIsNoTextToMeasure() {
        val file = "data:image/png;base64," + "iVBOR/+=".repeat(20_000)
        val text = "前\n![浜]($file)\n<img src=\"$file\"> 後 data: と data:text/plain,短い"
        val found = fileAddresses(text)
        assertEquals(listOf(file, file), found.map { (start, end) -> text.substring(start, end) })
        assertEquals("前\n![浜](data:…)\n<img src=\"data:…\"> 後 data: と data:text/plain,短い", withoutFiles(text))
        assertEquals("Only the part that comes in", 1, fileAddresses(text, 0, 200 + file.length).size)
        "短い文".let { assertSame(it, withoutFiles(it)) }
        assertEquals(LONG_LINE + 1, shownLine("波".repeat(60_000)).length)
        assertEquals("短い行", shownLine("短い行"))
    }

    @Test fun aVeryLongLineHasNoLooksAndTheOthersKeepThem() {
        val text = "**短い**\n" + "波".repeat(60_000) + "\n終"
        val long = longLines(text)
        val line = 7 until 60_007
        fun span(kind: String, start: Int, end: Int) = Span(kind, start, end)
        val marks = listOf(span("strong", 0, 6), span("block", 0, text.length), span("link", 10, 20), span("code", 0, 30),
            span("code", line.last, text.length), span("tag", text.length - 1, text.length))
        assertEquals(listOf(marks[0], marks[1], marks[5]), marks.outside(long))
        assertEquals("A table with such a line is not drawn", listOf(marks[0], marks[5]), marks.outside(long, whole = true))
        assertSame(marks, marks.outside(longLines("短い\n" + "波".repeat(LONG_LINE))))
    }

    @Test fun aKeyThatStillGoesIntoTheNoteBeforeSaysNothingAboutTheOpenOne() {
        val buffer = EditBuffer().apply { load("前のノート") }
        val held = buffer.revision
        assertTrue(buffer.changed(held, 5, 0, 1, 6))
        assertFalse("The view has to follow every change", buffer.changed(held, 6, 0, 1, 7))
        assertTrue(buffer.accept(buffer.revision, "前のノート。", false))
        val before = buffer.revision
        buffer.load("開いたノート")
        val open = buffer.revision
        assertFalse(buffer.changed(before, 6, 0, 1, 7))
        assertTrue("Nothing waits to be read from the view", buffer.captured(open))
        assertEquals("開いたノート", buffer.text)
        assertTrue(buffer.changed(open, 6, 0, 1, 7))
        assertEquals("開いたノート！", buffer.capture(7, "開いたノート！"::substring).join())
    }

    @Test fun theTextsOfTabsFollowTheirNamesAndTheOldestLeaveFirst() {
        val texts = TabTexts(limit = 10)
        texts.shown = "a.md"
        texts.move("a.md", "A/a.md")
        assertEquals("A/a.md", texts.shown)
        texts.keep("a.md", 4, "a")
        texts.keep("b.md", 4, "b")
        texts.move("a.md", "c.md")
        assertNull(texts.take("a.md"))
        texts.keep("d.md", 4, "d")
        assertNull("The one that was shown longest ago", texts.take("b.md"))
        assertEquals("a", texts.take("c.md"))
        assertNull("A text comes back once", texts.take("c.md"))
        texts.keep("long.md", 11, "long")
        assertNull(texts.take("long.md"))
        texts.keep("e.md", 1, "e")
        texts.forget("e.md")
        assertNull(texts.take("e.md"))
    }

    @Test fun thePicturesOfAPageStayWithinItsMemory() {
        val sizes = mapOf("a" to 4, "b" to 4, "c" to 1, "d" to 9)
        assertEquals(listOf("a", "b", "c"), fitting(listOf("a", "b", "c"), 9, sizes::get).toList())
        assertEquals("The nearest first, and a small one in the rest", listOf("b", "c"), fitting(listOf("b", "a", "c"), 5, sizes::get).toList())
        assertEquals("One of unknown size is tried", setOf("a", "new"), fitting(listOf("a", "new", "b"), 5, sizes::get))
        assertEquals(emptySet<String>(), surplus(mapOf("a" to 4, "b" to 4), emptySet(), "b", 8))
        assertEquals(setOf("a"), surplus(mapOf("a" to 4, "b" to 4), setOf("b"), "b", 5))
        assertEquals("Those nearby stay and the new one waits", setOf("b"), surplus(mapOf("a" to 4, "b" to 4), setOf("a", "b"), "b", 5))
        assertEquals(emptySet<String>(), surplus(mapOf("a" to 4), setOf("a"), null, Long.MAX_VALUE))
        // However many are near, looking and loading come to an end.
        val held = LinkedHashMap<String, Int>()
        val known = HashMap<String, Int>()
        val near = List(20) { "$it" }
        var rounds = 0
        while (true) {
            val chosen = fitting(near, 10, known::get)
            val missing = chosen.filter { it !in held }
            if (missing.isEmpty()) break
            assertTrue(++rounds < 5)
            for (target in missing) {
                held[target] = 1 + target.toInt() % 4
                known[target] = 1 + target.toInt() % 4
                held.keys.removeAll(surplus(held, chosen, target, 10))
                assertTrue(held.values.sum() <= 10)
            }
        }
        assertEquals(setOf("0", "1", "2", "3"), held.keys)
    }

    @Test fun aPlaceStaysAtItsWordsWhenAnotherProgramChangesTheText() {
        /** The bar is the place. */
        fun check(before: String, after: String) {
            val (one, two) = before.indexOf('|') to after.indexOf('|')
            assertEquals(after, two, carried(before.replace("|", ""), after.replace("|", ""), listOf(one)).single())
        }
        check("一\n二|番\n三", "新\n一\n二|番\n三")
        check("一\n二|番\n三", "二|番\n三")
        check("一\n二\n三|\n四", "一\n別\n二\n三|\n四 続き")
        check("一\n二 と 三|つ\n四", "零\n一\n二 か と 三|つ\n四\n五")
        check("|一\n二", "|一\n二\n三")
        check("一\n二|", "零\n一\n二|")
        // A line that is gone leaves the place to the one after it.
        check("一\n消え|る\n三", "零\n一\n|三")
        check("一\n消え|る", "零\n一|")
        // Two lines that changed are still these two.
        check("一\n朝 の 海\n夜 の 山|道\n四", "一\n昼 の 海\n今夜 の 山|道\n四\n五")
        assertEquals(listOf(0, 3), carried("abc", "abc", listOf(0, 3)))
        assertEquals(listOf(0, 0), carried("abc", "", listOf(1, 3)))
        val long = List(1000) { "行 $it" }
        val place = long.take(800).sumOf { it.length + 1 }
        val now = long.filterIndexed { at, _ -> at % 7 != 0 }.joinToString("\n")
        assertTrue(now.startsWith("行 800\n", carried(long.joinToString("\n"), now, listOf(place)).single()))
        assertEquals("Other texts of any size end soon", 2, carried("a\n".repeat(9000), "b\n".repeat(9000), listOf(4, 5)).size)
    }

    @Test fun aNoteBeginsBelowItsProperties() {
        assertEquals("---\na: b\n---\n".length, afterProperties("---\na: b\n---\n\n本文"))
        assertEquals("---\na: b\n...".length, afterProperties("---\na: b\n..."))
        assertEquals(listOf(0, 0, 0, 0), listOf("", "本文\n---\n", "---\n一\n", "----\na\n---\n").map(::afterProperties))
    }

    @Test fun aMergedTextStaysUntilItsConflictIsResolved() {
        val texts = mapOf("1" to Merged("海.md", "一"), "2" to Merged("山.md", "二"), "3" to Merged("川.md", "三"))
        val open = listOf("1" to "海.md", "9" to "山.md", "8" to "空.md")
        assertEquals("One that came anew for the file has it as well", mapOf("1" to texts["1"], "9" to texts["2"]), texts.forConflicts(open))
        assertEquals(emptyMap<String, Merged>(), texts.forConflicts(emptyList()))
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

    @Test fun aTagIsCompletedBehindItsSignAndALinkComesFirst() {
        fun typed(text: String) = typedName(text, text.length)
        assertEquals(Typed("計画/夏", tag = true), typed("今日 #計画/夏"))
        assertEquals(Typed("会議#議", tag = false), typed("[[会議#議"))
        for (text in listOf("今日", "#", "# 題", "#計画 続き", "#計画\n", "[[会議]] #")) assertNull(text, typed(text))
        fun taken(before: String, tag: String) = completed(before, before.length, tag)
            ?.let { before.replaceRange(it.start, it.end, it.value) }
        assertEquals("今日 #計画/夏休み", taken("今日 #計", "計画/夏休み"))
        assertEquals("[[会議]]", taken("[[会", "会議"))
        assertNull(taken("計", "計画"))
    }
    @Test fun aListThatWasClosedStaysClosedUntilTheNextLinkOrTag() {
        val refusal = Refusal()
        assertFalse(refusal.holds(3, "計"))
        refusal.close(3)
        assertTrue(refusal.holds(3, "計") && refusal.holds(3, "計画"))
        assertFalse(refusal.holds(20, "計"))
        assertFalse("It was forgotten meanwhile", refusal.holds(3, "計画"))
        refusal.close(3, "計画")
        assertTrue(refusal.holds(3, "計画"))
        assertFalse("A tag can go on below the one that was taken", refusal.holds(3, "計画/"))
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

    @Test fun aVersionIsNamedByItsStateAndItsFirstWords() {
        val dates = java.text.SimpleDateFormat("yyyy", java.util.Locale.ROOT)
        assertEquals("Until 2026", Version("旅.md", "", until = 1_780_000_000).title(dates))
        assertEquals("Earlier version", Version("旅.md", "").title(dates))
        assertEquals("Not saved · 旅", Version("記録/旅.md", "", draft = "id").title(dates))
        assertEquals("# 旅", Version("旅.md", "---\ntags: [a]\n---\n\n# 旅\n本文").start)
        assertEquals("---", Version("旅.md", "---\n続き").start)
        assertEquals("", Version("旅.md", "\n \n").start)
    }

    @Test fun aCommandGetsTheWholeLinesOfTheSelection() {
        fun parts(text: String, from: Int, to: Int) = touchedLines(text, from, to)
        assertEquals(3 to EditLines("- 朝", "", "食"), parts("前\n\n- 朝食\n後", 6, 6))
        assertEquals(0 to EditLines("", "", ""), parts("", 0, 0))
        assertEquals(0 to EditLines("a", "b\nc", "d"), parts("ab\ncd\ne", 1, 4))
        // Whole lines that are selected do not take the one below with them.
        assertEquals(0 to EditLines("", "ab\ncd", ""), parts("ab\ncd\ne", 0, 6))
        assertEquals(6 to EditLines("", "", "e"), parts("ab\ncd\ne", 6, 6))
    }

    @Test fun enterAndTabGetTheBlockAroundTheLine() {
        fun parts(text: String, at: Int) = touchedBlock(text, at, at)
        assertEquals(3 to EditLines("- a\n- ", "", "b\n- c"), parts("前\n\n- a\n- b\n- c\n \n後", 9))
        assertEquals(0 to EditLines("a\n", "", ""), parts("a\n", 2))
        assertEquals(1 to EditLines("", "", "a"), parts("\na", 1))
        assertEquals(0 to EditLines("", "", ""), parts("", 0))
        assertEquals(0 to EditLines("", "", ""), parts("\n\n", 0))
        assertEquals(1 to EditLines("", "", ""), parts("\n\n", 1))
    }

    @Test fun aTableIsHandedOverAsAWholeAndALineWithItsNeighbours() {
        val rows = (1..3000).joinToString("\n") { "| $it | 波 |" }
        val text = "前\n\n| 番号 | 名前 |\n| --- | --- |\n$rows\n\n後"
        val at = text.indexOf("| 1500 |")
        for (edit in TableEdit.entries) {
            val (first, lines) = linesFor(edit.action, text, at, at)
            assertEquals(3, first)
            assertEquals(text.substring(3, text.length - 3), lines.all)
            assertEquals(text.substring(3, at), lines.before)
        }
        fun parts(text: String, from: Int, to: Int = from) = linesFor("lineUp", text, from, to)
        assertEquals(3 to EditLines("b\nc", "", "c\nd"), parts("aa\nb\ncc\nd\ne", 6))
        assertEquals(0 to EditLines("a", "", "\nb"), parts("a\nb\nc", 1))
        assertEquals(2 to EditLines("b\n", "", "c"), parts("a\nb\nc", 4))
        assertEquals(0 to EditLines("", "", ""), parts("", 0))
        assertEquals("Empty lines are lines as well", 1 to EditLines("\n", "", "\n"), parts("a\n\n\n\nb".drop(1), 2))
        assertEquals(0 to EditLines("a\n", "b\nc", "\nd"), parts("a\nb\nc\nd", 2, 6))
        assertEquals(0 to EditLines("", "**", ""), linesFor("bold", "**\nb", 0, 2))
    }

    @Test fun theCaretIsInATableUpToTheEndOfItsLastLine() {
        val parsed = Structure(emptyList(), emptyList(), emptyList(), tables = listOf(NoteTable(5, 20, listOf("left"), emptyList())))
        assertEquals(listOf(false, true, true, false), listOf(4, 5, 20, 21).map(parsed::inTable))
    }

    @Test fun enterAsksTheCoreOnlyInListsAndQuotes() {
        for (line in listOf("- 牛乳", "  * a", "+ x", "9. 九", "\t10) x", "> 引用", "- ", "| a")) assertTrue(line, startsWithMarker(line))
        for (line in listOf("", "   ", "文章", "2026年", "2026", ".", "# 題", "(1)")) assertFalse(line, startsWithMarker(line))
    }

    @Test fun enterAsksTheCoreForAPartOfOneRowThatIsSelected() {
        val text = "前 | 後\n  | a | b |\n| --- | --- |\n- 卵"
        fun asks(from: String, to: String) = enterAsks(text, text.indexOf(from), text.indexOf(to) + to.length)
        assertTrue(asks("a", "a"))
        assertTrue("The whole row", asks("  | a", "b |"))
        assertFalse("Two rows", asks("b |", "| ---"))
        assertFalse("A line break takes the place of other words", asks("前", "前") || asks("卵", "卵"))
        assertTrue(enterAsks(text, text.length, text.length))
        assertTrue("The last line has no end", enterAsks("| a", 2, 3))
        assertFalse(enterAsks("| a", 0, 0))
        assertEquals(listOf(false, true, true, false), listOf(0, 7, 12, text.length).map { inRow(text, it) })
        val quoted = "> > | a | b |"
        assertTrue("In a quote", inRow(quoted, 9) && enterAsks(quoted, 6, 7))
        assertFalse("Words in a quote", inRow("> a | b", 3))
        // Only the parsed text tells a row without a bar at its start.
        val bare = "a | b"
        assertEquals(listOf(true, true, false), listOf(0 to 1, 1 to 1, 0 to 0).map { (from, to) -> enterAsks(bare, from, to) { true } })
        assertFalse(enterAsks(bare, 0, 1) || enterAsks(bare, 1, 1))
        assertEquals("Lists that do not go on leave the cells whole", listOf(true, false),
            listOf(6 to 7, 7 to 7).map { (from, to) -> enterAsks(quoted, from, to, lists = false) })
    }

    @Test fun aLinkInARowKeepsItsCellTogether() {
        fun completed(text: String, insert: String) = text.indexOf('‸').let { at ->
            val plain = text.replace("‸", "")
            completedLink(plain, at, insert)?.let { plain.replaceRange(it.start, it.end, it.value) }
        }
        assertEquals("| [[旅\\|京都]] |", completed("| [[き‸ |", "旅\\|京都"))
        assertEquals("The words of the link stay", "| [[旅\\|古都]] |", completed("| [[き‸\\|古都]] |", "旅\\|京都"))
        assertEquals("| [[旅\\|古都]] |", completed("| [[き‸\\|古都]] |", "旅"))
        assertEquals("[[旅|古都]]", completed("[[き‸|古都]]", "旅|京都"))
        fun words(text: String, part: String) = text.indexOf(part).let { linkWords(text, it, it + part.length) }
        assertEquals("旅\\|京都", words("| 旅|京都 |", "旅|京都"))
        assertEquals("旅\\|京都", words("| 旅\\|京都 |", "旅\\|京都"))
        assertEquals("旅|京都", words("旅|京都", "旅|京都"))
        assertEquals("旅\\|京都", words("> | 旅|京都 |", "旅|京都"))
        assertEquals("旅\\|京都", linkWords("旅|京都 | 宿", 0, 4, row = true))
        assertEquals("[[旅\\|古都]]", completedLink("[[き|古都]] | 宿", 3, "旅", row = true)?.value)
    }

    @Test fun wordsAndCharactersAreCountedWithoutMarksAndLineBreaks() {
        assertEquals(0 to 0, countText(""))
        assertEquals(3 to 15, countText("one, two\nthree 😀"))
        assertEquals(1 to 3, countText("# a"))
    }

    @Test fun twoClicksMarkTheWordUnderThePointer() {
        assertEquals(4..8, wordAt("one three\nfive", 4))
        assertEquals(4..8, wordAt("one three\nfive", 6))
        assertEquals("Behind its last letter", 4..8, wordAt("one three\nfive", 9))
        assertEquals(10..13, wordAt("one three\nfive", 10))
        assertNull(wordAt("a  -  b", 3))
        assertNull(wordAt("", 0))
    }

    @Test fun aFenceKeepsWhatIsInItAsWords() {
        val text = "前\n```sh\nx\n~~~\n```\n後\n~~~\n\n開いたまま"
        for (place in listOf("```sh", "x\n", "~~~\n```", "```\n後", "~~~\n\n", "\n開", "まま"))
            assertTrue(place, inFence(text, text.indexOf(place) + 1))
        for (place in listOf("前", "後")) assertFalse(place, inFence(text, text.indexOf(place)))
        assertFalse(inFence("", 0) || inFence("``二``", 3) || inFence("```二``` 三\n四", 11))
    }

    @Test fun codeTakesWordsAlsoBehindItsLastLetter() {
        val text = "文 `a b` 文\n\n```\nx\n```\n後"
        val block = text.indexOf("```")
        val end = text.lastIndexOf("```") + 3
        val inline = text.indexOf("`a") to text.indexOf("b`") + 2
        val structure = Structure(listOf(Span("code", inline.first, inline.second), Span("code", block, end)), emptyList(), emptyList(),
            drawn = listOf(Span("block", block, end)))
        for (place in listOf(inline.first + 1, inline.second - 1, text.indexOf("x"), text.indexOf("x") + 1, end))
            assertTrue("$place", structure.takesCode(text, place))
        for (place in listOf(0, inline.first, inline.second, text.length - 1, text.length))
            assertFalse("$place", structure.takesCode(text, place))
    }

    @Test fun anAddressIsOneOnlyWhenItStandsAlone() {
        assertTrue(addressAlone("https://example.com/a?b=c") && addressAlone(" http://e.com\n") && addressAlone("mailto:a@e.com"))
        assertFalse(addressAlone("https://e.com と") || addressAlone("file:///etc") || addressAlone("言葉") || addressAlone(""))
    }

    @Test fun theKeysForTheGraphTheOutlineAndPlainWordsStay() {
        assertEquals(Shortcut.GRAPH, KeyTable().find(Chord(KeyEvent.KEYCODE_G, ctrl = true)))
        assertEquals(Shortcut.OUTLINE, KeyTable().find(Chord(KeyEvent.KEYCODE_O, ctrl = true, shift = true)))
        assertFalse("The system pastes with these", PASTE_PLAIN.assignable)
        assertTrue(shortcutLines(KeyTable()).any { it.label == "Paste as plain text" && it.keys == "Ctrl+Shift+V" && it.shortcut == null })
    }

    @Test fun onlyLettersThatAreStillChosenHoldATapBack() {
        assertTrue(converts("きょう") && converts("kyoう") && converts("한"))
        assertFalse(converts("today") || converts("don’t") || converts("naïve") || converts(""))
    }

    private fun keys(shortcut: Shortcut, table: KeyTable = KeyTable()) = table.of(shortcut).joinToString(" / ")

    @Test fun everyShortcutHasKeysOfItsOwn() {
        val all = Shortcut.entries.flatMap { it.usual }
        assertEquals(all.distinct(), all)
        for (chord in all) assertTrue("$chord", chord.assignable && "null" !in "$chord")
        assertEquals("Ctrl+Alt+1", keys(Shortcut.HEADING1))
        assertEquals("Ctrl+Shift+Tab / Ctrl+Page Up", keys(Shortcut.PREVIOUS_TAB))
        assertEquals("Alt+←", keys(Shortcut.BACK))
        assertEquals("Alt+↑", keys(Shortcut.LINE_UP))
        assertEquals("Shift+F3", keys(Shortcut.PREVIOUS_MATCH))
        val table = KeyTable()
        val help = shortcutLines(table)
        assertTrue(help.any { it.label == "New note" && it.keys == "Ctrl+N" })
        assertTrue(help.any { it.label == "Toggle task" && it.keys == "Ctrl+Enter / Ctrl+L" })
        assertEquals(help.size, help.map { it.label }.toSet().size)
        for (entry in Shortcut.entries) for (chord in entry.usual) assertEquals(entry, table.find(chord))
        assertNull(table.find(Chord(KeyEvent.KEYCODE_E)))
        for (shift in listOf(true, false)) for (code in listOf(KeyEvent.KEYCODE_EQUALS, KeyEvent.KEYCODE_PLUS, KeyEvent.KEYCODE_NUMPAD_ADD))
            assertEquals(Shortcut.LARGER, table.find(Chord(code, ctrl = true, shift = shift)))
    }

    @Test fun changedKeysTakeThePlaceOfTheUsualOnesAndAreKept() {
        val free = Chord(KeyEvent.KEYCODE_J, ctrl = true)
        val table = KeyTable().with(Shortcut.NEXT_TAB, free).with(Shortcut.GRAPH, null)
        for (now in listOf(table, KeyTable.load(table.save()))) {
            assertEquals(Shortcut.NEXT_TAB, now.find(free))
            assertNull(now.find(Chord(KeyEvent.KEYCODE_TAB, ctrl = true)))
            assertNull(now.find(Chord(KeyEvent.KEYCODE_G, ctrl = true)))
            assertEquals("", keys(Shortcut.GRAPH, now))
            assertTrue(now.changed(Shortcut.GRAPH) && !now.changed(Shortcut.NEW))
            // What a command gave up is free for another one, and then keeps it from coming back.
            assertEquals(Shortcut.NEXT_TAB, now.holder(listOf(free), Shortcut.NEW))
            assertNull(now.holder(Shortcut.GRAPH.usual, Shortcut.NEW))
            assertEquals(Shortcut.NEW, now.with(Shortcut.NEW, Shortcut.GRAPH.usual[1]).holder(Shortcut.GRAPH.usual, Shortcut.GRAPH))
            assertEquals("Ctrl+G / Ctrl+Shift+G", keys(Shortcut.GRAPH, now.without(Shortcut.GRAPH)))
        }
        val again = KeyTable().with(Shortcut.NEW, free).with(Shortcut.NEW, Shortcut.NEW.usual.single())
        assertEquals("", again.save())
        assertEquals("NEW=", KeyTable.load("NEW=;LATER=29:4096;FIND=;;FIND=x:1;SAVE=29:4096;OPEN").without(Shortcut.FIND).save())
        for (chord in listOf(Chord(KeyEvent.KEYCODE_A), Chord(KeyEvent.KEYCODE_V, ctrl = true), Chord(KeyEvent.KEYCODE_3, ctrl = true),
            Chord(KeyEvent.KEYCODE_F10, shift = true), Chord(KeyEvent.KEYCODE_ENTER), Chord(KeyEvent.KEYCODE_TAB, alt = true),
            Chord(KeyEvent.KEYCODE_SPACE, ctrl = true))) assertFalse("$chord", chord.assignable)
    }

    @Test fun searchWrapsSkipsOverlappingMatchesAndRespectsCase() {
        val body = "aAaAあAa"
        assertEquals(TextMatch(2, 2, 3, 0, 5, 4), findText(body, TextQuery("aa"), 1))
        assertEquals(TextMatch(0, 1, 3, 5, 2, 2), findText(body, TextQuery("aa"), 6))
        assertNull(findText(body, TextQuery("aa", matchCase = true), 0))
        assertEquals(TextMatch(4, 1, 1, 4, 4, 5), findText(body, TextQuery("あ", matchCase = true), 0))
        assertNull(findText(body, TextQuery(""), 0))
        assertNull("Half of a character", findText("a😀", TextQuery("\uDE00"), 0))
    }

    @Test fun wholeWordsEndAtLettersOfEveryScript() {
        val body = "note notes _note note\u0301 Note, 𠮷note"
        assertEquals(TextMatch(0, 1, 2, 23, 23, 4), findText(body, TextQuery("note", words = true), 0))
        assertEquals(1, findText(body, TextQuery("note", matchCase = true, words = true), 0)!!.count)
        assertEquals(6, findText(body, TextQuery("NOTE"), 0)!!.count)
    }

    @Test fun anExpressionFindsLinesAndPutsItsGroupsIntoTheReplacement() {
        val body = "- 牛乳 2\n- 卵 10\n"
        val query = TextQuery("^- (\\S+) (?<count>\\d+)$", regex = true)
        assertEquals(TextMatch(7, 2, 2, 0, 0, 13), findText(body, query, 3))
        assertEquals("2: 牛乳 $3 ${'$'}{x} $ - 牛乳 2 $", replacementAt(body, query, 0, "${'$'}{count}: $1 $3 ${'$'}{x} $ $& $$"))
        assertNull(replacementAt(body, query, 1, "x"))
        assertEquals("牛乳\n卵\n", replaceEvery(body, query, "$1", 100))
        assertEquals("A price is $1", replaceEvery("A price is x", TextQuery("X"), "$1", 100))
        assertNull(replaceEvery(body, query, "$1", 4))
        // An empty match is a place. It does not hold the search.
        assertEquals("> a\n> b", replaceEvery("a\nb", TextQuery("^", regex = true), "> ", 100))
        assertEquals(TextMatch(2, 2, 2, 0, 0, 2), findText("a\nb", TextQuery("^", regex = true), 1))
        assertEquals("Invalid regex", kotlinx.coroutines.runBlocking { searchText { findText("a", TextQuery("(", regex = true), 0) } }.problem)
    }

    @Test fun substitutedNamesAreNotInterpretedAsPlaceholders() {
        assertEquals("Close {1}.md", tr("Close {0}", "{1}.md"))
    }
}

class ReadingTest {
    private fun at(text: String, part: String) = text.indexOf(part).let { it to it + part.length }
    private fun span(kind: String, text: String, part: String) = at(text, part).let { Span(kind, it.first, it.second) }

    @Test fun marksCoverWholeLinesAndLeaveTablesAlone() {
        val text = "- [x] 済み\n  続き\n\n| **a** |\n|--|\n| b |\n"
        val table = at(text, "| **a** |\n|--|\n| b |")
        val marks = readingMarks(text,
            listOf(span("item1", text, "- [x] 済み\n  続き"), span("task", text, "[x]"), span("continued", text, "  続き"),
                span("strong", text, "**a**")),
            listOf(span("hidden", text, "- "), span("hidden", text, "**")), emptyList(),
            listOf(NoteTable(table.first, table.second, listOf("left"), emptyList())))
        fun of(kind: String) = marks.filter { it.kind == kind }.map { text.substring(it.start, it.end) }
        assertEquals(listOf("- [x] 済み"), of("hang"))
        assertEquals(listOf("[x]"), of("checked"))
        assertEquals(listOf("  続き"), of("continued"))
        assertEquals(listOf("- "), of("hidden"))
        assertEquals(emptyList<String>(), of("strong"))
        assertEquals(listOf(true, false, false, false, false), listOf("strong", "item3", "bullet", "block", "code-name").map(::inlineStyle))
    }

    /** The marks of a note with properties and marked words, as the core tells them. */
    private val properties = "---\ntitle: 朝\ntags:\n  - 海\n---\n# 題 ==印==\n\n```rust\nlet a\n```\n- [ ] 一\n  - ![[次]]\n"
    private val propertySpans = at(properties, "---\ntitle: 朝\ntags:\n  - 海\n---").let { (start, end) ->
        listOf("code", "block", "properties").map { Span(it, start, end) } } + listOf(span("property", properties, "title"),
        span("property", properties, "tags"), span("heading1", properties, "# 題 ==印=="), span("mark", properties, "==印=="),
        span("code", properties, "```rust\nlet a\n```"), span("block", properties, "```rust\nlet a\n```"), span("code-keyword", properties, "let"),
        span("item1", properties, "- [ ] 一\n  - ![[次]]"), span("task", properties, "[ ]"), span("item2", properties, "  - ![[次]]"),
        properties.indexOf("- !").let { Span("bullet", it, it + 1) }, span("link", properties, "![[次]]"))
    private val propertyHidden = listOf(Span("hidden", 0, 3), properties.indexOf("\n# ").let { Span("hidden", it - 3, it) },
        span("hidden", properties, "# "), span("hidden", properties, "=="), properties.indexOf("==\n").let { Span("hidden", it, it + 2) },
        span("hidden", properties, "```rust"), properties.indexOf("```\n").let { Span("hidden", it, it + 3) }, span("hidden", properties, "- [").let { Span("hidden", it.start, it.end - 1) },
        properties.indexOf("  - !").let { Span("hidden", it, it + 2) })
    private val propertyLink = listOf(at(properties, "![[次]]").let { NoteLink("次", it.first, it.second) })

    @Test fun propertiesAreNoBlockOfCode() {
        for (live in listOf(false, true)) {
            val marks = if (live) liveMarks(properties, propertySpans, propertyHidden, propertyLink)
                else readingMarks(properties, propertySpans, propertyHidden, propertyLink, emptyList())
            fun of(kind: String) = marks.filter { it.kind == kind }.map { properties.substring(it.start, it.end) }
            assertEquals(listOf("```rust\nlet a\n```") to listOf("```rust\nlet a\n```"), of("block") to of("mono"))
            assertEquals("Its words have no ground of their own", emptyList<String>(), of("code"))
            assertEquals("The fences are the edges of the ground", listOf("```rust") to listOf("```"), of("fence") to of("fence-end"))
            assertEquals(listOf("title", "tags"), of("property"))
            assertEquals(listOf("==印=="), of("mark"))
            // The first dashes go, and the last ones are the line below.
            assertEquals(listOf("---"), of("rule"))
            assertEquals("They leave no empty line in the live preview either", listOf("---"), of("spent"))
            assertEquals(false, marks.any { it.kind == "hidden" && it.start == 0 })
        }
        assertEquals(listOf(true, false, false), listOf("mark", "property", "properties").map(::inlineStyle))
    }

    @Test fun linksInPropertiesLookAndLeadLikeOthers() {
        val text = "---\nup:\n  - \"[[年|今年]]\"\nsite: \"https://a.b\"\n---\n文\n"
        val whole = at(text, "---\nup:\n  - \"[[年|今年]]\"\nsite: \"https://a.b\"\n---")
        val spans = listOf("code", "block", "properties").map { Span(it, whole.first, whole.second) } +
            listOf(span("property", text, "up"), text.indexOf("- ").let { Span("bullet", it, it + 1) }, span("link", text, "[[年|今年]]"),
                span("property", text, "site"), span("link", text, "https://a.b"))
        val hidden = listOf(Span("hidden", 0, 3), span("hidden", text, "\"[[年|"), span("hidden", text, "]]\""),
            text.indexOf("\"https").let { Span("hidden", it, it + 1) }, text.indexOf("b\"").let { Span("hidden", it + 1, it + 2) },
            Span("hidden", whole.second - 3, whole.second))
        val note = at(text, "[[年|今年]]").let { NoteLink("年", it.first, it.second) }
        val web = at(text, "https://a.b").let { NoteLink("https://a.b", it.first, it.second) }
        for (marks in listOf(readingMarks(text, spans, hidden, listOf(note, web), emptyList()), liveMarks(text, spans, hidden, listOf(note, web)))) {
            fun of(kind: String) = marks.filter { it.kind == kind }.map { text.substring(it.start, it.end) }
            assertEquals(listOf("[[年|今年]]", "https://a.b"), of("link"))
            assertEquals(listOf("[[年|今年]]", "https://a.b"), of("underline"))
            assertEquals(listOf("-"), of("bullet"))
            assertTrue(of("hidden").containsAll(listOf("\"[[年|", "]]\"", "\"")))
        }
        val parsed = Structure(emptyList(), emptyList(), emptyList(), targets = listOf(note), web = listOf(web))
        assertEquals("年", parsed.destinations.at(text.indexOf("今年"))?.target)
        assertEquals("https://a.b", parsed.addresses.at(text.indexOf("a.b"))?.target)
    }

    @Test fun marksAtTheStartOfAHeadingAreNoLineBelowIt() {
        val text = "==見== だ\n---\n"
        val marks = liveMarks(text, listOf(span("heading2", text, "==見== だ\n---"), span("mark", text, "==見==")),
            listOf(Span("hidden", 0, 2), Span("hidden", 3, 5), span("hidden", text, "---")), emptyList())
        assertEquals(listOf(Span("hidden", 0, 2), Span("hidden", 3, 5)), marks.filter { it.kind == "hidden" })
    }

    @Test fun anEmbeddedNoteShowsNoMarks() {
        val reading = readingMarks(properties, propertySpans, propertyHidden, propertyLink, emptyList(),
            listOf(embed(properties, "![[次]]", "次")))
        val shown = excerpt(properties, Structure(emptyList(), emptyList(), emptyList(), targets = propertyLink, reading = reading))
        assertEquals("題 印\n\nlet a\n[ ] 一\n- 次", shown.text)
        fun of(kind: String) = shown.marks.filter { it.kind == kind }.map { shown.text.substring(it.start, it.end) }
        assertEquals(listOf("題 印") to listOf("印"), of("heading1") to of("mark"))
        assertEquals(listOf("let a\n") to listOf("let"), of("block") to of("code-keyword"))
        assertEquals(listOf("[ ]") to listOf("-"), of("unchecked") to of("bullet"))
        assertEquals("A note inside it stays a link", listOf("次") to listOf("次"), of("link") to of("underline"))
        assertEquals(emptyList<String>(), of("hidden") + of("property") + of("rule") + of("spent"))
    }

    @Test fun aFormulaInAnEmbeddedNoteLooksLikeCodeWithoutItsSigns() {
        val text = "前 \$x^2\$ と\n$$\na_b\n$$\n> $$\n> c\n> d\n> $$\n$$ e $$ \$5"
        val math = listOf("\$x^2\$", "$$\na_b\n$$", "$$\n> c\n> d\n> $$", "$$ e $$").map { source ->
            at(text, source).let { Formula(it.first, it.second, true, true, 0, "") } }
        val quote = text.indexOf("> $$")
        val hidden = Regex("(?m)^> ").findAll(text).map { Span("hidden", it.range.first, it.range.last + 1) }.toList()
        val shown = excerpt(text, Structure(emptyList(), emptyList(), emptyList(), math = math,
            reading = hidden + Span("inset", quote, text.indexOf("\n$$ e"))))
        assertEquals("前 x^2 と\na_b\nc\nd\n e  \$5", shown.text)
        assertEquals(listOf("x^2", "a_b", "c\nd", " e "), shown.marks.filter { it.kind == "code" }.map { shown.text.substring(it.start, it.end) })
        assertEquals("Each has a place for its picture", listOf("x^2", "a_b", "c\nd", " e "), shown.math.map { shown.text.substring(it.start, it.end) })
        assertEquals("A quote is narrower", listOf(300, 268), listOf(0, 2).map { shown.roomAt(shown.math[it].start, 300, 2f) })
    }

    @Test fun aLongVersionStartsWithItsFirstLines() {
        assertEquals(null, beginning("一\n二\n", lines = 2))
        assertEquals(null, beginning("", lines = 2))
        assertEquals("一\n二", beginning("一\n二\n三", lines = 2))
        assertEquals("abc", beginning("abcdef", letters = 3))
        assertEquals("No half of a letter", "a", beginning("a🌸b", letters = 2))
    }

    @Test fun onlyTheFormulasThatAnEmbeddedNoteShowsAreDrawn() {
        fun math(text: String) = Regex("\\$\\w+\\$").findAll(text).mapIndexed { level, it ->
            Formula(it.range.first, it.range.last + 1, level % 2 == 0, true, level % 7, it.value.trim('$')) }.toList()
        fun shown(text: String) = excerpt(text, Structure(emptyList(), emptyList(), emptyList(), math = math(text)))
        val lines = shown((1..40).joinToString("\n") { "\$a$it\$" }).math
        assertEquals((1..16).map { "a$it" }, lines.map { it.tex })
        assertEquals(math("\$x\$ \$y\$").map { listOf(it.display, it.alone, it.heading, it.tex) },
            shown("\$x\$ \$y\$").math.map { listOf(it.display, it.alone, it.heading, it.tex) })
        assertEquals(MOST_CELL_FORMULAS, shown("\$z\$ ".repeat(300)).math.size)
    }

    @Test fun aTableStaysWholeInAnEmbeddedNote() {
        val text = "\n**前**\n| **a** |\n|--|\n| ![[b]] |\n"
        val place = at(text, "| **a** |\n|--|\n| ![[b]] |")
        val tables = listOf(NoteTable(place.first, place.second, listOf("left"), listOf(listOf(TableCell("a")), listOf(TableCell("b")))))
        val links = listOf(at(text, "![[b]]").let { NoteLink("b", it.first, it.second) })
        val hidden = listOf(1 to 3, 4 to 6, text.indexOf("**a").let { it to it + 2 }).map { Span("hidden", it.first, it.second) }
        val shown = excerpt(text, Structure(emptyList(), emptyList(), emptyList(), targets = links, tables = tables,
            reading = readingMarks(text, emptyList(), hidden, links, tables)))
        assertEquals("前\n| **a** |\n|--|\n| ![[b]] |", shown.text)
        assertEquals(listOf("| **a** |", "|--|", "| ![[b]] |"), tableLines(shown.text, shown.tables.single()).map { shown.text.substring(it) })
    }

    /** What the core says of a source that embeds something, with the name in it that a person reads. */
    private fun embed(text: String, source: String, name: String): Embed {
        val start = text.indexOf(source)
        val at = start + source.lastIndexOf(name)
        return Embed(start, start + source.length, at, at + name.length)
    }

    @Test fun aPictureInsideAnEmbeddedNoteIsItsName() {
        for ((source, name) in listOf("![[次#今週|先]]" to "先", "![[海.png|200]]" to "海.png", "![絵](a.png)" to "絵", "![](b.png)" to "b.png")) {
            val text = "前${source}後"
            val target = if ("png" in source) "a.png" else "次"
            val reading = readingMarks(text, emptyList(), emptyList(), listOf(NoteLink(target, 1, 1 + source.length)), emptyList(), listOf(embed(text, source, name)))
            assertEquals(source, "前${name}後", excerpt(text, Structure(emptyList(), emptyList(), emptyList(), reading = reading)).text)
        }
    }

    @Test fun whatIsEmbeddedStandsAsItsNameAndOnlyAPictureCanBeMissing() {
        val text = "![[海.png|200]] ![[報告.pdf]]\n"
        val links = listOf("![[海.png|200]]" to "海.png", "![[報告.pdf]]" to "報告.pdf").map { (source, target) ->
            at(text, source).let { NoteLink(target, it.first, it.second) } }
        val embeds = listOf(embed(text, "![[海.png|200]]", "海.png"), embed(text, "![[報告.pdf]]", "報告.pdf"))
        for (marks in listOf(readingMarks(text, emptyList(), emptyList(), links, emptyList(), embeds),
            liveMarks(text, emptyList(), emptyList(), links, embeds))) {
            fun of(kind: String) = marks.filter { it.kind == kind }.map { text.substring(it.start, it.end) }
            assertEquals(listOf("![[", "![[", "]]"), of("hidden"))
            assertEquals(listOf("|200]]"), of("tail"))
        }
    }

    @Test fun aCommentIsLeftOutOfWhatIsReadAndMutedWhereItIsWritten() {
        val text = "海 %%山%% と\n%%\n中\n\n次\n%%\n終\n"
        val block = at(text, "%%\n中\n\n次\n%%\n")
        val spans = listOf(span("comment", text, "%%山%%"), Span("comment", block.first, block.second - 1))
        val reading = readingMarks(text, spans, emptyList(), emptyList(), emptyList(), comments = listOf(spans[0], Span("comment", block.first, block.second)))
        fun of(kind: String) = reading.filter { it.kind == kind }.map { text.substring(it.start, it.end) }
        assertEquals(listOf("%%山%%", "%%", "中", "次", "%%"), of("hidden"))
        assertEquals("Its lines have no height, the empty one neither", listOf("%%\n中\n\n次\n%%\n"), of("gone"))
        assertEquals(emptyList<String>(), of("comment"))
        assertEquals("海  と\n終", excerpt(text, Structure(emptyList(), emptyList(), emptyList(), reading = reading)).text)
        assertEquals(spans, liveMarks(text, spans, emptyList(), emptyList()))
    }

    @Test fun theNameOfACharacterIsReadAsTheCharacter() {
        val text = "海&amp;山 **&#10;** &lt;"
        val names = listOf(letterMark("&", 1, 6), letterMark("\n", text.indexOf("&#"), text.indexOf(";*") + 1),
            letterMark("<", text.indexOf("&lt"), text.length))
        assertEquals("No line ends inside a name", listOf("&", " ", "<"), names.map { lettersOf(it.kind) })
        assertNull(lettersOf("hidden"))
        val hidden = listOf(Span("hidden", 8, 10), Span("hidden", 15, 17))
        val reading = readingMarks(text, listOf(Span("strong", 8, 17)), hidden, emptyList(), emptyList()) + names
        val shown = excerpt(text, Structure(emptyList(), emptyList(), emptyList(), reading = reading.sortedBy { it.start }))
        assertEquals("海&山   <", shown.text)
        assertEquals(listOf(Span("strong", 4, 5)), shown.marks)
    }

    @Test fun aCalloutFoldsUntilTheCaretReachesItOrSomeoneOpensIt() {
        val text = "前\n> [!tip]- 題\n> 一\n>\n> > [!note]+\n> > 二\n\n> [!tip]- 題\n> 三"
        fun body(part: String, closed: Boolean) = at(text, part).let { Triple(it.first, it.second, closed) }
        val folds = foldsOf(text, listOf(body("> 一\n>\n> > [!note]+\n> > 二\n", true), body("> > 二\n", false), body("> 三", true)))
        assertEquals(listOf("> [!tip]- 題", "> > [!note]+", "> [!tip]- 題"), folds.map { text.substring(it.title, it.start - 1) })
        assertEquals(listOf("[!", "[!", "[!"), folds.map { text.substring(it.sign, it.sign + 2) })
        assertEquals("Two of the same title are not the same one", 3, folds.map { it.key }.toSet().size)
        assertEquals(setOf(folds[0], folds[2]), folds.shut(emptyMap()))
        val inside = text.indexOf("二")
        assertEquals(setOf(folds[2]), folds.shut(emptyMap(), inside, inside))
        assertEquals("The title opens it as well", setOf(folds[2]), folds.shut(emptyMap(), folds[0].title, folds[0].title))
        assertEquals("The empty line below does not", setOf(folds[0], folds[2]), folds.shut(emptyMap(), folds[0].end, folds[0].end))
        assertEquals(setOf(folds[0]), folds.shut(emptyMap(), text.length, text.length))
        val turned = mapOf(folds[0].key to false, folds[1].key to true)
        assertEquals(setOf(folds[1], folds[2]), folds.shut(turned))
        // A text before it does not change which one it is.
        val more = foldsOf("新\n$text", listOf(body("> 三", true).let { Triple(it.first + 2, it.second + 2, true) }))
        assertEquals("0 > [!tip]- 題", more.single().key)
        assertEquals(listOf("gone", "hidden", "hidden", "hidden", "hidden"), goneMarks(text, folds[0].start, folds[0].end).map { it.kind })
    }

    @Test fun theNameOfAKindStandsWithACapitalLetterForATitle() {
        val text = "> [!tip]\n> 本文\n"
        for (marks in listOf(readingMarks(text, listOf(span("titlecase", text, "tip")), emptyList(), emptyList(), emptyList()),
            liveMarks(text, listOf(span("titlecase", text, "tip")), emptyList(), emptyList())))
            assertEquals(listOf(Span("capital", 4, 5)), marks)
    }

    @Test fun theOutlineMarksThePartAroundAPlace() {
        val outline = listOf(Heading("**一**", "一", 5), Heading("二", "二", 20))
        assertEquals(listOf(-1, 0, 0, 1, 1), listOf(4, 5, 19, 20, 99).map(outline::around))
        assertEquals(-1, emptyList<Heading>().around(3))
        val short = listOf(4, 10, 20).map { Heading("", "", it) }
        assertEquals("The first one on a page that cannot move", listOf(0, 0, 0), listOf(0, 7, 30).map { short.onFirstPage(30, it) })
        assertEquals("The one that someone went to", 2, short.onFirstPage(30, 20))
        assertEquals("What cannot be seen", listOf(0, -1, -1), listOf(short.onFirstPage(15, 20), short.onFirstPage(3, 0), emptyList<Heading>().onFirstPage(3, 0)))
    }

    @Test fun aLargeNoteWaitsForAPauseAndAsLongAsReadingItTakes() {
        assertTrue(readingPause(true, 5000) <= 16)
        assertEquals(listOf(90L, 600L, 1000L), listOf(10L, 300L, 9000L).map { readingPause(false, it) })
    }

    @Test fun aCalloutHasItsColourAndNoQuotation() {
        val text = "> [!tip] 名\n> 本文\n> > [!bug] 中\n\n> 引用\n"
        val marks = readingMarks(text, listOf(
            Span("quote", 0, text.indexOf("\n\n")), Span("callout-teal", 0, text.indexOf("\n\n")), span("callout-title", text, "名"),
            span("callout-red", text, "> > [!bug] 中"), span("quote", text, "> [!bug] 中"), span("callout-title", text, "中"), span("quote", text, "> 引用")),
            emptyList(), emptyList(), emptyList())
        fun of(kind: String) = marks.filter { it.kind == kind }.map { text.substring(it.start, it.end) }
        assertEquals(listOf("> [!tip] 名\n> 本文\n> > [!bug] 中"), of("callout0-teal"))
        assertEquals(listOf("> > [!bug] 中"), of("callout1-red"))
        assertEquals(listOf("名") to listOf("中"), of("title-teal") to of("title-red"))
        assertEquals(listOf("> 引用"), of("quote"))
        assertEquals(3, of("inset").size)
        assertEquals(false, inlineStyle("callout-teal"))
    }

    @Test fun livePreviewLeavesOutTheMarksButNotWhatTheySay() {
        val text = "# **題**\n\n> - [x] 済み\n  - 項目\n\n[[旅|表示]] [^1]\n\n> [!tip] 名\n\n題\n==\n"
        val quote = text.indexOf("> - ")
        val callout = text.indexOf("> [!tip]")
        val note = text.indexOf("[^1]")
        val link = at(text, "[[旅|表示]]").let { NoteLink("旅", it.first, it.second) }
        val marks = liveMarks(text,
            listOf(span("heading1", text, "# **題**"), span("strong", text, "**題**"), Span("quote", quote, text.indexOf("\n  - ")),
                span("task", text, "[x]"), span("item1", text, "  - 項目"), Span("bullet", text.indexOf("- 項目"), text.indexOf("- 項目") + 1),
                Span("link", link.start, link.end), Span("footnote", note, note + 4), Span("quote", callout, callout + 10),
                Span("callout-teal", callout, callout + 10), Span("callout-title", callout + 9, callout + 10), span("heading1", text, "題\n==")),
            listOf(Span("hidden", 0, 4), Span("hidden", 5, 7), Span("hidden", quote, quote + 4),
                Span("hidden", text.indexOf("  - "), text.indexOf("- 項目")), Span("hidden", link.start, link.start + 4),
                Span("hidden", link.end - 2, link.end), Span("hidden", note, note + 2), Span("hidden", note + 3, note + 4),
                Span("hidden", callout, callout + 9), span("hidden", text, "==")), listOf(link))
        fun of(kind: String) = marks.filter { it.kind == kind }.map { text.substring(it.start, it.end) }
        assertEquals(listOf("# **", "**", "> ", "[[旅|", "]]", "[^", "]", "> [!tip] "), of("hidden"))
        assertEquals(listOf("- ") to listOf("[x]"), of("lead") to of("checked"))
        assertEquals(listOf("-") to listOf("[[旅|表示]]"), of("bullet") to of("underline"))
        assertEquals(listOf("> - [x] 済み", "> [!tip] 名"), of("inset"))
        assertEquals(emptyList<String>(), of("item1") + of("callout-title"))
        // A callout keeps its ground and its title, and its words are no quotation.
        assertEquals(listOf("> [!tip] 名") to listOf("名"), of("callout0-teal") to of("title-teal"))
        assertEquals(listOf("[^1]") to listOf("> - [x] 済み"), of("footnote") to of("quote"))
        assertEquals(marks.sortedBy { it.start }, marks)
    }

    @Test fun livePreviewColoursTheCodeOfABlock() {
        val text = "```rust\nlet a\n```\n"
        val marks = liveMarks(text, listOf(span("block", text, "```rust\nlet a\n```"), span("code-keyword", text, "let")),
            listOf(span("hidden", text, "```rust")), emptyList())
        assertEquals(listOf("block", "fence", "code-keyword"), marks.map { it.kind })
    }

    @Test fun onlyAFenceAloneOnItsLineBecomesTheEdgeOfTheGround() {
        fun fences(text: String, block: String, vararg hidden: Span): List<Pair<String, String>> {
            val spans = listOf(span("code", text, block), span("block", text, block))
            val both = listOf(readingMarks(text, spans, hidden.toList(), emptyList(), emptyList()), liveMarks(text, spans, hidden.toList(), emptyList()))
                .map { marks -> marks.filter { it.kind.startsWith("fence") }.map { it.kind to text.substring(it.start, it.end) } }
            assertEquals("The same in both views", both[0], both[1])
            return both[0]
        }
        val quote = "> ~~~\n> a\n> ~~~\n"
        val edges = Regex("(?m)^> (~~~)?").findAll(quote).map { Span("hidden", it.range.first, it.range.last + 1) }.toList()
        assertEquals("The mark of a quote can come with it", listOf("fence" to "> ~~~", "fence-end" to "> ~~~"),
            fences(quote, "~~~\n> a\n> ~~~", *edges.toTypedArray()))
        val item = "- ```\n  a\n  ```\n"
        assertEquals("The bullet keeps its line", listOf("fence-end" to "```"), fences(item, "```\n  a\n  ```", Span("hidden", 2, 5),
            item.lastIndexOf("```").let { Span("hidden", it, it + 3) }))
        assertEquals("Code without fences has none", emptyList<Any>(), fences("前\n\n    a\n", "    a", Span("hidden", 3, 7)))
        assertEquals("One that is just begun", listOf("fence" to "```"), fences("```", "```", Span("hidden", 0, 3)))
        val word = "`a`\n"
        assertEquals("Words in a line keep their ground", listOf("code"),
            readingMarks(word, listOf(span("code", word, "`a`")), emptyList(), emptyList(), emptyList()).map { it.kind })
    }

    @Test fun theFencesOfABlockShowTogether() {
        val text = "前\n```\na\nb\n```\n後\n"
        val block = at(text, "```\na\nb\n```")
        val marks = MarkIndex(listOf(Span("block", block.first, block.second)))
        fun around(part: String) = at(text, part).let { marks.codeAround(text, it.first, it.second) }
        assertEquals(List(2) { block.first..block.second }, listOf("a", "b").map(::around))
        assertEquals(listOf(0..1, text.indexOf("後").let { it..it + 1 }), listOf("前", "後").map(::around))
        assertEquals("A selection that reaches into it", 0..block.second, marks.codeAround(text, 0, block.first + 1))
        val begun = "```\na\n\n"
        val open = Span("block", 0, 5)
        fun below(vararg spans: Span) = MarkIndex(spans.toList()).codeAround(begun, begun.length, begun.length)
        assertEquals("One that goes on with an empty line", 0..begun.length, below(open))
        assertEquals("Not below one that is closed", begun.length..begun.length, below(open, Span("fence-end", 4, 5)))
    }

    @Test fun wordsBehindAFormulaKeepTheirLine() {
        assertEquals(listOf(true, true, true, false), listOf("b$" to 2, "b$ \n後" to 2, "b$\n" to 2, "b$ 後" to 2).map { endsLine(it.first, it.second) })
    }

    @Test fun aLineOfASourceGivesWayToWhatIsDrawn() {
        assertEquals("The line under the heading of a table", listOf(0, 0), listOf(1f, 1.5f).map { askedFor(0, it) })
        for (spacing in 10..22) for (height in 1..200) {
            val asked = askedFor(height, spacing / 10f)
            val all = asked + (asked * (spacing / 10f - 1) + .5f).toInt()
            assertTrue("$height at $spacing", all in height..height + 2)
        }
    }

    @Test fun codeCanBeReadOnItsGround() {
        fun part(color: Int, at: Int) = color shr at and 0xFF
        fun light(color: Int) = listOf(16 to .2126, 8 to .7152, 0 to .0722).sumOf { (at, share) ->
            val value = part(color, at) / 255.0
            share * if (value <= .04045) value / 12.92 else Math.pow((value + .055) / 1.055, 2.4)
        }
        fun over(ground: Int, page: Int) = listOf(16, 8, 0).fold(0) { all, at ->
            val share = (ground ushr 24) / 255.0
            all or ((part(ground, at) * share + part(page, at) * (1 - share)).toInt() shl at)
        }
        for ((dark, page) in listOf(false to 0xFFFEFC, true to 0x1A1E21)) for (block in listOf(false, true)) {
            val ground = light(over(codeGround(dark, block), page))
            for (kind in listOf("keyword", "string", "comment", "number", "name", "added", "removed")) {
                val ink = light(codeColor("code-$kind", dark)!!)
                val contrast = (maxOf(ink, ground) + .05) / (minOf(ink, ground) + .05)
                assertTrue("$kind dark=$dark block=$block: $contrast", contrast >= 4.5)
            }
        }
    }

    @Test fun theOutlineMovesInBelowTheHighestHeading() {
        fun steps(vararg levels: Int) = levels.map { Heading("", "", 0, it) }.steps()
        assertEquals(listOf(0, 1, 1, 2), steps(1, 2, 2, 3))
        assertEquals("A note that begins below the first level", listOf(1, 0), steps(3, 2))
        assertEquals("No more than three steps", listOf(0, 3), steps(1, 6))
        assertEquals(emptyList<Int>(), steps())
    }

    /** What stands between two bars: the blocks of the live preview, each with the lines or the words that open it. */
    private fun drawn(text: String, tables: List<NoteTable> = emptyList(), math: List<Formula> = emptyList(), vararg links: Pair<String, String>) =
        liveBlocks(text, tables, math, links.map { (source, target) -> at(text, source).let { NoteLink(target, it.first, it.second) } })

    @Test fun theReadingViewShowsEveryPictureAndNoteOutsideOfTables() {
        val names = (1..70).map { if (it % 2 == 0) "図$it.png" else "旅$it" }
        val cells = "| ![[表.png]] |\n|--|\n"
        val text = cells + names.joinToString("\n") { if (it == "図2.png") "文 ![[$it|40]] と" else "![[$it]]" } + "\n[[図2.png]] ![[題.html]]"
        fun link(source: String, target: String) = at(text, source).let { NoteLink(target, it.first, it.second) }
        val links = listOf(link("![[表.png]]", "表.png")) +
            names.map { link(if (it == "図2.png") "![[$it|40]]" else "![[$it]]", it) } +
            link("[[図2.png]]", "図2.png") + link("![[題.html]]", "題.html")
        val shown = readingBlocks(text, links, listOf(NoteTable(0, cells.length - 1, listOf("left"), emptyList())))
        assertEquals("None of them stops after some", names, shown.map { (it.item as NoteLink).target })
        assertEquals(names.map { !it.endsWith(".png") }, shown.map { it.note })
        assertEquals(listOf(40), shown.mapNotNull { it.width })
        // Beside words, only the link itself gives way.
        assertEquals("![[図2.png|40]]", shown.first { !it.note }.let { text.substring(it.start, it.end) })
    }

    @Test fun aBlockIsDrawnUntilTheSelectionReachesItsLines() {
        val text = "前\n![[浜.png]]\n文 ![[浜.png|40]] と \$x\$\n> ![[旅]]\n末"
        val formula = at(text, "\$x\$").let { Formula(it.first, it.second, false, false, 0, "x") }
        val blocks = drawn(text, math = listOf(formula), links = arrayOf("![[浜.png]]" to "浜.png", "![[浜.png|40]]" to "浜.png", "![[旅]]" to "旅"))
        val view = Structure(emptyList(), emptyList(), emptyList(), drawable = blocks)
        fun open(first: Int, last: Int = first) = view.touched(text, first, last).map { text.substring(it.start, it.end) }
        assertEquals(4, blocks.size)
        assertEquals(listOf(null, 40), blocks.filter { it.item is NoteLink && !it.note }.map { it.width })
        assertEquals(emptyList<String>(), open(0) + open(1) + open(text.length))
        // A picture alone on its line opens from everywhere in it.
        assertEquals(listOf("![[浜.png]]"), open(2))
        assertEquals(listOf("![[浜.png]]"), open(text.indexOf("\n文")))
        // Inside a sentence, only what the caret touches opens.
        val line = text.indexOf("文")
        assertEquals(emptyList<String>(), open(line) + open(line + 1))
        assertEquals(listOf("![[浜.png|40]]"), open(line + 2))
        assertEquals(listOf("![[浜.png|40]]"), open(text.indexOf(" と")))
        assertEquals(listOf("\$x\$"), open(formula.end))
        // A note covers the mark of the quote around it.
        assertEquals(listOf("> ![[旅]]"), open(text.indexOf("旅")))
        assertEquals(4, open(0, text.length).size)
        assertEquals(blocks[0], view.blockAt(blocks[0].start))
        assertNull(view.blockAt(blocks[0].start + 1))
    }

    @Test fun onlyWhatCanBeDrawnIsABlock() {
        val text = "![[旅]] の話\n![[浜.svg]]\n![[表.pdf]]\n[[浜.png]]\n![[頁.html]]\n![絵](図.jpg)"
        val blocks = drawn(text, links = arrayOf("![[旅]]" to "旅", "![[浜.svg]]" to "浜.svg", "![[表.pdf]]" to "表.pdf",
            "[[浜.png]]" to "浜.png", "![[頁.html]]" to "頁.html", "![絵](図.jpg)" to "図.jpg"))
        assertEquals(listOf("![絵](図.jpg)"), blocks.map { text.substring(it.start, it.end) })
    }

    private fun table(text: String, from: String, rows: List<List<String>>): NoteTable {
        val start = text.indexOf(from)
        var at = start
        val ends = rows.map { row -> row.map { cell -> at = text.indexOf(cell, at) + cell.length; at } }
        return NoteTable(start, at + 2, listOf("left", "left"), rows.map { row -> row.map { TableCell(it) } }, ends)
    }

    @Test fun aTapOnATableGoesToTheEndOfItsCell() {
        val text = "> | a | b |\n> |--|--|\n> | cc | d |\n後"
        val block = drawn(text, listOf(table(text, "| a", listOf(listOf("a", "b"), listOf("cc", "d"))))).single()
        fun tap(row: Int?, column: Int) = text.substring(0, block.start + block.caretFor(row, column))
        assertEquals("> | a | b |\n> |--|--|\n> | cc | d |", text.substring(block.start, block.end))
        assertTrue(tap(0, 0).endsWith("| a"))
        assertTrue(tap(1, 0).endsWith("| cc"))
        assertTrue(tap(1, 1).endsWith("| d"))
        assertTrue("A short row has no such cell", tap(1, 5).endsWith("| d"))
        assertTrue("The line under the heading", tap(null, 0).endsWith("| d |"))
        assertEquals(listOf(true, true, false), listOf(0, text.indexOf("後") - 1, text.indexOf("後")).map { block.opens(it, it) })
        // The same table further down keeps its drawing, one with another word gets a new one.
        val moved = drawn("前\n$text", listOf(table("前\n$text", "| a", listOf(listOf("a", "b"), listOf("cc", "d"))))).single()
        val other = drawn(text, listOf(table(text.replace("cc", "ce"), "| a", listOf(listOf("a", "b"), listOf("ce", "d"))))).single()
        assertTrue(block.same(moved) && !block.same(other))
    }

    @Test fun aTableStaysSourceWhereItWouldBeTooLargeOrCrooked() {
        val text = "- | a | b |\n  | - | - |\n  | c | d |"
        val rows = listOf(listOf("a", "b"), listOf("c", "d"))
        assertEquals(0, drawn(text, listOf(table(text, "| a", rows))).size)
        val large = NoteTable(0, 9, listOf("left", "left"), List(MOST_CELLS / 2 + 1) { emptyList() })
        assertEquals(0, drawn("| a | b |", listOf(large)).size)
        assertEquals(1, drawn("| a | b |", listOf(NoteTable(0, 9, large.align, large.rows.drop(1)))).size)
        // What stands in a table is a part of it.
        val picture = "| ![[浜.png]] | b |\n|--|--|"
        assertEquals(1, drawn(picture, listOf(NoteTable(0, picture.length, large.align, emptyList())), links = arrayOf("![[浜.png]]" to "浜.png")).size)
    }

    @Test fun aFormulaOnSeveralLinesIsOneBlock() {
        val text = "> 前\n> \$\$\n> x\n> \$\$\n後"
        val formula = Formula(text.indexOf('$'), text.lastIndexOf('$') + 1, true, true, 0, "x")
        val block = drawn(text, math = listOf(formula)).single()
        assertEquals(listOf("> \$\$", "> x", "> \$\$"), tableLines(text, block).map { text.substring(it) })
        assertTrue(block.opens(text.indexOf('x'), text.indexOf('x')) && !block.opens(1, 1))
        assertEquals(formula.end, block.start + block.caretFor())
    }

    @Test fun onlyTheLinkedWordsOfACellAreALink() {
        val pieces = listOf(CellPiece("観察日誌", emptyList(), target = "観察日誌"), CellPiece("を", emptyList()),
            CellPiece("表", listOf("strong"), web = "https://example.com/"))
        assertEquals(listOf("観察日誌", "観察日誌", null, "https://example.com/", null),
            listOf(0, 3, 4, 5, 6).map { at -> pieces.pieceAt(at)?.takeIf { it.leads }?.let { it.target ?: it.web } })
        assertNull(pieces.pieceAt(-1))
        assertEquals(listOf(4, 6, 6), listOf(endOfCell("| 場所 |  |", 1, 5), endOfCell("a |   |", 3, 6), endOfCell("|  あ い  ", 1, 8)))
    }

    @Test fun aTableKnowsTheFormulasInItsCells() {
        fun cell(vararg pieces: CellPiece) = TableCell(pieces.joinToString("") { it.text }, pieces.toList())
        fun formula(tex: String) = CellPiece(tex, listOf("code", "math"))
        fun table(rows: List<List<TableCell>>) = NoteTable(0, 9, listOf("left", "left"), rows)
        val rows = listOf(listOf(cell(CellPiece("式 ", emptyList()), formula("x")), TableCell("x")),
            listOf(cell(formula("y"), CellPiece("y", listOf("code"))), cell(formula("x"))))
        assertEquals(listOf("x", "y"), table(rows).formulas)
        assertEquals(listOf("x", "y", "0"), Excerpt("", emptyList(), listOf(table(rows), table(listOf(listOf(cell(formula("x")), cell(formula("0"))))))).formulas)
        assertEquals("The rest of a very large table stays code", MOST_CELL_FORMULAS, table(List(500) { listOf(cell(formula("$it"))) }).formulas.size)
    }

    @Test fun aMarkerShowsOnlyWhereTheCaretTouchesIt() {
        val text = "- a\n- [ ] b\n"
        val view = Structure(emptyList(), emptyList(), emptyList(), drawn = listOf(Span("bullet", 0, 1), Span("lead", 4, 6), Span("unchecked", 6, 9)))
        assertEquals(listOf(0, 0, -1, -1), (0..3).map(view::markerAt))
        assertEquals(listOf(6, 6, 6, 6, 6, 6, -1), (4..10).map(view::markerAt))
        assertEquals("b", text.substring(10, 11))
    }

    @Test fun aPictureTakesTheWidthThatItsLinkNames() {
        assertEquals(200, pictureWidth("![[添付/図.png|200]]"))
        assertEquals(200, pictureWidth("![[図.png|200x100]]"))
        assertEquals(64, pictureWidth("![題|名| 64](図.png)"))
        for (link in listOf("![[図.png]]", "![[図.png|説明]]", "![[図.png|0]]", "![題](a|20.png)", "![200](図.png)"))
            assertEquals(link, null, pictureWidth(link))
    }

    @Test fun aLineHasRoomForItsFormula() {
        // The view gives the space it adds to the part below the baseline.
        val (top, bottom) = lineAround(30, 12, 20, 6, 1.5f)
        assertEquals(30, top)
        assertEquals(true, (top + bottom) * 1.5f - top >= 12)
        assertEquals(20 to 6, lineAround(10, 2, 20, 6, 1.5f))
    }

    @Test fun everyRowOfATableStaysOnItsLine() {
        val text = "前\n| a |\n|--|\n| b |\n後"
        val table = NoteTable(2, text.indexOf("\n後"), listOf("left"), emptyList())
        assertEquals(listOf("| a |", "|--|", "| b |"), tableLines(text, table).map { text.substring(it) })
    }

    @Test fun theWidestColumnsWrapFirst() {
        assertEquals(listOf(50, 60), fitColumns(listOf(50, 60), 200, 40))
        val fitted = fitColumns(listOf(50, 400, 300), 300, 40)
        assertEquals(50, fitted[0])
        assertEquals(true, fitted.sum() <= 300 && fitted[1] == fitted[2])
        assertEquals(true, fitColumns(List(12) { 90 }, 300, 60).sum() <= 300)
        // Where the table becomes smaller as a whole instead, a column stays wide enough to read.
        assertEquals(List(12) { 60 }, fitColumns(List(12) { 90 }, 300, 60, share = false))
    }
}

class SharedNoteTest {
    @Test fun aSharedPageBecomesALink() {
        assertEquals("[\\[速報\\] 会議の 記録](<https://example.com/a(b)>)",
            sharedNote("[速報] 会議の\n記録", "https://example.com/a(b)"))
        assertEquals("https://example.com/", sharedNote(null, " https://example.com/ "))
        assertEquals("題名\n\n一行目\n二行目", sharedNote("題名", "一行目\r\n二行目\n"))
        assertEquals("題名と本文", sharedNote("題名", "題名と本文"))
        assertEquals("題名", sharedNote("題名", null))
        assertEquals("", sharedNote(null, "  "))
        assertEquals(listOf("題名\n\n# 朝", "# 昼"), sharedTexts("題名", listOf("# 朝", "", "# 昼")))
        assertEquals(listOf("# 朝", "# 昼"), sharedTexts("", listOf("# 朝", "# 昼")))
        assertEquals(listOf("題名"), sharedTexts("題名", emptyList()))
        assertEquals(emptyList<String>(), sharedTexts("", listOf(" ")))
    }

    @Test fun theNextSuggestionFollowsTheOnesThatWereDecided() {
        val ids = listOf("a", "b", "c")
        assertEquals("c", nextToReview(ids, setOf("a", "b"), "b"))
        assertEquals("a", nextToReview(ids, setOf("b", "c"), "b"))
        assertEquals("One that waits stays open", "c", nextToReview(ids, setOf("a"), "c"))
        assertEquals("b", nextToReview(ids, setOf("a"), null))
        assertEquals("a", nextToReview(ids, ids.toSet(), "a"))
    }

    @Test fun aDroppedLinkStandsBesideTheOneUnderIt() {
        val links = listOf(NoteLink("a", 2, 12), NoteLink("b", 20, 40), NoteLink("c", 21, 29))
        for (at in listOf(0, 2, 12, 15, 20, 40)) assertEquals(at, besideLinks(at, links))
        assertEquals(2, besideLinks(5, links))
        assertEquals(12, besideLinks(7, links))
        assertEquals("A picture that is the name of a link", 20, besideLinks(28, links))
        assertEquals(40, besideLinks(35, links))
    }

    @Test fun theWordsOfASharedFileBecomeTheNote() {
        assertTrue(holdsWords("メモ.txt", "text/plain") && holdsWords(null, "text/markdown"))
        assertTrue("A type that the other app does not know", holdsWords("メモ.MD", "application/octet-stream"))
        assertFalse(holdsWords("写真.png", "text/plain") || holdsWords("資料.pdf", null) || holdsWords("箱.zip", "application/zip"))
        assertEquals("一行目\n\n  二行目\n三行目", sharedWords("\uFEFF一行目\r\n\r\n  二行目\r三行目\r\n".toByteArray()))
        assertEquals("", sharedWords(ByteArray(0)))
        val refusal = runCatching { sharedWords("日本".toByteArray(charset("Shift_JIS"))) }.exceptionOrNull()
        assertEquals("This file is not UTF-8 text.", refusal?.message)
    }

    @Test fun aSharedFileGetsANameThatEverySystemCanStore() {
        val stamp = "2026-12-31 101112-013"
        assertEquals("写真 $stamp.jpg", sharedFileName("写真.jpg", "jpg", stamp))
        assertEquals("a-b-c $stamp.png", sharedFileName("a/b:c.png", "png", stamp))
        assertEquals("$stamp.pdf", sharedFileName(null, "pdf", stamp))
        assertEquals("$stamp.pdf", sharedFileName("...pdf", "pdf", stamp))
        assertEquals("a-b- $stamp.gif", sharedFileName("a|b].gif", "gif", stamp))
        assertEquals(60, sharedFileName("長".repeat(90) + ".png", "png", "").substringBefore(' ').length)
    }

    @Test fun aPickedFileKeepsItsNameAndANumberedPictureGetsItsTime() {
        val stamp = "2026-12-31 101112"
        assertEquals("資料.pdf", attachmentName("資料.PDF", "pdf", stamp))
        assertEquals("A link can hold it", "a-b-c-d-e-f.pdf", attachmentName("a#b^c[d]e|f.pdf", "pdf", stamp))
        assertEquals("2026.pdf", attachmentName("2026.pdf", "pdf", stamp))
        assertEquals("Picture $stamp.jpg", attachmentName("1000000033.jpg", "jpg", stamp))
        assertEquals("Picture $stamp.png", attachmentName(null, "png", stamp))
        assertEquals("File $stamp.mp3", attachmentName("..mp3", "mp3", stamp))
        assertEquals("pdf", attachmentType("資料.PDF", null))
        assertEquals("jpg", attachmentType("写真", "image/jpeg"))
        assertEquals("heic", attachmentType(null, "image/heic"))
    }
}
