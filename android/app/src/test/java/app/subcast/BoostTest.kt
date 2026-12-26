package app.subcast

import androidx.media3.common.C
import androidx.media3.common.audio.AudioProcessor
import java.nio.ByteBuffer
import java.nio.ByteOrder
import kotlin.math.abs
import kotlin.math.sin
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class BoostTest {
    /** How many times louder a tone gets once the level has settled. */
    private fun gain(height: Float, on: Boolean): Float {
        val boost = Boost().also { it.on = on }
        boost.configure(AudioProcessor.AudioFormat(44_100, 2, C.ENCODING_PCM_16BIT))
        boost.flush(AudioProcessor.StreamMetadata.DEFAULT)
        val sound = ByteBuffer.allocateDirect(44_100 * 4).order(ByteOrder.nativeOrder())
        repeat(44_100) { i -> repeat(2) { sound.putShort((height * 32767 * sin(i * .05f)).toInt().toShort()) } }
        sound.flip()
        boost.queueInput(sound)
        val out = boost.output
        assertEquals(44_100 * 4, out.remaining())
        return (44_100 until 88_200).maxOf { abs(out.getShort(it * 2).toInt()) } / (height * 32767)
    }

    @Test fun quietSoundGainsMostAndLoudSoundStillFits() {
        assertEquals(3.55f, gain(.05f, true), .05f)
        assertTrue(gain(.25f, true) in 1.8f..2.5f)
        assertTrue(gain(1f, true) in .85f..0.95f)
    }

    @Test fun offChangesNothing() = assertEquals(1f, gain(.05f, false), .001f)
}
