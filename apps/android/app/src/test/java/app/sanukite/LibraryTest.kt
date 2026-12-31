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

    @Test fun aFolderMoveOnlyChangesDescendantPaths() {
        assertEquals("B/C/朝.md", movedPath("A/C/朝.md", "A", "B", true))
        assertEquals("A plans/朝.md", movedPath("A plans/朝.md", "A", "B", true))
        assertEquals("A.md", movedPath("A.md", "A", "B", true))
        assertEquals("A/朝.MD", notePath(childPath("A", "朝.MD")))
    }

    @Test fun aCopyLiesBesideTheNoteUnderAFreeName() {
        assertEquals("A/朝 copy.md", copyPath("A/朝.md", setOf("朝.md")))
        assertEquals("Plan copy 2.md", copyPath("Plan.md", setOf("plan copy.md", "plan copy 1.md", "plan copy 3.md")))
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

    @Test fun commandsAndFoldersAreFoundByTheirWords() {
        val commands = listOf("Close other tabs", "Move tab left", "Open note", "Close tab")
        assertEquals(commands, commands.namedLike(" ") { it })
        assertEquals(listOf("Close tab", "Close other tabs"), commands.namedLike("close tab") { it })
        assertEquals(listOf("Close other tabs", "Close tab"), commands.namedLike("TAB  cl") { it })
        assertEquals(emptyList<String>(), commands.namedLike("clt") { it })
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
