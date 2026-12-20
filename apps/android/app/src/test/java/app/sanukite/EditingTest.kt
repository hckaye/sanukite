package app.sanukite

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
}
