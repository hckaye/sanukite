package app.sanukite

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertSame
import org.junit.Test

class SearchPageTest {
    @Test fun previousPageSurvivesOpeningANoteAndKeepsTheOpaqueCursor() {
        val items = List(50) { Hit("検索/$it.md") }
        val token = "[\"旅\",3,\"四国/日記.md\",0]"
        val second = checkNotNull(SearchPage.first.following(SearchResults(items, token)))
        val third = checkNotNull(second.following(SearchResults(items, "another cursor")))
        val from = SearchPosition("旅", third, 3, 17, true, "讃岐.md")
        assertEquals("101–104", from.page.range(4))
        assertEquals("Results (104)", from.page.found(4, more = false))
        assertEquals("Results (50+)", SearchPage.first.found(50, more = true))
        val prior = checkNotNull(from.page.previous)
        assertEquals("51–100", prior.range(50))
        assertEquals(token, prior.cursor)
        assertSame(SearchPage.first, prior.previous)
        assertNull(third.following(SearchResults(items.take(4), null)))
    }

    @Test fun restoringTracksTheTopPathAndClampsWhenThePageShrinks() {
        val from = SearchPosition("四国", SearchPage.first, 12, 18, false, "日誌.md")
        val changed = listOf(Hit("旅行.md"), Hit("日誌.md"), Hit("計画.md"))
        assertEquals(1, from.restoredIndex(changed))
        assertEquals(0, from.restoredIndex(changed.take(1)))
        assertEquals(0, from.restoredIndex(emptyList()))
    }

    @Test fun sentencesOfANoteStayTogetherOverPages() {
        fun sentence(path: String, start: Int) = LinkingSentence(Hit(path, matchStart = start), "", "宿", "")
        val first = LinkedMentions(listOf(sentence("計画.md", 4), sentence("記録.md", 0)), "続き", 3)
        val all = first.with(LinkedMentions(listOf(sentence("記録.md", 30), sentence("買い物.md", 8)), null, 3))
        assertEquals(listOf("計画.md", "記録.md", "買い物.md"), all.byNote.keys.toList())
        assertEquals(listOf(0, 30), all.byNote.getValue("記録.md").map { it.hit.matchStart })
        assertNull(all.next)
        assertEquals(3, all.notes)
    }
}
