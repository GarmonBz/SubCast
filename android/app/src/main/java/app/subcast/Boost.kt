package app.subcast

import android.content.Context
import androidx.annotation.OptIn
import androidx.media3.common.C
import androidx.media3.common.audio.AudioProcessor
import androidx.media3.common.audio.AudioProcessorChain
import androidx.media3.common.audio.BaseAudioProcessor
import androidx.media3.common.util.UnstableApi
import androidx.media3.exoplayer.DefaultRenderersFactory
import androidx.media3.exoplayer.audio.AudioSink
import androidx.media3.exoplayer.audio.DefaultAudioSink
import java.nio.ByteBuffer
import kotlin.math.abs
import kotlin.math.exp
import kotlin.math.pow

/** How many times louder quiet sound gets. It is 11 decibels. */
private const val MOST = 3.548f
/** From this level on, sound gains less. It is 20 decibels below the loudest there is. */
private const val LOUD = .1f
/** Above that, 2.5 decibels more going in are one more coming out. */
private const val SLOPE = 1 / 2.5f - 1
/** Seconds in which the level falls back after something loud. */
private const val FALL = .2f
/** Seconds that switching it on or off takes, so that it does not click. */
private const val SWITCH = .05f

/**
 * Makes quiet voices louder without making loud ones too loud: the louder something is already, the
 * less it gains, so that even the loudest sound still fits. `boost.rs` does the same on the PC.
 */
@OptIn(UnstableApi::class)
class Boost : BaseAudioProcessor() {
    @Volatile var on = false
    private var level = 0f
    /** From 0 for off to 1 for on. */
    private var share = 0f

    // Always part of the chain, because the player only looks at a new place whether it is.
    override fun onConfigure(format: AudioProcessor.AudioFormat): AudioProcessor.AudioFormat =
        if (format.encoding == C.ENCODING_PCM_16BIT) format else AudioProcessor.AudioFormat.NOT_SET

    override fun onFlush(streamMetadata: AudioProcessor.StreamMetadata) {
        level = 0f
        share = if (on) 1f else 0f
    }

    override fun queueInput(input: ByteBuffer) {
        val channels = inputAudioFormat.channelCount
        val rate = inputAudioFormat.sampleRate
        val fall = exp(-1 / (FALL * rate))
        val step = if (on) 1 / (SWITCH * rate) else -1 / (SWITCH * rate)
        val out = replaceOutputBuffer(input.remaining())
        while (input.remaining() >= channels * 2) {
            val at = input.position()
            // All channels change together, or voices would wander from side to side.
            var peak = 0f
            for (c in 0 until channels) peak = maxOf(peak, abs(input.getShort(at + c * 2) / 32768f))
            level = maxOf(peak, level * fall)
            share = (share + step).coerceIn(0f, 1f)
            val gain = if (share == 0f) 1f else 1 + (MOST * maxOf(level / LOUD, 1f).pow(SLOPE) - 1) * share
            for (c in 0 until channels) {
                val s = input.getShort()
                out.putShort(if (share == 0f) s else (s * gain).coerceIn(-32768f, 32767f).toInt().toShort())
            }
        }
        input.position(input.limit())
        out.flip()
    }

    /** What a player needs to use it. */
    fun renderers(context: Context) = object : DefaultRenderersFactory(context) {
        override fun buildAudioSink(context: Context, enableFloatOutput: Boolean, enableAudioOutputPlaybackParams: Boolean): AudioSink {
            val chain = DefaultAudioSink.DefaultAudioProcessorChain()
            // Last, so that noise in a pause does not hide the pause.
            return DefaultAudioSink.Builder(context).setAudioProcessorChain(object : AudioProcessorChain by chain {
                override fun getAudioProcessors() = arrayOf(*chain.audioProcessors, this@Boost)
            }).build()
        }
    }
}
