package app.sanukite

/** Sparse, monotone map. Offsets in the middle of an encoded scalar are rejected. */
class ByteOffsets(private val source: String) {
    private val bytes = mutableListOf(0)
    private val units = mutableListOf(0)
    private fun width(code: Int) = when {
        code < 0x80 -> 1
        code < 0x800 -> 2
        code < 0x10000 -> 3
        else -> 4
    }
    init {
        var i = 0
        var b = 0
        while (i < source.length) {
            if (i - units.last() >= 256) { bytes.add(b); units.add(i) }
            val code = source.codePointAt(i)
            b += width(code)
            i += Character.charCount(code)
        }
    }
    operator fun get(offset: Int): Int {
        require(offset >= 0)
        val closest = bytes.binarySearch(offset).let { if (it >= 0) it else -it - 2 }
        var i = units[closest]
        var b = bytes[closest]
        while (b < offset) {
            require(i < source.length)
            val code = source.codePointAt(i)
            b += width(code)
            i += Character.charCount(code)
        }
        require(b == offset)
        return i
    }
}

fun utf8Index(text: String, offset: Int): Int {
    require(offset in 0..text.length)
    require(offset == text.length || !text[offset].isLowSurrogate())
    return text.substring(0, offset).toByteArray().size
}
