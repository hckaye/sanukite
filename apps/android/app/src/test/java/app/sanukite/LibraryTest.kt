package app.sanukite

import org.junit.Assert.assertEquals
import org.junit.Test

class LibraryTest {
    @Test fun foldersStayTogetherWhenSortedAndCollapsed() {
        val folders = listOf("A", "A plans", "A/empty")
        val notes = listOf(Hit("A/読書.md"), Hit("A plans/今月.md"), Hit("00.md"))
        val library = Library(notes, folders, reverse = false)
        assertEquals(listOf("A", "A/empty", "A/読書.md", "A plans", "A plans/今月.md", "00.md"),
            library.visible(emptySet()).map { it.path })
        assertEquals(listOf("A", "A plans", "A plans/今月.md", "00.md"),
            library.visible(setOf("A")).map { it.path })
        assertEquals(listOf("A plans", "A", "00.md"),
            Library(notes, folders, reverse = true).visible(folders.toSet()).map { it.path })
    }

    @Test fun aFolderMoveOnlyChangesDescendantPaths() {
        assertEquals("B/C/朝.md", movedPath("A/C/朝.md", "A", "B", true))
        assertEquals("A plans/朝.md", movedPath("A plans/朝.md", "A", "B", true))
        assertEquals("A.md", movedPath("A.md", "A", "B", true))
        assertEquals("A/朝.MD", notePath(childPath("A", "朝.MD")))
    }
}
