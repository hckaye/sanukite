package app.sanukite

import org.junit.Assert.assertEquals
import org.junit.Test

class LinkSuggestionsTest {
    @Test
    fun theListStaysInsideTheEditorNextToTheLine() {
        assertEquals(40 to 44, LinkSpot(40, 20, 40).place(320, 120, 400, 300, 4))
        assertEquals(80 to 136, LinkSpot(390, 260, 280).place(320, 120, 400, 300, 4))
        // With no room above either, the list stays under the line where more of it shows.
        assertEquals(0 to 74, LinkSpot(0, 50, 70).place(300, 66, 300, 140, 4))
    }

    /** What the text looks like afterwards. The bar is the caret. */
    private fun completed(before: String, insert: String): String? {
        val caret = before.indexOf('‸')
        val text = before.replace("‸", "")
        val edit = completedLink(text, caret, insert) ?: return null
        val end = edit.start + edit.value.length
        return text.replaceRange(edit.start, edit.end, edit.value).let { it.substring(0, end) + "‸" + it.substring(end) }
    }
    @Test fun aCandidateTakesThePlaceOfTheWholeLinkAndItsWordsStay() {
        assertEquals("前 [[案/計画]]‸ 後", completed("前 [[計‸ 後", "案/計画"))
        assertEquals("[[案/計画]]‸ 後", completed("[[計‸画の古い名前]] 後", "案/計画"))
        assertEquals("[[案/計画|次の案]]‸ 後", completed("[[計‸画#章|次の案]] 後", "案/計画"))
        assertEquals("[[案/計画|次の案]]‸", completed("[[計‸|次の案]]", "案/計画|別名"))
        assertEquals("[[案/計画|別名]]‸", completed("[[計‸]]", "案/計画|別名"))
        assertEquals("A link further on is another one", "[[計画]]‸ と [[別]]", completed("[[計‸ と [[別]]", "計画"))
        assertEquals("[[計画]]‸\n]]", completed("[[計‸\n]]", "計画"))
        assertEquals(null, completed("計‸", "計画"))
    }
}
