package app.sanukite

import org.junit.Assert.assertEquals
import org.junit.Test

class AgentTest {
    @Test fun onlyAPlainWebAddressCanGetMessages() {
        for (good in listOf("https://api.example.com/v1", "http://192.168.0.5:1234", " https://example.com/v1/responses "))
            assertEquals(good, true, validEndpoint(good))
        for (bad in listOf("", "api.example.com/v1", "https://", "ftp://example.com", "https://me:secret@example.com/v1",
            "https://example.com/v1?key=1", "https://example.com/v1#a", "https://exam ple.com", "https:\\\\example.com"))
            assertEquals(bad, false, validEndpoint(bad))
    }

    @Test fun aCompleteAddressNamesItsProtocol() {
        assertEquals("chat", protocolOf("https://example.com/v1/chat/completions/"))
        assertEquals("responses", protocolOf("https://example.com/openai/v1/responses"))
        assertEquals(null, protocolOf("https://example.com/v1"))
        assertEquals(null, protocolOf("no address"))
    }

    @Test fun onlyAnotherDeviceIsReachedInTheOpen() {
        assertEquals(true, readableOnTheWay("http://192.168.0.5:1234/v1"))
        for (safe in listOf("https://example.com/v1", "http://localhost:1234/v1", "http://127.0.0.1:1234", "http://[::1]:1234", ""))
            assertEquals(safe, false, readableOnTheWay(safe))
    }

    @Test fun withoutAnAddressOrAModelThePanelSaysWhatToDoFirst() {
        assertEquals("Enter the endpoint URL.", Connection().needs)
        assertEquals("Enter the endpoint URL.", Connection(model = "m").needs)
        assertEquals("Enter a model ID.", Connection("https://example.com/v1").needs)
        assertEquals(null, Connection("https://example.com/v1", model = "m").needs)
    }
}
