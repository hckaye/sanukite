package app.sanukite

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class ScrollingTest {
    // A page of 1000 with lines of 50 and nothing free below it, unless a test says otherwise.
    private fun Aim.at(below: Int, line: Int = 50, page: Int = 1000, free: Int = 0) = place(below, line, page, free)

    @Test fun aJumpGoesNearTheTopAndAMatchInSightStays() {
        assertEquals(120, Aim.At(.12f).at(5000))
        assertEquals(250, Aim.Show(.25f).at(-700))
        assertEquals("Cut at the end of the page", 250, Aim.Show(.25f).at(980))
        for (below in listOf(100, 400, 850)) assertEquals(below, Aim.Show(.25f).at(below))
        assertEquals("Too close to the edge", 250, Aim.Show(.25f).at(20))
    }

    @Test fun theLineBeingWrittenKeepsTwoLinesOfRoom() {
        assertEquals(850, Aim.Caret.at(950))
        assertEquals(100, Aim.Caret.at(-3000))
        assertEquals(500, Aim.Caret.at(500))
        // What is empty below the page counts.
        assertEquals(950, Aim.Caret.at(2000, free = 100))
        assertEquals(890, Aim.Caret.at(2000, free = 40))
        // A keyboard leaves a small page. The line itself always fits.
        assertEquals(75, Aim.Caret.at(500, page = 150, free = 12))
        assertEquals(0, Aim.Caret.at(500, line = 80, page = 60))
    }

    @Test fun aPlaceIsKeptAsLongAsTheWholeLineCanBeSeen() {
        assertEquals(333, Aim.Below(333).at(-50))
        assertEquals(950, Aim.Below(990).at(990))
        assertEquals("The keyboard took the lower half", 450, Aim.Below(800).at(800, page = 500))
        assertEquals(0, Aim.Below(-20).at(0))
    }

    @Test fun aFlickGoesOnTheWayOfTheFingerAndOtherTouchesDoNot() {
        assertEquals("The finger goes up and the page on down", 2400, flick(-2400.4f, least = 150, moved = 300, caret = false))
        assertEquals(-900, flick(900f, least = 150, moved = -40, caret = false))
        assertEquals("It turned back at the end", 900, flick(-900f, least = 150, moved = -40, caret = false))
        assertEquals("Too slow", 0, flick(149f, least = 150, moved = -40, caret = false))
        assertEquals("The page is at its end", 0, flick(-2400f, least = 150, moved = 0, caret = false))
        assertEquals("The finger marked words or took the caret along", 0, flick(-2400f, least = 150, moved = 300, caret = true))
    }

    @Test fun aLineIsHeldUntilNothingMovedForAWhile() {
        val hold = Hold(Spot(12, 340))
        assertEquals(12 to Aim.Below(340), hold.line to hold.aim)
        var frames = 1
        while (hold.goesOn(moved = frames < 10)) frames++
        assertEquals(40, frames)
        hold.again()
        assertTrue(hold.goesOn(moved = false))
        frames = 1
        while (hold.goesOn(moved = true)) frames++
        assertEquals("It ends also where something moves all the time", 239, frames)
        assertFalse(hold.goesOn(moved = true))
    }
}
