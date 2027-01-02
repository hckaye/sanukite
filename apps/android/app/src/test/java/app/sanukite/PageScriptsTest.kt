package app.sanukite

import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class PageScriptsTest {
    private fun tamed(page: String) = String(tamePage(page.toByteArray()))
    private fun guarded(page: String) = String(guardedPage(page.toByteArray())).replace(PAGE_GUARD, "GUARD")

    @Test fun aMessageIsHeardOnlyWhileThePageRunsAndNotTooManyWait() {
        val gate = PageGate()
        assertFalse("A page that is over", gate.admits(10, live = false))
        assertFalse("A text that is too long", gate.admits(MAX_MESSAGE + 1, live = true))
        // What was refused takes no place.
        repeat(MAX_WAITING) { assertTrue(gate.admits(MAX_MESSAGE, live = true)) }
        assertFalse(gate.admits(1, live = true))
        gate.done()
        assertTrue(gate.admits(1, live = true))
        assertFalse(gate.admits(1, live = true))
    }

    @Test fun onlyAMessageWithANumberIsAnswered() {
        assertEquals(7, pageCall(7, "readNote")?.seq)
        assertEquals("readNote", pageCall(7L, "readNote")?.name)
        assertEquals("The core refuses a call without a name", "", pageCall(1.5, listOf("readNote"))?.name)
        for (seq in listOf(null, "7", true, listOf(7))) assertEquals(null, pageCall(seq, "readNote"))
    }

    @Test fun theGuardStandsBeforeAnythingOfThePage() {
        val guard = "<script>GUARD</script>"
        assertEquals("<!doctype html>$guard\n<p>本棚 📚</p>", guarded("<!doctype html>\n<p>本棚 📚</p>"))
        assertEquals("\n <!DOCTYPE HTML PUBLIC \"x\">$guard<p>", guarded("\uFEFF\n <!DOCTYPE HTML PUBLIC \"x\"><p>"))
        assertEquals("$guard<p>", guarded("<p>"))
        // A browser ends this comment at once and would run the script.
        val early = "<!--><script>first()</script>--><!doctype html><p>"
        assertEquals("<!doctype html>$guard$early", guarded(early))
        assertFalse("It is put into a page as it is", PAGE_GUARD.contains("</", ignoreCase = true) || PAGE_GUARD.contains("<!--"))
    }

    @Test fun aRunningPageGetsNoFramesAndItsStyleSheetsAsImports() {
        assertEquals("<x-iframe src=a></x-iframe ><X><x-OBJECT/><frames><x-embed", tamed("<iframe src=a></iframe ><X><OBJECT/><frames><embed"))
        assertEquals("<style>@import url(\"絵/a b.css\");</style>", tamed("<link rel=\"stylesheet\" href=\"絵/a b.css\">"))
        assertEquals("<style id=\"look\" media=\"(max-width: 9em)\">@import url(\"a.css\");</style>",
            tamed("<LINK id=look\n href='a.css' rel=StyleSheet media='(max-width: 9em)' />"))
        for (other in listOf("<link rel=dns-prefetch href=//x>", "<link rel=icon href=a.png>", "<link rel=\"style&#115;heet\" href=a.css>",
            "<link href=a.css>", "<link rel=stylesheet href=a.css disabled>", "<link rel=stylesheet href='a\\62.css'>",
            "<link rel=preconnect rel=stylesheet href=//x>"))
            assertEquals("<x-" + other.drop(1), tamed(other))
        // The end of this one is not where it seems to be.
        assertEquals("<x-link title=\"> rel=stylesheet href=a.css \" rel=dns-prefetch href=//x>",
            tamed("<link title=\"> rel=stylesheet href=a.css \" rel=dns-prefetch href=//x>"))
        assertEquals("<script>add(\"<x-link rel=stylesheet href=a.css>\")</script>", tamed("<script>add(\"<link rel=stylesheet href=a.css>\")</script>"))
        val bytes = ByteArray(256) { it.toByte() }
        assertArrayEquals("Everything else stays as it is", bytes, tamePage(bytes))
    }
}
