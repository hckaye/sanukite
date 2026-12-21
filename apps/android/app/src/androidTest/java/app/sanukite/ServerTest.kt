package app.sanukite

import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Assume.assumeTrue
import org.junit.Test
import org.junit.runner.RunWith
import java.io.File
import java.util.UUID

@RunWith(AndroidJUnit4::class)
class ServerTest {
    @Test fun pairedVaultWaitsForApprovalAcrossReopen() {
        assumeTrue(InstrumentationRegistry.getArguments().getString("sanukiteSync") == "true")
        val context = InstrumentationRegistry.getInstrumentation().targetContext
        val file = File(context.filesDir, "test-invite")
        val invite = file.readText().trim()
        check(file.delete())
        val name = "sync-" + UUID.randomUUID()
        val db = Bridge(context, name)
        val secret = PairKey(context, name)
        val origin = db.obj("inspectInvite", "invite" to invite).getString("origin")
        val pair = db.obj("pair", "invite" to invite, "device" to "Android emulator", "review" to true)
        try {
            assertEquals(origin, pair.getString("origin"))
            secret.write(pair.getString("credentials"))
            val reopened = Bridge(context, name)
            val credential = "credentials" to PairKey(context, name).read()
            val held = reopened.obj("sync", credential)
            assertTrue(held.getBoolean("review"))
            assertEquals(0, held.getInt("received"))
            assertFalse(File(reopened.vault, "旅.md").exists())
            val preview = reopened.obj("syncPreview", credential)
            assertEquals("open", preview.getString("action"))
            assertEquals(1, preview.getInt("remoteCount"))
            reopened.run("approveSync", "token" to preview.getString("token"))
            assertEquals(1, reopened.obj("sync", credential).getInt("received"))
            assertEquals("讃岐 🌸\r\n", File(reopened.vault, "旅.md").readText())
            val version = reopened.obj("read", "path" to "旅.md").getString("version")
            reopened.obj("save", "path" to "旅.md", "text" to "Android で更新 🌸\r\n", "version" to version)
            reopened.obj("save", "path" to "返信.md", "text" to "Android で追記 🌸\n", "version" to "")
            assertEquals(2, reopened.obj("sync", credential).getInt("sent"))
        } finally {
            secret.clear()
        }
    }
}
