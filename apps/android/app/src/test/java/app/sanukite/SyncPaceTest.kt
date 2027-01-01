package app.sanukite

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class SyncPaceTest {
    @Test fun aFailureIsToldOnceUntilASyncWorks() {
        val trouble = SyncTrouble()
        val full = checkNotNull(trouble.say("満杯"))
        // The connection was lost in between, or another reason came.
        assertNotNull(trouble.say("期限切れ"))
        assertNull(trouble.say("満杯"))
        assertTrue("The notice goes along with the trouble", trouble.over(full))
        assertNotNull(trouble.say("満杯"))
        assertFalse("Another notice stays", trouble.over(Notice("満杯")))
        assertFalse(trouble.over(Notice("")))
    }

    @Test fun aLostConnectionIsTriedAgainSooner() {
        val trouble = SyncTrouble()
        assertEquals(90_000L, trouble.pause)
        trouble.failed(passes = true)
        assertEquals(30_000L, trouble.pause)
        trouble.failed(passes = false)
        assertEquals(90_000L, trouble.pause)
        trouble.failed(passes = true)
        trouble.over(Notice(""))
        assertEquals(90_000L, trouble.pause)
    }
}
