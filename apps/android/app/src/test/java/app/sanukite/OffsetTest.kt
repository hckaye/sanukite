package app.sanukite

import org.junit.Assert.assertEquals
import org.junit.Test

class OffsetTest {
    @Test fun searchSelectionRequiresTheExactIndexedBytes() {
        val body = "📎\n香川の旅\n"
        val hit = Hit("旅.md", matchStart = 5, matchEnd = 11, matchText = "香川")
        assertEquals(3 until 5, hit.selection(body))
        assertEquals(null, hit.selection(body.replace("香川", "高知")))
        assertEquals(null, hit.selection("追記\n$body"))
        assertEquals(null, hit.copy(matchStart = 6).selection(body))
        assertEquals(null, hit.copy(matchEnd = 200).selection(body))
        assertEquals(null, hit.copy(matchText = null).selection(body))
    }

    @Test fun propertyChangesPreserveTheBodyAndMapTheSelection() {
        val body = "本文\n\n次の行\r\n"
        val before = "---\r\n種類: 📌\r\n---\r\n$body"
        val after = "---\r\n種類: 📅\r\n年: 2026\r\n---\r\n$body"
        val edit = propertyEdit(before, after)
        assertEquals("📅\r\n年: 2026", edit.value)
        assertEquals(after, before.replaceRange(edit.start, edit.end, edit.value))
        assertEquals(after.indexOf("次の行"), edit.map(before.indexOf("次の行")))
        assertEquals(0, propertyEdit(after, body).map(after.indexOf(body)))
        assertEquals(after.length, propertyEdit("", after).map(0))
    }
    @Test fun nativeAndRustOffsetsSurviveLongJapaneseText() {
        val source = ("題名\r\n👨🏽‍💻 e\u0301 あいうえお\n").repeat(42)
        val offsets = ByteOffsets(source)
        val boundary = source.lastIndexOf("あ")
        assertEquals(boundary, offsets[source.substring(0, boundary).toByteArray().size])
        assertEquals(source.length, offsets[utf8Index(source, source.length)])
        assertEquals(6, offsets[12])
    }
    @Test(expected = IllegalArgumentException::class)
    fun rejectsSplitSurrogate() { utf8Index("😃", 1) }
    @Test(expected = IllegalArgumentException::class)
    fun rejectsContinuationByte() { ByteOffsets("あ")[2] }
    @Test fun togglesOnlyTheParsedCheckboxAfterUnicodeText() {
        val text = "会議📎\n- [ ] 共有\n" + "\u0060[ ]\u0060"
        val offsets = ByteOffsets(text)
        val start = offsets["会議📎\n- ".toByteArray().size]
        val structure = Structure(listOf(Span("task", start, start + 3)), emptyList(), emptyList())
        assertEquals(start + 1 to "x", structure.taskAt(text, start))
        assertEquals(start + 1 to " ", structure.taskAt(text.replace("[ ]", "[X]"), start + 2))
        assertEquals(null, structure.taskAt(text, text.lastIndexOf('[')))
        assertEquals(null, structure.taskAt(text.replace("[ ]", "[a]"), start + 1))
        assertEquals(null, structure.taskAt(text.take(start + 1), start))
        // A tap beside the box, or a key anywhere in the line, finds the same one.
        val line = text.indexOf("- [ ]")
        assertEquals(start + 1 to "x", structure.taskIn(text, line, text.indexOf('\n', line)))
        assertEquals(null, structure.taskIn(text, 0, line))
    }
    @Test fun onlyWebAndMailAddressesLeaveTheNote() {
        for (address in listOf("https://example.com/", "HTTP://example.com", "mailto:a@example.com")) assertEquals(true, webAddress(address))
        for (address in listOf("file:///sdcard/a", "javascript:alert(1)", "intent:#Intent;end", "content://a/b", "example.com", ""))
            assertEquals(false, webAddress(address))
    }
}
