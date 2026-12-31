package app.subcast

import android.content.Context
import android.net.ConnectivityManager
import android.net.NetworkCapabilities
import android.net.Uri
import android.webkit.MimeTypeMap
import androidx.annotation.OptIn
import androidx.media3.cast.MediaItemConverter
import androidx.media3.common.MediaItem
import androidx.media3.common.util.UnstableApi
import app.subcast.core.EpisodeKey
import app.subcast.core.Listed
import com.google.android.gms.cast.MediaInfo
import com.google.android.gms.cast.MediaMetadata
import com.google.android.gms.cast.MediaQueueItem
import com.google.android.gms.common.images.WebImage
import java.io.File
import java.net.Inet4Address
import java.net.InetAddress
import kotlinx.coroutines.runBlocking
import org.json.JSONObject

/** This phone's address in the Wi-Fi, also while a VPN is on. */
@Suppress("DEPRECATION")
private fun wifiAddress(context: Context): InetAddress? {
    val networks = context.getSystemService(ConnectivityManager::class.java)
    return networks.allNetworks.firstNotNullOfOrNull { n ->
        val can = networks.getNetworkCapabilities(n) ?: return@firstNotNullOfOrNull null
        val local = can.hasTransport(NetworkCapabilities.TRANSPORT_WIFI) || can.hasTransport(NetworkCapabilities.TRANSPORT_ETHERNET)
        if (!local || can.hasTransport(NetworkCapabilities.TRANSPORT_VPN)) null
        else networks.getLinkProperties(n)?.linkAddresses?.map { it.address }?.firstOrNull { it is Inet4Address && !it.isLoopbackAddress }
    }
}

/** Tells a Chromecast what to play and where on this phone to get it. */
@OptIn(UnstableApi::class)
class CastItems(private val model: Model) : MediaItemConverter {
    private val relay = Relay { wifiAddress(model.app) }
    /** What was handed over, to have it back unchanged. */
    private val known = HashMap<String, MediaItem>()

    fun close() { relay.close(); known.clear() }

    override fun toMediaQueueItem(item: MediaItem): MediaQueueItem {
        val e = item.listed() ?: Listed(EpisodeKey("", ""), "", "", null)
        known[item.mediaId] = item
        val uri = item.localConfiguration?.uri ?: item.requestMetadata.mediaUri ?: Uri.EMPTY
        val file = uri.takeIf { it.scheme == "file" }?.path?.let(::File)
        // Publishers have other kinds of audio too.
        val from = if (file == null) model.published(uri) ?: Uri.EMPTY else uri
        val ending = if (model.served) "mp3" else from.lastPathSegment.orEmpty().substringAfterLast('.', "").lowercase()
        val type = (file?.extension?.lowercase() ?: ending).let(MimeTypeMap.getSingleton()::getMimeTypeFromExtension)?.takeIf { it.startsWith("audio/") } ?: "audio/mpeg"
        val server = model.settings.server
        val source = if (file != null) FileSource(file, type) else if (!model.served) WebSource(from.toString(), type, follow = true) { "" } else WebSource(uri.toString(), type) {
            if (server.isNotEmpty() && uri.toString().startsWith("$server/")) model.settings.token(server) else ""
        }
        val early = uri.scheme == EARLY
        val address = if (early) null else relay.offer(uri, ".mp3", source)
        if (early) model.tell("A preview only plays on this phone. Cast the episode when it is processed.")
        else if (address == null) model.tell("Casting needs this phone to be on the same Wi-Fi as the Chromecast.")
        val about = MediaMetadata(MediaMetadata.MEDIA_TYPE_MUSIC_TRACK).apply {
            putString(MediaMetadata.KEY_TITLE, e.title)
            putString(MediaMetadata.KEY_ARTIST, e.podcast)
            relay.offer("cover ${item.mediaId}", ".jpg", BytesSource("image/jpeg") {
                runBlocking { model.art.file(Cover.OfEpisode(e.key)) ?: model.art.file(Cover.OfFeed(e.key.slug)) }
            })?.let { addImage(WebImage(Uri.parse(it))) }
        }
        val media = MediaInfo.Builder(item.mediaId)
            .setContentUrl(address ?: uri.toString().takeIf { file == null && !early && model.served }.orEmpty())
            .setStreamType(MediaInfo.STREAM_TYPE_BUFFERED)
            .setContentType(type)
            .setMetadata(about)
            .setCustomData(JSONObject().put("title", e.title).put("podcast", e.podcast).put("duration", e.duration ?: -1.0))
            .build()
        return MediaQueueItem.Builder(media).build()
    }

    /** Also for what already plays there when the app comes back. */
    override fun toMediaItem(item: MediaQueueItem): MediaItem {
        val id = item.media?.contentId.orEmpty()
        known[id]?.let { return it }
        val about = item.media?.customData ?: JSONObject()
        val key = EpisodeKey(id.substringBefore('/'), id.substringAfter('/', ""))
        return model.item(Listed(key, about.optString("title"), about.optString("podcast"), about.optDouble("duration", -1.0).takeIf { it > 0 }))
    }
}
