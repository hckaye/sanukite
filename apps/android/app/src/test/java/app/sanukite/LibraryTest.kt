package app.sanukite

import org.junit.Assert.assertEquals
import org.junit.Test

class LibraryTest {
    @Test fun foldersComeFirstAndKeepTheOrderOfTheCore() {
        val folders = listOf("A", "A plans", "A/empty")
        val notes = listOf(Hit("A/読書.md"), Hit("A plans/今月.md"), Hit("00.md"))
        val library = Library(notes, folders)
        assertEquals(listOf("A", "A/empty", "A/読書.md", "A plans", "A plans/今月.md", "00.md"),
            library.visible(emptySet()).map { it.path })
        assertEquals(listOf("A", "A plans", "A plans/今月.md", "00.md"),
            library.visible(setOf("A")).map { it.path })
        assertEquals(listOf("A plans", "A", "00.md"),
            Library(notes.reversed(), folders.reversed()).visible(folders.toSet()).map { it.path })
    }

    @Test fun attachmentsStandAmongTheNotesOrAreCounted() {
        val folders = listOf("絵", "文", "文/図")
        val files = listOf("a.png", "絵/b.PNG", "絵/c.mp3", "文/d.md", "文/e#1.pdf", "文/図/f.svg").map { Hit(it) }
        assertEquals(listOf("絵", "絵/b.PNG", "絵/c.mp3", "文", "文/図", "文/図/f.svg", "文/d.md", "文/e#1.pdf", "a.png"),
            Library(files, folders, attachments = true).visible(emptySet()).map { it.path })
        val hidden = Library(files, folders)
        assertEquals(listOf("絵", "絵/", "文", "文/図", "文/図/", "文/d.md"), hidden.visible(emptySet()).map { it.path })
        assertEquals(listOf(2, 1), hidden.visible(emptySet()).filter { it.hidden > 0 }.map { it.hidden })
        assertEquals("The line goes with the folder", listOf("絵", "文", "文/図", "文/図/", "文/d.md"),
            hidden.visible(setOf("絵")).map { it.path })
        assertEquals("b.PNG", Entry("絵/b.PNG").title)
        assertEquals("絵", Entry("絵/").parent)
    }

    @Test fun aFileKeepsItsEndingAndANoteGetsItsOwn() {
        assertEquals("絵/海.PNG", filePath("絵/海", "絵/浜.PNG"))
        assertEquals("絵/海.png", filePath("絵/海.png", "絵/浜.PNG"))
        assertEquals("絵/海.jpg.PNG", filePath("絵/海.jpg", "絵/浜.PNG"))
        assertEquals("絵/2026.12.png", filePath("絵/2026.12", "絵/浜.png"))
        assertEquals("朝.png.md", filePath("朝.png", "夜.md"))
        assertEquals("朝.md", filePath("朝", "夜.md"))
        assertEquals("![[絵/海 1.png]]", linkTo("絵/海 1.png"))
        assertEquals("[[./日誌/朝]]", linkTo("日誌/朝.md"))
    }

    @Test fun aMoveSaysWhatBecameOfTheLinks() {
        assertEquals("Renamed to 昼.", movedNotice("日誌/朝.md", "日誌/昼.md", false, 0))
        assertEquals("Renamed “昼” and updated links in 1 note.", movedNotice("日誌/朝.md", "日誌/昼.md", false, 1))
        assertEquals("Renamed “記録” and updated links in 12 notes.", movedNotice("日誌", "記録", true, 12))
        assertEquals("Moved “朝” and updated links in 2 notes.", movedNotice("日誌/朝.md", "朝.md", false, 2))
        assertEquals("Moved “海.mp4” and updated links in 1 note.", movedNotice("海.mp4", "動画/海.mp4", false, 1))
        assertEquals("Moved to the top of the vault.", movedNotice("日誌/朝.md", "朝.md", false, 0))
        assertEquals("Moved to 保管.", movedNotice("日誌", "保管/日誌", true, 0))
    }

    @Test fun onlyALinkToAnotherNoteOffersANewTab() {
        assertEquals(listOf("朝", "日誌/朝#昼", "v1.2"),
            listOf("朝", "日誌/朝#昼", "v1.2", "#昼", "海.png", "動画/海.mp4", "アプリ/index.html").filter(::opensNote))
    }

    @Test fun aFolderSaysWhatGoesWithIt() {
        val back = " You can bring it back with “Restore deleted notes”."
        assertEquals("3 notes, 2 other files and 1 folder inside go with it.$back", FolderContents(3, 2, 1).warning())
        assertEquals("1 note and 2 folders inside go with it.$back", FolderContents(1, 0, 2).warning())
        assertEquals("1 other file inside goes with it.$back", FolderContents(0, 1, 0).warning())
        assertEquals("4 notes inside go with it.$back", FolderContents(4, 0, 0).warning())
        assertEquals(true to "", FolderContents(0, 0, 0).run { empty to warning() })
    }

    @Test fun aDeletedFileStandsOnceUnderTheFolderThatBringsItBack() {
        val (late, early) = DeletedFolder("2", "旅", 2, 20) to DeletedFolder("1", "旅", 1, 10)
        val inner = DeletedFolder("0", "旅/写真", 1, 5)
        val files = listOf("旅/計画.md", "旅/写真/海.png", "旅行.md", "旅/表.xlsx").byFolder(listOf(late, early, inner))
        assertEquals(mapOf(late to listOf("旅/計画.md", "旅/表.xlsx"), inner to listOf("旅/写真/海.png"), null to listOf("旅行.md")), files)
        assertEquals("A file that is no note keeps its ending", "表.xlsx", Entry("旅/表.xlsx").title)
        assertEquals("計画", Entry("旅/計画.md").title)
    }

    @Test fun aFolderMoveOnlyChangesDescendantPaths() {
        assertEquals("B/C/朝.md", movedPath("A/C/朝.md", "A", "B", true))
        assertEquals("A plans/朝.md", movedPath("A plans/朝.md", "A", "B", true))
        assertEquals("A.md", movedPath("A.md", "A", "B", true))
        assertEquals("A/朝.MD", notePath(childPath("A", "朝.MD")))
    }

    @Test fun anEarlierPathNeverLeadsToAnotherNote() {
        val paths = EarlierPaths()
        fun of(vararg names: String) = names.map(paths::of)
        paths.add("草稿.md", "A/朝.md")
        paths.add("A/朝.md", "B/朝.md")
        assertEquals("Both names of the one note", listOf("B/朝.md", "B/朝.md", "夜.md"), of("草稿.md", "A/朝.md", "夜.md"))
        paths.changed { movedPath(it, "B", "C", true) }
        assertEquals(listOf("C/朝.md"), of("A/朝.md"))
        // Another note has the old name by now, and it is the one that is deleted.
        paths.taken("A/朝.md")
        paths.forget("A/朝.md")
        assertEquals(listOf("C/朝.md", "A/朝.md"), of("草稿.md", "A/朝.md"))
        // What has the new path later is not the note that went there.
        paths.forget("C/朝.md")
        assertEquals(false to listOf("草稿.md"), paths.knows("草稿.md") to of("草稿.md"))
        paths.add("一.md", "二.md")
        paths.add("二.md", "一.md")
        assertEquals("There and back", listOf("一.md", "一.md"), of("一.md", "二.md"))
        paths.clear()
        assertEquals(listOf("二.md"), of("二.md"))
    }

    @Test fun aCopyLiesBesideTheNoteUnderAFreeName() {
        assertEquals("A/朝 copy.md", copyPath("A/朝.md", setOf("朝.md")))
        assertEquals("site/style.min copy 1.css", copyPath("site/style.min.css", setOf("style.min.css", "style.min copy.css")))
        assertEquals("Plan copy 2.md", copyPath("Plan.md", setOf("plan copy.md", "plan copy 1.md", "plan copy 3.md")))
    }
    @Test fun aLastNoteThatCannotBeReadIsNamedWithTheReasonAndWhatOpened() {
        assertEquals("“朝” couldn’t be opened: Not UTF-8.\nA new note is open instead.", unreadable("日記/朝.md", "Not UTF-8.", null))
        assertEquals("“朝” couldn’t be opened: Not UTF-8.\n“昼” is open instead.", unreadable("朝.md", "Not UTF-8.", "日記/昼.md"))
    }

    @Test fun notesOpenByTheirNameAndTheLastOnesComeFirst() {
        val notes = listOf("仕事/会議.md", "会議の準備.md", "日誌.md", "旅.md", "A/会.md")
        val aliases = mapOf("日誌.md" to listOf("会報", "Diary"))
        fun found(typed: String, recent: List<String> = emptyList()) = openChoices(typed, recent, notes, aliases)
        assertEquals(notes, found(""))
        assertEquals(listOf("旅.md") + (notes - "旅.md"), found(" ", listOf("消えた.md", "旅.md")))
        assertEquals(listOf("A/会.md", "仕事/会議.md", "会議の準備.md", "日誌.md"), found("会"))
        assertEquals(listOf("会議の準備.md", "仕事/会議.md"), found("会議", listOf("会議の準備.md")).reversed())
        assertEquals(listOf("日誌.md"), found("diary"))
        assertEquals(listOf("仕事/会議.md"), found("仕事/"))
        assertEquals(emptyList<String>(), found("無い"))
        assertEquals("新しい題", newNoteName(" 新しい題 "))
        for (typed in listOf(" ", "a#b", "[[a", "a|b")) assertEquals(null, newNoteName(typed))
    }

    @Test fun wordsAreFoundInAnyOrderAfterWhatHasTheWholeText() {
        val notes = listOf("旅/宿の予定.md", "予定 宿.md", "宿 予定 表.md", "日誌.md", "宿/日誌 2.md", "表.md")
        val aliases = mapOf("日誌.md" to listOf("毎日の宿"))
        fun found(typed: String) = openChoices(typed, emptyList(), notes, aliases)
        // The whole text first, then all words in the name, then in the name, the other names and the folder.
        assertEquals(listOf("宿 予定 表.md", "旅/宿の予定.md", "予定 宿.md"), found("宿 予定"))
        assertEquals(found("宿 予定").toSet(), found("予定\u3000宿").toSet())
        assertEquals(listOf("日誌.md", "宿/日誌 2.md"), found("日誌 宿"))
        assertEquals(listOf("旅/宿の予定.md"), found("予定 旅"))
        assertEquals("No guess from single letters", emptyList<String>(), found("宿予"))
        assertEquals("The ending of the file is no name", emptyList<String>(), found("md"))
        assertEquals(listOf("表.md", "宿 予定 表.md"), found("表.md"))
    }

    @Test fun aNameIsFoundAmongTenThousand() {
        val notes = List(10_000) { "棚${it % 100}/記録 $it.md" }
        val aliases = notes.filterIndexed { at, _ -> at % 10 == 0 }.associateWith { listOf("別名 " + Entry(it).title) }
        val found = openChoices("記録 777", notes.takeLast(20), notes, aliases)
        assertEquals("棚77/記録 777.md", found.first())
        assertEquals((7770..7779).map { "棚${it % 100}/記録 $it.md" }.toSet(), found.drop(1).take(10).toSet())
        assertEquals("No more than a person looks through", 100, openChoices("記録", emptyList(), notes, aliases).size)
        assertEquals(null, nameToCreate("記録 9999", notes, aliases))
        assertEquals("記録 10000", nameToCreate("記録 10000", notes, aliases))
        assertEquals("棚77/記録 777.md", notes.namedLike("777 棚77", ::noteName).first())
    }

    @Test fun aWindowNeedsWidthAndHeightForItsLists() {
        assertEquals(listOf(true, true, false, false),
            listOf(1280 to 800, 800 to 480, 915 to 412, 600 to 960).map { (width, height) -> isWide(width, height) })
    }

    @Test fun everyPageKnowsTheSheetThatLedToIt() {
        fun trail(vararg way: Panel) = way.toList().zipWithNext().fold(emptyList<Panel>()) { trail, (from, to) -> trailTo(trail, from, to) }
        assertEquals(emptyList<Panel>(), trail(Panel.CLOSED, Panel.SETTINGS))
        assertEquals(listOf(Panel.SETTINGS, Panel.ABOUT), trail(Panel.CLOSED, Panel.SETTINGS, Panel.ABOUT, Panel.LICENCES))
        assertEquals(listOf(Panel.SETTINGS), trail(Panel.CLOSED, Panel.SETTINGS, Panel.ABOUT, Panel.LICENCES, Panel.ABOUT))
        assertEquals("What asks for a review is the sheet before it", listOf(Panel.SETTINGS),
            trail(Panel.CLOSED, Panel.SETTINGS, Panel.SYNC, Panel.SYNC_REVIEW, Panel.SYNC))
        assertEquals("A command is chosen and gone", emptyList<Panel>(), trail(Panel.CLOSED, Panel.COMMANDS, Panel.SETTINGS))
        assertEquals(emptyList<Panel>(), trail(Panel.CLOSED, Panel.NOTES, Panel.VAULT, Panel.CLOSED))
        assertEquals("An HTML page goes on below the review of what it asked for", listOf(Panel.APP),
            trail(Panel.CLOSED, Panel.SOURCES, Panel.APP, Panel.REVIEW))
        assertEquals(emptyList<Panel>(), trail(Panel.CLOSED, Panel.SOURCES, Panel.APP, Panel.REVIEW, Panel.APP))
    }

    @Test fun aNoticeLeavesTheLineThatIsWritten() {
        assertEquals(900, noticeTop(100, 1000, null))
        assertEquals("The line above is no reason to move", 900, noticeTop(100, 1000, 800..899))
        assertEquals(850, noticeTop(100, 1000, 950..990))
        assertEquals(780, noticeTop(100, 1000, 880..920))
        assertEquals("No room above it", 50, noticeTop(100, 150, 60..100))
        assertEquals(0, noticeTop(200, 150, null))
    }

    @Test fun commandsAndFoldersAreFoundByTheirWords() {
        val commands = listOf("Close other tabs", "Move tab left", "Open note", "Close tab")
        assertEquals(commands, commands.namedLike(" ") { it })
        assertEquals(listOf("Close tab", "Close other tabs"), commands.namedLike("close tab") { it })
        assertEquals(listOf("Close other tabs", "Close tab"), commands.namedLike("TAB  cl") { it })
        assertEquals(emptyList<String>(), commands.namedLike("clt") { it })
        val deletes = listOf("Delete row", "Delete column", "Undelete", "Delete…")
        assertEquals("What a table needs comes last", listOf("Undelete", "Delete…", "Delete row", "Delete column"),
            deletes.namedLike("delete", last = { it == "Delete row" || it == "Delete column" }) { it })
        assertEquals(deletes, deletes.namedLike("", last = { it == "Delete row" }) { it })
        val words = listOf("Insert link", "Quote\nInsert quote", "Table\nInsert table", "Bold\n")
        assertEquals("Other words for a command", words.take(3), words.namedLike("insert") { it })
        assertEquals(listOf(words[2]), words.namedLike("insert table") { it })
        assertEquals(listOf("仕事/会議/2026"), listOf("仕事", "仕事/会議/2026", "旅/2026").namedLike("2026　仕事") { it })
    }

    @Test fun aNoteCanBeMadeUnlessItsNameIsTaken() {
        val notes = listOf("旅/宿.md", "日誌.md")
        val aliases = mapOf("日誌.md" to listOf("Diary"))
        fun name(typed: String) = nameToCreate(typed, notes, aliases)
        assertEquals("宿 旅", name(" 宿 旅 "))
        assertEquals("日", name("日.md"))
        for (typed in listOf("宿", "旅/宿", "日誌.md", "diary", "", "a#b")) assertEquals(typed, null, name(typed))
    }

    @Test fun withoutAFolderForTemplatesNotEveryNoteIsOne() {
        val all = listOf("旅.md", "templates/朝.md", "テンプレート/夜.md", "仕事/Templates/週.md", "Templates.md")
        assertEquals(listOf("templates/朝.md", "テンプレート/夜.md"), templatesIn(all, ""))
        assertEquals(emptyList<String>(), templatesIn(listOf("旅.md", "仕事/会議.md"), ""))
        assertEquals(listOf("雛形/朝.md"), templatesIn(listOf("雛形/朝.md"), "雛形"))
    }

    @Test fun namesOfNotesNeverEndInTheirExtension() {
        assertEquals(listOf("A/朝", "朝", "図.png", "A.md/b"), listOf("A/朝.md", "朝.MD", "図.png", "A.md/b").map(::noteName))
        assertEquals(listOf("A/朝#昼", "朝", "#昼", "図.png", "朝|今日"),
            listOf("./A/朝.md#昼", "朝.md", "#昼", "図.png", "朝|今日").map(::linkName))
    }

    @Test fun aLinkCanComeBeforeItsNote() {
        assertEquals(Candidate("旅の予定", "Link to a new note: 旅の予定", ""), newLink(" 旅の予定 "))
        for (typed in listOf("", " ", "旅#宿", "図.png")) assertEquals(typed, null, newLink(typed))
    }

    @Test fun theKeysGoThroughEveryOtherTabOnce() {
        val tabs = listOf("a", "b", "c", "d")
        assertEquals(listOf("c", "d", "a"), tabs.tabsFrom("b", 1))
        assertEquals(listOf("a", "d", "c"), tabs.tabsFrom("b", -1))
        assertEquals(listOf("d", "a", "b", "c"), tabs.tabsFrom("new", 1))
        assertEquals(listOf("d", "c", "b", "a"), tabs.tabsFrom("new", -1))
        assertEquals(emptyList<String>(), listOf("a").tabsFrom("a", 1))
        assertEquals(emptyList<String>(), emptyList<String>().tabsFrom("a", -1))
    }

    @Test fun nothingMovesToWhereItIsOrIntoItself() {
        val note = Entry("A/朝.md")
        assertEquals(listOf("", "B", "A/C"), listOf("", "A", "B", "A/C").filter { movable(note, it) })
        val folder = Entry("A/C", folder = true)
        assertEquals(listOf("", "B", "A/C2"), listOf("", "A", "B", "A/C", "A/C/D", "A/C2").filter { movable(folder, it) })
    }

    @Test fun aTypedFolderStaysInTheVaultAndHasANameForEverySystem() {
        for (path in listOf("添付", "資料/2026", "a b")) assertEquals(path, true, folderName(path))
        for (path in listOf("", "/", "a//b", "..", "a/../b", ".git", "a:b", "a|b", "a\nb")) assertEquals(path, false, folderName(path))
    }
}
