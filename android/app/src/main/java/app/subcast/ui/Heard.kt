package app.subcast.ui

import android.graphics.Bitmap
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.width
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.produceState
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.ColorFilter
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.drawscope.clipRect
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import app.subcast.Cover
import app.subcast.core.EpisodeKey
import app.subcast.core.Wave
import java.nio.ByteBuffer
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

/** How an episode sounds, as soon as it is known. */
@Composable
fun wave(key: EpisodeKey, urgent: Boolean = false): Wave? {
    val m = model
    // Asked again when the finished version takes the place of a preview.
    LaunchedEffect(key, m.server, m.early?.key == key) { m.waves.want(key, urgent) }
    return m.waves.ready(key)
}

/** A picture of it with one column for each pixel of the screen, to be painted in any colour. */
@Composable
fun picture(wave: Wave?, width: Dp, height: Dp): ImageBitmap? {
    val (w, h) = with(LocalDensity.current) { width.roundToPx() to height.roundToPx() }
    val made by produceState<ImageBitmap?>(null, wave, w, h) {
        value = if (wave == null || w < 1 || h < 1) null else withContext(Dispatchers.Default) {
            val bitmap = Bitmap.createBitmap(w, h, Bitmap.Config.ALPHA_8)
            val (mask, row) = wave.mask(w.toUInt(), h.toUInt()) to bitmap.rowBytes
            // The rows of a bitmap may be longer than what they show.
            val all = ByteArray(row * h)
            for (y in 0 until h) mask.copyInto(all, y * row, y * w, (y + 1) * w)
            bitmap.copyPixelsFromBuffer(ByteBuffer.wrap(all))
            bitmap.asImageBitmap()
        }
    }
    return made
}

/** The part before `x` as heard, and the others not. */
fun DrawScope.sound(picture: ImageBitmap, x: Float, top: Float, paint: CoverColors) {
    clipRect(right = x) { drawImage(picture, Offset(0f, top), colorFilter = ColorFilter.tint(paint.fill)) }
    clipRect(left = x) { drawImage(picture, Offset(0f, top), colorFilter = ColorFilter.tint(paint.rest)) }
}

/** A small one beside the time that is left. `part` is how much was heard, from 0 to 1. */
@Composable
fun HeardBar(key: EpisodeKey, cover: Cover, part: Float, modifier: Modifier = Modifier) {
    val (wide, high) = 96.dp to 18.dp
    val paint = paint(cover)
    val picture = picture(wave(key), wide, high)
    Canvas(modifier.width(wide).height(high)) {
        val x = part.coerceIn(0f, 1f) * size.width
        if (picture != null) return@Canvas sound(picture, x, 0f, paint)
        val thick = 4.dp.toPx()
        val at = Offset(0f, center.y - thick / 2)
        drawRoundRect(paint.rest, at, Size(size.width, thick), CornerRadius(thick / 2))
        drawRoundRect(paint.fill, at, Size(x.coerceAtLeast(thick), thick), CornerRadius(thick / 2))
    }
}
