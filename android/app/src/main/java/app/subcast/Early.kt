package app.subcast

import android.net.Uri
import androidx.annotation.OptIn
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.media3.common.C
import androidx.media3.common.util.UnstableApi
import androidx.media3.datasource.DataSource
import androidx.media3.datasource.DataSpec
import androidx.media3.datasource.TransferListener
import androidx.media3.exoplayer.upstream.DefaultLoadErrorHandlingPolicy
import androidx.media3.exoplayer.upstream.LoadErrorHandlingPolicy
import app.subcast.core.Early
import app.subcast.core.EarlyState
import app.subcast.core.EpisodeKey
import app.subcast.core.SubCastException
import app.subcast.core.Wave
import java.io.IOException
import java.io.InterruptedIOException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

const val EARLY = "early"
fun earlyUri(key: EpisodeKey): Uri = Uri.Builder().scheme(EARLY).authority(key.slug).appendPath(key.episodeId).build()

/** The app has let go of it, or the server cannot go on. Trying again at once does not help. */
class EarlyException(text: String) : IOException(text)

/** An episode that is played while the server still removes its ads. */
class Preview(private val model: Model, val key: EpisodeKey, val core: Early) {
    var state by mutableStateOf(EarlyState(0.0, null, 0u, false, null))
        private set
    var wave by mutableStateOf<Wave?>(null)
        private set
    private var drawn = 0.0

    /** Whether [length] is more than a guess. `known` is what the feed says. */
    fun sure(known: Double?) = state.complete || state.length != null || known != null

    /** How long to draw it. */
    fun length(known: Double?): Double {
        val told = state.length ?: known
        return if (told != null) told.coerceAtLeast(state.ready) else if (state.complete) state.ready
            // Leaves room for what comes.
            else state.ready * 4 / 3
    }

    private val watch = model.scope.launch {
        while (true) {
            state = core.state()
            val length = length(model.player.now?.takeIf { it.key == key }?.duration)
            val measured = core.measured()
            // Drawing it is some work. A little more of a long episode is not worth that.
            val step = (length / 400).coerceAtLeast(2.0)
            if (length > 0 && (measured - drawn >= step || state.complete && measured > drawn)) {
                drawn = measured
                withContext(Dispatchers.Default) { core.wave(length) }?.let { wave = it }
            }
            delay(1_000)
        }
    }

    /** What plays from it may take a moment to notice. */
    fun close() {
        watch.cancel()
        model.scope.launch { delay(3_000); core.close() }
    }
}

/** Reads a preview as it comes in, and everything else with `other`. */
@OptIn(UnstableApi::class)
class EarlySource(private val model: Model, private val other: DataSource) : DataSource {
    private var core: Early? = null
    private var uri: Uri? = null
    private var at = 0L

    override fun addTransferListener(listener: TransferListener) = other.addTransferListener(listener)

    override fun open(spec: DataSpec): Long {
        uri = spec.uri
        if (spec.uri.scheme != EARLY) return other.open(spec)
        val early = model.early?.takeIf { earlyUri(it.key) == spec.uri }?.core ?: throw EarlyException("This preview is closed. Play the episode again.")
        // The listener wants it again after a problem.
        asked { early.retry() }
        core = early
        at = spec.position
        // Nobody knows where it ends.
        return C.LENGTH_UNSET.toLong()
    }

    override fun read(buffer: ByteArray, offset: Int, length: Int): Int {
        val early = core ?: return other.read(buffer, offset, length)
        if (length == 0) return 0
        while (true) {
            if (Thread.interrupted()) throw InterruptedIOException()
            val bytes = asked { early.bytes(at.toULong(), length.coerceAtMost(256 * 1024).toUInt()) } ?: return C.RESULT_END_OF_INPUT
            if (bytes.isEmpty()) continue
            bytes.copyInto(buffer, offset)
            at += bytes.size
            return bytes.size
        }
    }

    override fun getUri() = if (core != null) uri else other.uri
    override fun getResponseHeaders(): Map<String, List<String>> = if (core != null) emptyMap() else other.responseHeaders

    override fun close() {
        if (core == null) other.close()
        core = null
        uri = null
    }

    private fun <T> asked(what: () -> T): T = try {
        what()
    } catch (e: SubCastException) {
        throw EarlyException(e.text())
    } catch (_: IllegalStateException) {
        throw EarlyException("This preview is closed. Play the episode again.")
    }
}

/** The core already tries again for a long time. */
@OptIn(UnstableApi::class)
class Patience : DefaultLoadErrorHandlingPolicy() {
    override fun getRetryDelayMsFor(info: LoadErrorHandlingPolicy.LoadErrorInfo) =
        if (info.exception is EarlyException) C.TIME_UNSET else super.getRetryDelayMsFor(info)
}
