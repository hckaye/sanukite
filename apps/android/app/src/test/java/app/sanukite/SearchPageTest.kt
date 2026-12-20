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
        assertEquals("101–104 件", from.page.range(4))
        val prior = checkNotNull(from.page.previous)
        assertEquals("51–100 件", prior.range(50))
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
}
