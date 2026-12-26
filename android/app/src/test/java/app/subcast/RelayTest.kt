package app.subcast

import java.io.File
import java.net.HttpURLConnection
import java.net.InetAddress
import java.net.ServerSocket
import java.net.URL
import java.util.concurrent.LinkedBlockingQueue
import java.util.concurrent.TimeUnit
import kotlin.concurrent.thread
import org.junit.After
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class RelayTest {
    private val local = InetAddress.getByName("127.0.0.1")
    private var here: InetAddress? = local
    private val relay = Relay { here }
    private val audio = ByteArray(300_000) { (it % 251).toByte() }
    private val file = File.createTempFile("relay", ".mp3").apply { writeBytes(audio); deleteOnExit() }

    @After fun close() = relay.close()

    private fun get(url: String, range: String? = null, method: String = "GET") = (URL(url).openConnection() as HttpURLConnection).apply {
        requestMethod = method
        range?.let { setRequestProperty("Range", it) }
    }

    @Test fun ranges() {
        assertEquals(0L..99L, span(null, 100))
        assertEquals(10L..99L, span("bytes=10-", 100))
        assertEquals(10L..19L, span("bytes=10-19", 100))
        assertEquals(10L..99L, span("bytes=10-500", 100))
        assertEquals(95L..99L, span("bytes=-5", 100))
        assertEquals(0L..99L, span("bytes=-500", 100))
        assertNull(span("bytes=100-", 100))
        assertNull(span("bytes=20-10", 100))
        assertNull(span(null, 0))
    }

    @Test fun files() {
        val url = relay.offer("a", ".mp3", FileSource(file, "audio/mpeg"))!!
        get(url).let {
            assertEquals(200, it.responseCode)
            assertEquals("audio/mpeg", it.contentType)
            assertArrayEquals(audio, it.inputStream.readBytes())
        }
        get(url, "bytes=200000-").let {
            assertEquals(206, it.responseCode)
            assertEquals("bytes 200000-299999/300000", it.getHeaderField("Content-Range"))
            assertArrayEquals(audio.copyOfRange(200_000, 300_000), it.inputStream.readBytes())
        }
        assertEquals(416, get(url, "bytes=300000-").responseCode)
        get(url, method = "HEAD").let {
            assertEquals(200, it.responseCode)
            assertEquals(300_000, it.contentLength)
        }
    }

    @Test fun onlyWhatWasOffered() {
        val url = relay.offer("a", ".mp3", FileSource(file, "audio/mpeg"))!!
        val base = url.substringBeforeLast('/')
        assertEquals(url, relay.offer("a", ".mp3", FileSource(file, "audio/mpeg")))
        assertNotEquals(url, relay.offer("b", ".mp3", FileSource(file, "audio/mpeg")))
        for (path in listOf("/", "/x.mp3", "/../" + file.name, "/" + file.absolutePath.replace('\\', '/'))) assertEquals(404, get(base + path).responseCode)
        assertEquals(405, get(url, method = "DELETE").responseCode)
        relay.close()
        assertTrue(runCatching { get(url).responseCode }.isFailure)
        here = null
        assertNull(relay.offer("a", ".mp3", FileSource(file, "audio/mpeg")))
    }

    /** The server sees the token and the range. A redirect is not followed with the token. */
    @Test fun server() {
        val asked = LinkedBlockingQueue<String>()
        ServerSocket(0, 5, local).use { server ->
            thread(isDaemon = true) {
                runCatching {
                    for (answer in listOf("206 x\r\nContent-Range: bytes 5-7/9\r\nContent-Length: 3\r\n\r\nabc", "302 x\r\nLocation: http://127.0.0.1:1/\r\nContent-Length: 0\r\n\r\n", "401 x\r\nContent-Length: 0\r\n\r\n")) server.accept().use { c ->
                        val from = c.getInputStream().bufferedReader()
                        asked += generateSequence { from.readLine() }.takeWhile { it.isNotEmpty() }.joinToString("\n")
                        c.getOutputStream().write("HTTP/1.1 $answer".replaceFirst("\r\n", "\r\nConnection: close\r\n").toByteArray())
                    }
                }
            }
            val url = relay.offer("a", ".mp3", WebSource("http://127.0.0.1:${server.localPort}/e.mp3", "audio/mpeg") { "test-token" })!!
            assertFalse(url.contains("test-token"))
            get(url, "bytes=5-7").let {
                assertEquals(206, it.responseCode)
                assertEquals("bytes 5-7/9", it.getHeaderField("Content-Range"))
                assertEquals("abc", it.inputStream.reader().readText())
            }
            val first = asked.poll(5, TimeUnit.SECONDS)!!
            assertTrue(first, first.contains("Authorization: Bearer test-token") && first.contains("Range: bytes=5-7"))
            assertEquals(502, get(url).responseCode)
            assertEquals(401, get(url).responseCode)
        }
    }

    @Test fun widgetSizes() {
        assertEquals(Room.Cover to 0, room(110, 110))
        assertEquals(Room.Line to 0, room(320, 80))
        assertEquals(Room.Full to 0, room(320, 180))
        assertEquals(Room.Full to 3, room(320, 330))
        assertEquals(Room.Full to 6, room(320, 900))
    }
}
