package app.sanukite

import org.junit.Assert.assertEquals
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Assert.assertThrows
import org.junit.Test
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.runBlocking
import java.io.ByteArrayOutputStream
import java.io.File
import java.nio.file.Files
import java.security.MessageDigest

class FolderChangesTest {
    @Test fun normalizedCopiesAreComparedAgainstTheirOwnBaseline() {
        val baseline = "lf|crlf"
        assertEquals(FolderChange.SAME, folderChange(baseline, "lf", "crlf"))
        assertEquals(FolderChange.PULL, folderChange(baseline, "lf", "changed"))
        assertEquals(FolderChange.PUSH, folderChange(baseline, "changed", "crlf"))
        assertEquals(FolderChange.CONFLICT, folderChange(baseline, "a", "b"))
        assertEquals(FolderChange.SAME, folderChange(baseline, "new", "new"))
    }
    @Test fun openedFoldersKeepTheirOwnName() {
        assertEquals("日記", folderTitle("日記", emptyList()))
        assertEquals("日記 3", folderTitle("日記", listOf("日記", "日記 2")))
        assertEquals("notes 2", folderTitle("notes", listOf("Notes")))
        assertEquals("がく", folderTitle("か\u3099く", emptyList()))
        assertEquals("a b", folderTitle(" a\n\u202Eb ", emptyList()))
        for (unnamed in listOf(null, "", " ")) assertTrue(folderTitle(unnamed, emptyList()).isNotBlank())
        // Reopening a vault accepts only these characters and lengths.
        val valid = Regex("[\\p{L}\\p{N}_ -]{1,64}")
        val long = "あ".repeat(300)
        for (name in listOf("Work (2026).old", "../..", "..", "🗂", "a/b\\c", long, "𠮷".repeat(40), "a" + "𠮷".repeat(40))) {
            val title = folderTitle(name, emptyList())
            val vault = folderVault(title, emptyList())
            assertTrue(vault, vault.matches(valid) && vault.isNotBlank())
            assertTrue(folderVault(title, listOf(vault)).let { it != vault && it.matches(valid) })
        }
        assertEquals("Work (2026).old", folderTitle("Work (2026).old", emptyList()))
        assertEquals("Work 2026 old", folderVault("Work (2026).old", emptyList()))
    }
    @Test fun onlyTheCodedVaultsOfEarlierReleasesAreRenamed() {
        assertTrue(codedVault("取込-1a2b3c4d") && codedVault("Import-00ff00ff"))
        assertFalse(codedVault("取込-メモ") || codedVault("Import-2026") || codedVault("日記"))
    }
    @Test fun onlyWhatLooksDifferentIsReadAgain() {
        val before = folderStamp(120, 1_700_000_000_000)
        assertFalse(worthReading(true, before, folderStamp(120, 1_700_000_000_000)))
        assertTrue(worthReading(true, before, folderStamp(121, 1_700_000_000_000)))
        assertTrue(worthReading(true, before, folderStamp(120, 1_700_000_001_000)))
        assertTrue("Never looked at", worthReading(true, null, before))
        assertTrue("New", worthReading(false, null, null))
        assertFalse("A provider without times leaves it to the full comparison", worthReading(true, before, folderStamp(120, 0)))
    }
    @Test fun missingPreviouslySyncedEntriesDoNotTriggerWrites() {
        assertEquals(FolderChange.MISSING, folderChange("a|a", "b", null))
        assertEquals(FolderChange.MISSING, folderChange("a|a", null, "c"))
        assertEquals(FolderChange.PUSH, folderChange(null, "b", null))
        assertEquals(FolderChange.PULL, folderChange(null, null, "c"))
        assertEquals(FolderChange.CONFLICT, folderChange(null, "b", "c"))
    }
    @Test fun explicitRestoreRequiresTheSameSourceAndAnEmptyDestination() {
        val outward = MissingCopy(true, "here")
        val inward = MissingCopy(false, "there")
        assertEquals(FolderChange.PUSH, folderChange("a|a", "here", null, outward))
        assertEquals(FolderChange.PULL, folderChange("a|a", null, "there", inward))
        assertThrows(IllegalStateException::class.java) { folderChange("a|a", "here", "new", outward) }
        assertThrows(IllegalStateException::class.java) { folderChange("a|a", "new", "there", inward) }
        assertThrows(IllegalStateException::class.java) { folderChange("a|a", "new", null, outward) }
        assertThrows(IllegalStateException::class.java) { folderChange("a|a", null, "new", inward) }
        assertThrows(IllegalStateException::class.java) { folderChange(null, "here", null, outward) }
    }
    @Test fun sameLengthCorruptionStopsACopyAndAnIncompleteVaultNeverAppears() {
        val parent = Files.createTempDirectory("sanukite-vault").toFile()
        val target = File(parent, "Work")
        try {
            assertThrows(IllegalStateException::class.java) {
                importVault(target) { dir ->
                    val first = File(dir, "first.md")
                    verifiedCopy(3, { "abc".byteInputStream() }, first::outputStream, first::inputStream)
                    verifiedCopy(-1, { "abc".byteInputStream() }, { ByteArrayOutputStream() },
                        { "abd".byteInputStream() })
                }
            }
            assertTrue(parent.listFiles()!!.isEmpty())
            importVault(target) { File(it, "first.md").writeText("kept") }
            assertThrows(IllegalStateException::class.java) { importVault(target) { throw AssertionError() } }
            assertEquals("kept", File(target, "first.md").readText())
        } finally { parent.deleteRecursively() }
    }
    @Test fun anExportTakesWhatMovesWhileItRunsAndCanBeStopped() {
        val root = Files.createTempDirectory("sanukite-export").toFile()
        fun write(path: String, text: String) = File(root, path).run { parentFile!!.mkdirs(); writeText(text) }
        try {
            for (path in listOf("a.md", "work/b.md", "work/c.md", ".sanukite-1.new", ".hidden/d.md")) write(path, path)
            File(root, "empty").mkdir()
            val folders = mutableListOf<String>()
            val copies = mutableMapOf<String, String>()
            var still = true
            val counts = mutableListOf<Pair<Int, Int>>()
            eachFile(root, { done, all -> counts += done to all }, { folders += it }) { file, path ->
                if (still) {
                    still = false
                    // Whoever writes meanwhile saves, makes and moves notes.
                    write("a.md", "new")
                    write("later/e.md", "later")
                    check(File(root, "work").renameTo(File(root, "errands")))
                }
                copies[path] = file.readText()
            }
            assertEquals(mapOf("a.md" to "new", "errands/b.md" to "work/b.md", "errands/c.md" to "work/c.md", "later/e.md" to "later"), copies)
            assertTrue(folders.size == folders.toSet().size && folders.containsAll(listOf("empty", "errands", "later")))
            assertEquals(0 to 3, counts.first())
            assertTrue(counts.all { it.first <= it.second })
            var read = 0
            assertThrows(CancellationException::class.java) {
                verifiedCopy(-1, { ByteArray(200_000).inputStream().watched { if (read++ == 2) throw CancellationException() } },
                    { ByteArrayOutputStream() }, { throw AssertionError() })
            }
        } finally { root.deleteRecursively() }
    }
    @Test fun filtersUsingRustTypesAndKeepsTheOriginalAttachmentSuffix() {
        val types = setOf("jpg", "pdf", "mkv")
        assertTrue(managedPath("仕事/提出資料.PDF", types))
        assertTrue(managedPath("写真/朝.JPG", types))
        assertTrue(managedPath("会議.MD", types))
        assertFalse(managedPath("写真.jpg/画像", types))
        assertFalse(managedPath("資料.pdf.tmp", types))
        assertFalse(managedPath("拡張.js", types))
        val copy = conflictCopyName("仕事/版.2.PDF")
        assertTrue(copy.startsWith("仕事/Local copy-") && copy.endsWith(".PDF"))
    }
    @Test fun binaryRoundTripVerifiesTheDigestAndDeletesStagingFile() {
        val vault = Files.createTempDirectory("sanukite-saf").toFile()
        val bytes = ByteArray(131075) { it.toByte() }
        val hash = MessageDigest.getInstance("SHA-256").digest(bytes).joinToString("") { "%02x".format(it) }
        val sent = ByteArrayOutputStream()
        try {
            val saved = stageAttachment(vault, bytes.inputStream(), -1, hash, MAX_FOLDER_FILE) { name, expected ->
                assertEquals(hash, expected)
                val staged = File(vault, name)
                assertTrue(name.startsWith(".sanukite-") && name.endsWith(".new"))
                assertEquals(hash, staged.inputStream().use { transferDigest(it, staged.length(), sent) })
            }
            assertEquals(hash, saved)
            assertArrayEquals(bytes, sent.toByteArray())
            assertTrue(vault.listFiles()!!.isEmpty())
        } finally { vault.delete() }
    }
    @Test fun rejectsOversizedTruncatedChangedAndStaleAttachmentsWithoutLeavingATemporaryFile() {
        val vault = Files.createTempDirectory("sanukite-saf").toFile()
        val data = byteArrayOf(-1, 0, 13, 10, -2)
        try {
            for (length in listOf(-1L, data.size.toLong())) {
                assertThrows(FolderSizeException::class.java) {
                    stageAttachment(vault, data.inputStream(), length, null, 4) { _, _ -> throw AssertionError() }
                }
            }
            for ((length, expected) in listOf(6L to null, 5L to "changed")) {
                assertThrows(IllegalStateException::class.java) {
                    stageAttachment(vault, data.inputStream(), length, expected, MAX_FOLDER_FILE) { _, _ -> throw AssertionError() }
                }
            }
            assertThrows(FolderConflict::class.java) {
                stageAttachment(vault, data.inputStream(), -1, null, MAX_FOLDER_FILE) { _, _ -> throw FolderConflict() }
            }
            assertTrue(vault.listFiles()!!.isEmpty())
        } finally { vault.delete() }
    }

    @Test fun aFolderThatWasMissingIsComparedUntilAllOfItWasRead() = runBlocking {
        var kept = false
        fun away() = FolderAway({ kept }) { kept = it }
        away().note()
        assertThrows(CancellationException::class.java) {
            runBlocking { away().compared({ throw CancellationException("Stopped") }) { null } }
        }
        assertTrue("A comparison that was stopped is made again, also after a restart", away().noted)
        val lost = IllegalStateException("The folder left meanwhile")
        assertEquals(listOf("朝.md") to lost, away().compared({ listOf("朝.md") }) { lost })
        assertTrue(away().noted)
        val order = mutableListOf<String>()
        assertEquals("fine" to null, away().compared({ order += "compared $kept"; "fine" }) { order += "there $kept"; null })
        assertEquals(listOf("compared true", "there true"), order)
        assertFalse(away().noted)
    }

    @Test fun aFolderShowsItsPlaceWhereAndroidTellsIt() {
        val storage = "com.android.externalstorage.documents"
        assertEquals("Documents/ノート", folderPlace(storage, "primary:Documents/ノート"))
        assertEquals("1A2B-3C4D/ノート", folderPlace(storage, "1A2B-3C4D:ノート"))
        assertEquals(null, folderPlace(storage, "primary:"))
        assertEquals(null, folderPlace("com.example.cloud", "primary:Documents"))
        assertEquals(null, folderPlace(null, "x"))
    }

    @Test fun aFileGoesIntoTheRequestWithoutLosingAByte() {
        val bytes = ByteArray(200_001) { (it * 31).toByte() }
        val head = """{"op":"attach","path":"添付/図 😀.png"}"""
        for (length in listOf(-1L, bytes.size.toLong())) {
            val request = withBase64(head, "base64", bytes.inputStream(), length, MAX_PICKED_ATTACHMENT)
            assertTrue(request.startsWith("{\"op\":\"attach\",\"path\":\"\\u6dfb\\u4ed8/\\u56f3 \\ud83d\\ude00.png\",\"base64\":\""))
            assertTrue(request.endsWith("\"}"))
            assertArrayEquals(bytes, java.util.Base64.getDecoder().decode(request.substringAfterLast(":\"").dropLast(2)))
            assertThrows(FolderSizeException::class.java) { withBase64(head, "base64", bytes.inputStream(), length, 200_000) }
        }
    }
}
