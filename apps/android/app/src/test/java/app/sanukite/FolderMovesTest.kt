package app.sanukite

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Test

class FolderMovesTest {
    /** A folder in memory. A document is found by its number, as with a real provider. */
    private class Memory(vararg allowed: Deed) : Shelf<Int> {
        class Item(var name: String, var text: String?, var parent: Int)
        val items = sortedMapOf(0 to Item("", null, -1))
        val allows = allowed.toMutableSet()
        /** What was done, in order. */
        val log = mutableListOf<String>()
        var names: (String) -> String = { it }
        var spoil = false
        var stuck: (String) -> Boolean = { false }
        private var last = 0
        fun add(path: String, text: String? = null): Int {
            val parent = folder(path.substringBeforeLast('/', ""))
            items[++last] = Item(path.substringAfterLast('/'), text, parent)
            return last
        }
        private fun folder(path: String): Int = if (path.isEmpty()) 0 else items.keys.first { path(it) == path }
        fun path(id: Int): String = items.getValue(id).let { if (it.parent <= 0) it.name else path(it.parent) + "/" + it.name }
        val files get() = items.filter { it.value.text != null }.map { path(it.key) to it.value.text }.toMap()
        val folders get() = items.filter { it.key > 0 && it.value.text == null }.map { path(it.key) }.toSet()

        override fun look(id: Int) = items.getValue(id).let { Doc(id, it.name, it.text == null, allows) }
        override fun inside(folder: Int): List<Doc<Int>> {
            check(items.getValue(folder).text == null)
            return items.filter { it.value.parent == folder }.keys.map(::look)
        }
        override fun rename(id: Int, name: String): Int? {
            log += "rename"
            items.getValue(id).name = names(name)
            return id
        }
        override fun move(id: Int, from: Int, to: Int): Int? {
            log += "move"
            assertEquals(from, items.getValue(id).parent)
            items.getValue(id).parent = to
            return id
        }
        override fun create(folder: Int, name: String): Int? {
            items[++last] = Item(names(name), null, folder)
            return last
        }
        override fun copy(id: Int, to: Int, name: String): Pair<Int, String> {
            val text = items.getValue(id).text!!
            if (spoil) error("The copy is not the same")
            items[++last] = Item(name, text, to)
            log += "copy ${path(last)}"
            return last to text
        }
        override fun digest(id: Int) = items.getValue(id).text!!
        override fun delete(id: Int): Boolean {
            if (stuck(path(id))) return false
            log += "delete ${path(id)}"
            // As providers do: all that is in it goes as well.
            fun drop(id: Int) { items.filter { it.value.parent == id }.keys.toList().forEach(::drop); items.remove(id) }
            drop(id)
            return true
        }
    }
    private val all = Deed.entries.toTypedArray()

    @Test fun aNoteIsRenamedAndMovedWhereTheProviderDoesThat() {
        val shelf = Memory(*all)
        val folder = shelf.add("日誌")
        val note = shelf.add("朝.md", "朝")
        assertEquals(note, shelf.relocate(note, 0, 0, "昼.md"))
        assertEquals(mapOf("昼.md" to "朝"), shelf.files)
        shelf.relocate(note, 0, folder, "昼.md")
        assertEquals(mapOf("日誌/昼.md" to "朝"), shelf.files)
        assertEquals(listOf("rename", "move"), shelf.log)
        shelf.add("夜.md", "夜")
        assertThrows(IllegalStateException::class.java) { shelf.relocate(note, folder, 0, "夜.md") }
        assertEquals(mapOf("日誌/昼.md" to "朝", "夜.md" to "夜"), shelf.files)
    }
    @Test fun aNameThatDiffersOnlyByCaseIsNotTaken() {
        val shelf = Memory(*all)
        val note = shelf.add("plan.md", "a")
        shelf.relocate(note, 0, 0, "Plan.md")
        assertEquals(mapOf("Plan.md" to "a"), shelf.files)
        shelf.add("other.md", "b")
        assertThrows(IllegalStateException::class.java) { shelf.relocate(note, 0, 0, "OTHER.md") }
        assertEquals(note, shelf.find(0, "Plan.md"))
        assertNull(shelf.find(0, "日誌/Plan.md"))
        assertThrows(IllegalStateException::class.java) { shelf.find(0, "plan.md") }
    }
    @Test fun aNameThatTheProviderChangesIsTakenBack() {
        val shelf = Memory(*all)
        val folder = shelf.add("日誌")
        val note = shelf.add("朝.md", "朝")
        shelf.names = { if (it == "昼.md") "昼 (1).md" else it }
        assertThrows(FolderRefused::class.java) { shelf.relocate(note, 0, folder, "昼.md") }
        assertEquals(mapOf("朝.md" to "朝"), shelf.files)
        shelf.names = { "$it.txt" }
        assertThrows(FolderRefused::class.java) { shelf.folderAt(0, "日誌/十二月") }
        assertEquals(setOf("日誌"), shelf.folders)
    }
    @Test fun withoutAMoveTheOriginalGoesOnlyAfterTheCopyWasReadBack() {
        val shelf = Memory(Deed.DELETE, Deed.CREATE)
        val folder = shelf.add("日誌")
        val note = shelf.add("朝.md", "朝")
        shelf.spoil = true
        assertThrows(IllegalStateException::class.java) { shelf.relocate(note, 0, folder, "朝.md") }
        assertEquals(mapOf("朝.md" to "朝"), shelf.files)
        shelf.spoil = false
        shelf.relocate(note, 0, folder, "朝.md")
        assertEquals(mapOf("日誌/朝.md" to "朝"), shelf.files)
        assertEquals(listOf("copy 日誌/朝.md", "delete 朝.md"), shelf.log)
        shelf.allows -= Deed.DELETE
        assertThrows(FolderRefused::class.java) { shelf.relocate(shelf.find(0, "日誌/朝.md")!!, folder, 0, "朝.md") }
        assertEquals("Nothing was copied either", mapOf("日誌/朝.md" to "朝"), shelf.files)
    }
    @Test fun anOriginalThatCannotGoLeavesNoCopy() {
        val shelf = Memory(Deed.DELETE, Deed.CREATE)
        val folder = shelf.add("日誌")
        val note = shelf.add("朝.md", "朝")
        shelf.stuck = { it == "朝.md" }
        assertThrows(FolderRefused::class.java) { shelf.relocate(note, 0, folder, "朝.md") }
        assertEquals(mapOf("朝.md" to "朝"), shelf.files)
    }
    @Test fun aWholeFolderIsCopiedBeforeAnythingOfItGoes() {
        val shelf = Memory(Deed.DELETE, Deed.CREATE)
        val target = shelf.add("保管")
        val folder = shelf.add("日誌")
        shelf.add("日誌/十二月")
        shelf.add("日誌/朝.md", "朝")
        shelf.add("日誌/十二月/表.xlsx", "表")
        shelf.add("日誌/.隠し", "印")
        val before = shelf.files
        shelf.relocate(folder, 0, target, "記録")
        assertEquals(before.mapKeys { it.key.replace("日誌", "保管/記録") }, shelf.files)
        assertEquals(setOf("保管", "保管/記録", "保管/記録/十二月"), shelf.folders)
        assertTrue(shelf.log.indexOfLast { it.startsWith("copy") } < shelf.log.indexOfFirst { it.startsWith("delete") })
    }
    @Test fun aFileThatStaysBehindStillHasItsCopy() {
        val shelf = Memory(Deed.DELETE, Deed.CREATE)
        val target = shelf.add("保管")
        val folder = shelf.add("日誌")
        shelf.add("日誌/朝.md", "朝")
        shelf.add("日誌/昼.md", "昼")
        shelf.stuck = { it == "日誌/朝.md" }
        shelf.relocate(folder, 0, target, "日誌")
        assertEquals(mapOf("日誌/朝.md" to "朝", "保管/日誌/朝.md" to "朝", "保管/日誌/昼.md" to "昼"), shelf.files)
    }

    private fun goes(shelf: Memory, folder: Int, copies: Map<String, String> = shelf.files.mapKeys { it.key.removePrefix("日誌/") }
        .mapValues { it.value!! }) = shelf.removeTree(folder, copies)
    @Test fun aFolderGoesFromTheInsideWithEverythingInIt() {
        val shelf = Memory(*all)
        val folder = shelf.add("日誌")
        shelf.add("日誌/十二月")
        shelf.add("日誌/十二月/朝.md", "朝")
        shelf.add("日誌/.隠し", "印")
        shelf.add("残る.md", "残る")
        assertEquals(listOf("十二月", "十二月/朝.md", ".隠し"), shelf.below(folder).map { it.first })
        assertTrue(goes(shelf, folder))
        assertEquals(mapOf("残る.md" to "残る"), shelf.files)
        assertEquals(emptySet<String>(), shelf.folders)
        assertTrue("A folder goes only once it is empty", shelf.log.indexOf("delete 日誌/十二月/朝.md") < shelf.log.indexOf("delete 日誌/十二月"))
    }
    @Test fun whatHasNoCopyHereStaysWithItsFolder() {
        val shelf = Memory(*all)
        val folder = shelf.add("日誌")
        shelf.add("日誌/十二月")
        shelf.add("日誌/十二月/朝.md", "ほかで変わった朝")
        shelf.add("日誌/昼.md", "昼")
        shelf.add("日誌/新しい.md", "新しい")
        assertFalse(goes(shelf, folder, mapOf("十二月/朝.md" to "朝", "昼.md" to "昼")))
        assertEquals(mapOf("日誌/十二月/朝.md" to "ほかで変わった朝", "日誌/新しい.md" to "新しい"), shelf.files)
        assertEquals(setOf("日誌", "日誌/十二月"), shelf.folders)
    }
    @Test fun aFolderThatKeepsEverythingSaysSo() {
        val shelf = Memory(*all)
        val folder = shelf.add("日誌")
        shelf.add("日誌/朝.md", "朝")
        val before = shelf.files
        shelf.stuck = { true }
        assertThrows(FolderRefused::class.java) { goes(shelf, folder) }
        assertEquals(before, shelf.files)
        shelf.add("日誌/朝.md", "同じ名前")
        assertThrows("One of the two could not be told from the other", IllegalStateException::class.java) { shelf.below(folder) }
    }
}
