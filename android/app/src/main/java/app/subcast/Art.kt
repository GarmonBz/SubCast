package app.subcast

import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.util.LruCache
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import androidx.core.graphics.scale
import app.subcast.core.EpisodeKey
import app.subcast.core.SubCastException
import app.subcast.core.coverColor
import java.io.File
import java.security.MessageDigest
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.sync.Semaphore
import kotlinx.coroutines.sync.withPermit
import kotlinx.coroutines.withContext

sealed interface Cover {
    data class OfFeed(val slug: String) : Cover
    /** The server answers with the podcast's cover when the episode has none. */
    data class OfEpisode(val key: EpisodeKey) : Cover
    data class OfShow(val url: String) : Cover
}

/** Covers, kept in memory and in the cache folder. */
class Art(private val model: Model) {
    /** `color` is the one that stands out, as 0xRRGGBB. Grey covers have none. */
    class Picture(val image: ImageBitmap, val color: UInt?)

    private val memory = LruCache<Cover, Picture>(150)
    private val missing = HashSet<Cover>()
    private val folder = File(model.app.cacheDir, "covers")
    private val few = Semaphore(4)

    fun ready(cover: Cover): Picture? = memory.get(cover)

    suspend fun load(cover: Cover): Picture? {
        ready(cover)?.let { return it }
        if (cover in missing) return null
        return few.withPermit {
            ready(cover) ?: withContext(Dispatchers.IO) { bytes(cover)?.let(::picture) }
                ?.also { memory.put(cover, it) }
        }
    }

    /** The image file itself, for the notification and the lock screen. */
    suspend fun file(cover: Cover): ByteArray? = withContext(Dispatchers.IO) { bytes(cover) }

    private suspend fun bytes(cover: Cover): ByteArray? {
        // The server knows nothing of these.
        if (cover is Cover.OfEpisode && cover.key.isFile || cover is Cover.OfFeed && cover.slug == FILES) return null
        val server = model.server ?: return null
        val name = MessageDigest.getInstance("SHA-256").digest("${server.address()} $cover".toByteArray())
        val file = File(folder, name.joinToString("") { "%02x".format(it) })
        val fresh = System.currentTimeMillis() - file.lastModified() < 14L * 24 * 3600 * 1000
        if (fresh) return file.readBytes()
        return try {
            val new = when (cover) {
                is Cover.OfFeed -> server.feedArtwork(cover.slug)
                is Cover.OfEpisode -> server.episodeArtwork(cover.key)
                is Cover.OfShow -> server.showArtwork(cover.url)
            }
            if (new == null) withContext(Dispatchers.Main) { missing.add(cover) } else {
                folder.mkdirs()
                // Under another name first, so nobody reads half an image.
                val part = File.createTempFile("cover", null, folder)
                part.writeBytes(new)
                part.renameTo(file)
            }
            new
        } catch (_: SubCastException) {
            // An old cover is better than none.
            if (file.exists()) file.readBytes() else null
        }
    }

    private companion object {
        const val SMALL = 64
    }

    private fun picture(bytes: ByteArray): Picture? {
        val size = BitmapFactory.Options().apply { inJustDecodeBounds = true }
        BitmapFactory.decodeByteArray(bytes, 0, bytes.size, size)
        val smaller = BitmapFactory.Options().apply {
            inSampleSize = 1
            while (minOf(size.outWidth, size.outHeight) / (inSampleSize * 2) >= 600) inSampleSize *= 2
        }
        val bitmap = BitmapFactory.decodeByteArray(bytes, 0, bytes.size, smaller) ?: return null
        val small = IntArray(SMALL * SMALL)
        bitmap.copy(Bitmap.Config.ARGB_8888, false).scale(SMALL, SMALL).getPixels(small, 0, SMALL, 0, 0, SMALL, SMALL)
        return Picture(bitmap.asImageBitmap(), coverColor(small.toList()))
    }
}
