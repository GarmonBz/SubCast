package app.subcast

import java.io.BufferedOutputStream
import java.io.ByteArrayInputStream
import java.io.File
import java.io.FileInputStream
import java.io.IOException
import java.io.InputStream
import java.net.HttpURLConnection
import java.net.InetAddress
import java.net.ServerSocket
import java.net.Socket
import java.net.URL
import java.security.SecureRandom
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.Executors
import java.util.concurrent.RejectedExecutionException

/** What is sent back. `length` is what `body` holds, or null if nobody knows. */
class Answer(val status: Int, val body: InputStream, val length: Long?, val range: String? = null)

/** Something that a Chromecast may fetch from this phone. */
interface Source {
    val type: String
    /** `range` is what the request says, like `bytes=100-`. */
    fun open(range: String?): Answer
}

/** The first and the last byte that are wanted, or null if there are none. */
fun span(range: String?, size: Long): LongRange? {
    val (from, to) = Regex("""bytes=(\d*)-(\d*)""").matchEntire(range?.trim() ?: "bytes=0-")?.destructured ?: return 0 until size
    val a = from.toLongOrNull()
    val z = to.toLongOrNull()
    val span = when {
        a != null -> a..minOf(z ?: Long.MAX_VALUE, size - 1)
        z != null -> maxOf(0, size - z) until size
        else -> 0 until size
    }
    return span.takeIf { !it.isEmpty() && it.first < size }
}

class FileSource(private val file: File, override val type: String) : Source {
    override fun open(range: String?): Answer {
        val size = file.length()
        val span = span(range, size) ?: return Answer(416, ByteArrayInputStream(ByteArray(0)), 0, "bytes */$size")
        val body = FileInputStream(file)
        body.channel.position(span.first)
        return Answer(if (range == null) 200 else 206, body, span.last - span.first + 1, "bytes ${span.first}-${span.last}/$size".takeIf { range != null })
    }
}

class BytesSource(override val type: String, private val load: () -> ByteArray?) : Source {
    override fun open(range: String?): Answer {
        val all = load() ?: return Answer(404, ByteArrayInputStream(ByteArray(0)), 0)
        return Answer(200, ByteArrayInputStream(all), all.size.toLong())
    }
}

/** Audio on the MinusPod server or at a publisher. Only this phone sees the token. `follow` goes where the address leads, without one. */
class WebSource(private val url: String, override val type: String, private val follow: Boolean = false, private val token: () -> String) : Source {
    override fun open(range: String?): Answer = open(URL(url), range, if (follow) 10 else 0)

    private fun open(at: URL, range: String?, leads: Int): Answer {
        val c = at.openConnection() as HttpURLConnection
        c.connectTimeout = 15_000
        c.readTimeout = 30_000
        // Or the token could go to wherever it leads.
        c.instanceFollowRedirects = false
        token().takeIf { it.isNotEmpty() }?.let { c.setRequestProperty("Authorization", "Bearer $it") }
        c.setRequestProperty("Accept-Encoding", "identity")
        if (range != null) c.setRequestProperty("Range", range)
        val status = c.responseCode
        val on = c.getHeaderField("Location")?.takeIf { leads > 0 && status in listOf(301, 302, 303, 307, 308) }?.let { URL(at, it) }
        if (on != null && (on.protocol == "http" || on.protocol == "https")) {
            c.disconnect()
            return open(on, range, leads - 1)
        }
        if (status != 200 && status != 206) {
            c.disconnect()
            return Answer(if (status in 400..599) status else 502, ByteArrayInputStream(ByteArray(0)), 0, c.getHeaderField("Content-Range"))
        }
        return Answer(status, c.inputStream, c.contentLengthLong.takeIf { it >= 0 }, c.getHeaderField("Content-Range"))
    }
}

/**
 * Hands audio and covers to a Chromecast in the same Wi-Fi. A Chromecast fetches what it plays
 * itself, but it cannot sign in to the server, may not reach it, and never reaches files on the
 * phone. Everything has a random address of its own, and nothing else can be asked for.
 */
class Relay(private val here: () -> InetAddress?) {
    private val sources = ConcurrentHashMap<String, Source>()
    private val names = HashMap<Any, String>()
    private val random = SecureRandom()
    private var socket: ServerSocket? = null

    /** The address of `source`, or null without a Wi-Fi. The same `id` keeps its address. */
    @Synchronized
    fun offer(id: Any, ending: String, source: Source): String? {
        val address = here() ?: return null
        val open = socket?.takeIf { !it.isClosed && it.inetAddress == address } ?: try { listen(address) } catch (_: IOException) { return null }
        val name = names.getOrPut(id) { ByteArray(16).also(random::nextBytes).joinToString("") { "%02x".format(it) } + ending }
        sources[name] = source
        return "http://${address.hostAddress}:${open.localPort}/$name"
    }

    @Synchronized
    fun close() {
        socket?.close()
        socket = null
        sources.clear()
        names.clear()
    }

    private fun listen(address: InetAddress): ServerSocket {
        socket?.close()
        val new = ServerSocket(0, 20, address)
        socket = new
        val workers = Executors.newFixedThreadPool(8) { Thread(it, "relay").apply { isDaemon = true } }
        Thread({
            while (true) {
                val client = try { new.accept() } catch (_: IOException) { break }
                try { workers.execute { client.use(::serve) } } catch (_: RejectedExecutionException) { client.close() }
            }
            workers.shutdownNow()
        }, "relay").apply { isDaemon = true }.start()
        return new
    }

    private fun line(from: InputStream): String {
        val text = StringBuilder()
        while (true) {
            val c = from.read()
            if (c < 0 || c == '\n'.code) return text.toString().trimEnd('\r')
            text.append(c.toChar())
            if (text.length > 4096) throw IOException("too long")
        }
    }

    private fun serve(client: Socket) = try {
        client.soTimeout = 30_000
        val from = client.getInputStream().buffered()
        val (method, path) = line(from).split(' ').let { it[0] to it.getOrElse(1) { "" } }
        var range: String? = null
        for (n in 0..100) {
            val header = line(from).ifEmpty { break }
            if (n == 100) throw IOException("too many headers")
            if (header.startsWith("range:", ignoreCase = true)) range = header.substringAfter(':').trim()
        }
        val source = sources[path.removePrefix("/")]
        val to = BufferedOutputStream(client.getOutputStream(), 64 * 1024)
        fun head(status: Int, vararg lines: String?) =
            to.write((listOf("HTTP/1.1 $status -") + lines.filterNotNull() + "Access-Control-Allow-Origin: *" + "Connection: close").joinToString("\r\n", postfix = "\r\n\r\n").toByteArray())
        when {
            method != "GET" && method != "HEAD" -> head(405, "Content-Length: 0")
            source == null -> head(404, "Content-Length: 0")
            else -> {
                val answer = try { source.open(range) } catch (_: IOException) { Answer(502, ByteArrayInputStream(ByteArray(0)), 0) }
                answer.body.use { body ->
                    head(answer.status, "Content-Type: ${source.type}", "Accept-Ranges: bytes",
                        answer.length?.let { "Content-Length: $it" }, answer.range?.let { "Content-Range: $it" })
                    if (method == "GET") {
                        var left = answer.length ?: Long.MAX_VALUE
                        val part = ByteArray(64 * 1024)
                        while (left > 0) {
                            val n = body.read(part, 0, minOf(left, part.size.toLong()).toInt())
                            if (n < 0) break
                            to.write(part, 0, n)
                            left -= n
                        }
                    }
                }
            }
        }
        to.flush()
    } catch (_: IOException) {
        // The Chromecast often leaves early, for example to jump.
    }
}
