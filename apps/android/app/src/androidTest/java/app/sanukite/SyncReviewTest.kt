package app.sanukite

import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class SyncReviewTest {
    @Test fun oldVersionsCanOnlyBeDeletedForTheConnectionThatProducedThePreview() {
        val summary = JSONObject("""{"count":3,"bytes":5100000000,"through":11}""")
        val preview = HistoryCleanup("仕事", 5, summary)
        assertEquals(5100000000L, preview.bytes)
        assertTrue(preview.appliesTo("仕事", 5))
        assertFalse(preview.appliesTo("仕事", 6))
        assertFalse(preview.appliesTo("私用", 5))
        assertFalse(HistoryCleanup("仕事", 5, summary.put("count", 0)).appliesTo("仕事", 5))
    }

    @Test fun backgroundTransferRequiresApprovalAndLeavesDeletionDraftsAndConflictsForTheForeground() {
        val status = JSONObject("""{"linked":true,"review":false,"pending":2,
            "pendingDeletes":0,"conflicts":0,"drafts":0}""")
        assertTrue(BackgroundSync.ready(status))
        for (field in listOf("pendingDeletes", "conflicts", "drafts")) {
            assertFalse(BackgroundSync.ready(status.put(field, 1)))
            status.remove(field)
            assertFalse(BackgroundSync.ready(status))
            status.put(field, 0)
        }
        assertFalse(BackgroundSync.ready(status.put("review", true)))
        assertFalse(BackgroundSync.ready(status.put("review", false).put("linked", false)))
    }

    @Test fun aCredentialOrAnIncompleteStatusCannotAuthorizeTransfer() {
        val status = JSONObject().put("linked", true)
        assertEquals(SyncGate.CHECKING, SyncGate.from(status))
        assertEquals(SyncGate.CHECKING, SyncGate.from(status.put("review", "false")))
        assertEquals(SyncGate.REVIEW, SyncGate.from(status.put("review", true)))
        assertEquals(SyncGate.READY, SyncGate.from(status.put("review", false)))
        assertEquals(SyncGate.CHECKING, SyncGate.from(status.put("linked", false)))
    }

    @Test fun previewUsesLongByteCountsAndRejectsUnknownActionsOrMissingApprovalTokens() {
        val data = JSONObject("""{"token":"confirmation","action":"merge",
            "localCount":3,"localBytes":5500000000,"remoteCount":2,"remoteBytes":123,
            "overlap":1,"samples":["仕事/資料.md"]}""")
        val preview = SyncPreview(data, 4)
        assertEquals(5500000000L, preview.localBytes)
        assertEquals(listOf("仕事/資料.md"), preview.samples)
        assertTrue(runCatching { SyncPreview(data.put("action", "unexpected"), 4) }.isFailure)
        data.put("action", "open").remove("token")
        assertTrue(runCatching { SyncPreview(data, 4) }.isFailure)
    }

    @Test fun queueDistinguishesDraftConflictAndPendingDeletionFromItsTotal() {
        val details = SyncDetails(JSONObject("""{"linked":true,"review":false,"pending":51,"conflicts":1,
            "total":52,"items":[
            {"path":"資料.pdf","bytes":300,"operation":"download","reason":"conflict"},
            {"path":"日誌.md","bytes":50,"operation":"update","reason":"draft"},
            {"path":"古い画像.png","bytes":0,"operation":"delete","reason":"pending"}]}"""))
        assertEquals(52, details.total)
        assertEquals(tr("Conflict"), details.items[0].reason)
        assertEquals(tr("Draft pending review"), details.items[1].reason)
        assertEquals(tr("Delete"), details.items[2].operation)
    }
}
