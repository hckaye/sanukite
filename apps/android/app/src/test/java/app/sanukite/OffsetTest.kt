package app.sanukite

import org.junit.Assert.assertEquals
import org.junit.Test

class OffsetTest {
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
    }
}
