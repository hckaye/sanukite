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
}
