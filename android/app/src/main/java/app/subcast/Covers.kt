package app.subcast

import android.content.ContentProvider
import android.content.ContentValues
import android.net.Uri
import android.os.ParcelFileDescriptor
import app.subcast.core.EpisodeKey
import java.io.FileNotFoundException
import java.io.IOException
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import kotlinx.coroutines.runBlocking

/** Covers for the lock screen and the car, which load them by themselves. */
class Covers : ContentProvider() {
    override fun onCreate() = true

    override fun openFile(uri: Uri, mode: String): ParcelFileDescriptor {
        // Android lets others ask before the app itself has begun.
        started.await(10, TimeUnit.SECONDS)
        val model = (context?.applicationContext as? SubCast)?.model ?: throw FileNotFoundException()
        val part = uri.pathSegments
        if (mode != "r" || part.size !in 1..2) throw FileNotFoundException()
        val cover = runBlocking {
            model.start.await()
            // Other apps cannot make the server look for just anything.
            if (model.feeds?.any { it.slug == part[0] } == false) return@runBlocking null
            (if (part.size == 2) model.art.file(Cover.OfEpisode(EpisodeKey(part[0], part[1]))) else null) ?: model.art.file(Cover.OfFeed(part[0]))
        } ?: throw FileNotFoundException()
        return openPipeHelper(uri, getType(uri), null, cover) { to, _, _, _, bytes ->
            try { ParcelFileDescriptor.AutoCloseOutputStream(to).use { it.write(bytes) } } catch (_: IOException) { }
        }
    }

    override fun getType(uri: Uri) = "image/jpeg"
    override fun query(uri: Uri, a: Array<String>?, b: String?, c: Array<String>?, d: String?) = null
    override fun insert(uri: Uri, values: ContentValues?) = null
    override fun delete(uri: Uri, a: String?, b: Array<String>?) = 0
    override fun update(uri: Uri, values: ContentValues?, a: String?, b: Array<String>?) = 0

    companion object {
        /** Down once the app is there. */
        val started = CountDownLatch(1)

        private fun uri(vararg part: String) = Uri.Builder().scheme("content").authority("app.subcast.covers").apply { part.forEach(::appendPath) }.build()
        fun of(key: EpisodeKey): Uri = uri(key.slug, key.episodeId)
        fun of(slug: String): Uri = uri(slug)
    }
}
