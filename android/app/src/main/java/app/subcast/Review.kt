package app.subcast

import android.net.Uri
import androidx.annotation.OptIn
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableDoubleStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.core.net.toUri
import androidx.media3.common.AudioAttributes
import androidx.media3.common.C
import androidx.media3.common.MediaItem
import androidx.media3.common.PlaybackException
import androidx.media3.common.Player
import androidx.media3.common.util.UnstableApi
import androidx.media3.datasource.DataSource
import androidx.media3.datasource.DefaultHttpDataSource
import androidx.media3.datasource.ResolvingDataSource
import androidx.media3.exoplayer.ExoPlayer
import androidx.media3.exoplayer.source.DefaultMediaSourceFactory
import androidx.media3.extractor.DefaultExtractorsFactory
import app.subcast.core.Cut
import app.subcast.core.CutKind
import app.subcast.core.EpisodeKey
import app.subcast.core.Recuts
import app.subcast.core.Redo
import app.subcast.core.SubCastException
import java.io.IOException
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

/** Reads from the web. The token goes to the MinusPod server and nowhere else. */
@OptIn(UnstableApi::class)
fun Model.http(): DataSource.Factory {
    val home = ResolvingDataSource.Factory(DefaultHttpDataSource.Factory().setUserAgent("SubCast")) { spec ->
        val server = settings.server
        val token = if (server.isNotEmpty() && spec.uri.toString().startsWith("$server/")) settings.token(server) else ""
        if (token.isEmpty()) spec else spec.withAdditionalHeaders(mapOf("Authorization" to "Bearer $token"))
    }
    // Publishers often lead on through several addresses, with and without https. No token is sent there.
    val publishers = ResolvingDataSource.Factory(DefaultHttpDataSource.Factory().setUserAgent("SubCast").setAllowCrossProtocolRedirects(true)) { spec ->
        spec.withUri(published(spec.uri) ?: throw IOException("This episode has no audio."))
    }
    return DataSource.Factory { (if (served) home else publishers).createDataSource() }
}

private const val PUBLISHED = "published"

/** Stands for the audio at its publisher. The real address can hold a personal key, which other apps are not to see. */
fun publishedUri(key: EpisodeKey): Uri = Uri.Builder().scheme(PUBLISHED).authority(key.slug).appendPath(key.episodeId).build()

/** The real address of such a stand-in, any other address as it is, and null if there is none. */
fun Model.published(uri: Uri): Uri? {
    if (uri.scheme != PUBLISHED) return uri
    return server?.streamUrl(EpisodeKey(uri.authority.orEmpty(), uri.lastPathSegment.orEmpty()))?.takeIf { it.isNotEmpty() }?.toUri()
}

val Cut.id get() = "${key.slug}/${key.episodeId}/$start/$end"

/** The part of the episode around a cut that is shown: from where to where, in seconds. */
fun around(start: Double, end: Double, length: Double?): ClosedFloatingPointRange<Double> {
    val more = ((end - start) * .4).coerceIn(15.0, 60.0)
    val last = end + more
    return (start - more).coerceAtLeast(0.0)..(if (length != null && length > end) minOf(last, length) else last)
}

/** What the server took for ads, to look over. Decisions change the audio only when they are applied. */
class Review(private val model: Model) {
    var kind by mutableStateOf(CutKind.HELD)
        private set
    /** Null until the server has answered. */
    var cuts by mutableStateOf<List<Cut>?>(null)
        private set
    var more by mutableStateOf(false)
        private set
    /** How many wait for a decision. Null if that is not known, or if the server cannot tell. */
    var waiting by mutableStateOf<Int?>(null)
        private set
    var recuts by mutableStateOf<Recuts?>(null)
        private set
    var problem by mutableStateOf<String?>(null)
        private set
    var busy by mutableStateOf(false)
        private set
    private var page = 0u
    private var loading: Job? = null

    fun forget() { loading?.cancel(); cuts = null; more = false; waiting = null; recuts = null; problem = null; page = 0u }

    fun show(new: CutKind) { kind = new; load() }

    /** Starts from the beginning, or gets the next ones. */
    fun load(next: Boolean = false) {
        val s = model.server ?: return
        if (next && loading?.isActive == true) return
        loading?.cancel()
        problem = null
        if (!next) { page = 0u; cuts = null; more = false }
        loading = model.scope.launch {
            try {
                val got = s.cuts(kind, page + 1u)
                if (s !== model.server) return@launch
                page++
                // Decisions in between move the pages, so some can come twice.
                cuts = (cuts.orEmpty() + got.cuts).distinctBy { it.id }
                more = got.more
                waiting = got.waiting.toInt()
                recuts = s.recuts()
            } catch (e: SubCastException) {
                problem = if (e is SubCastException.NotFound) "This version of MinusPod does not let other apps look over its cuts." else e.text()
            }
        }
    }

    /** Asks only how many there are, for the way that leads here. */
    fun look() {
        val s = model.server ?: return
        model.scope.launch { try { waiting = s.cuts(CutKind.HELD, 1u).waiting.toInt() } catch (_: SubCastException) { } }
    }

    /** `ad` is from where to where, or null if it is none. Then goes on with the next one that waits. */
    fun decide(cut: Cut, ad: ClosedFloatingPointRange<Double>?) {
        val s = model.server ?: return
        if (busy) return
        busy = true
        model.scope.launch {
            try {
                if (ad == null) s.isNoAd(cut) else s.isAd(cut, ad.start, ad.endInclusive)
                val all = cuts.orEmpty()
                val held = cut.held.isNotEmpty()
                val at = all.indexOfFirst { it.id == cut.id }
                if (held) {
                    cuts = all.filter { it.id != cut.id }
                    if (cut.decided == null) waiting = waiting?.minus(1)?.coerceAtLeast(0)
                } else cuts = all.map { if (it.id == cut.id) it.copy(decided = ad != null) else it }
                if (model.stack.lastOrNull() == Screen.Review(cut)) {
                    val next = if (held && at >= 0) cuts?.getOrNull(at) ?: cuts?.firstOrNull() else null
                    model.stack.removeAt(model.stack.lastIndex)
                    if (next != null) model.open(Screen.Review(next))
                }
                model.tell(if (ad == null) "Noted: not an ad" else "Noted: an ad")
                recuts = s.recuts()
                if (held && more && cuts.orEmpty().size < 5) load()
            } catch (e: SubCastException) {
                model.tell(e.text())
            } finally {
                busy = false
            }
        }
    }

    /** Tells the server of an ad that it missed, and has it cut the episode again if wanted. */
    fun mark(missed: Screen.Missed, start: Double, end: Double, sponsor: String, cutNow: Boolean) {
        val s = model.server ?: return
        if (busy) return
        busy = true
        model.scope.launch {
            try {
                s.markAd(missed.episode.key, start, end, sponsor)
                if (model.stack.lastOrNull() == missed) model.back()
                if (cutNow) {
                    try {
                        s.redo(missed.episode.key, Redo.RECUT)
                        model.tell("Noted. The server is cutting the episode again.")
                    } catch (e: SubCastException) {
                        model.tell("The ad is noted, but the episode could not be cut again. ${e.text()}")
                    }
                    model.changes++
                } else model.tell("Noted. Cut review can cut the episode again.")
                recuts = s.recuts()
                model.refreshStatus()
            } catch (e: SubCastException) {
                model.tell(e.text())
            } finally {
                busy = false
            }
        }
    }

    fun apply() = model.ask { s ->
        val n = s.applyRecuts().toInt()
        model.tell(if (n == 0) "The server could not cut any of them again right now." else "Cutting ${episodes(n)} again")
        recuts = s.recuts()
        model.refreshStatus()
        model.changes++
    }
}

/** Plays short passages of an episode with its ads. The player of the app stops meanwhile. */
@OptIn(UnstableApi::class)
class Listening(private val model: Model, cut: Cut, private val failed: (String) -> Unit) {
    var playing by mutableStateOf(false)
        private set
    var waiting by mutableStateOf(false)
        private set
    /** Where it is, or a negative number while nothing plays. */
    var at by mutableDoubleStateOf(-1.0)
        private set
    private var job: Job? = null
    private val uri = Uri.parse(model.server?.originalUrl(cut.key).orEmpty())
    private val player = ExoPlayer.Builder(model.app)
        .setMediaSourceFactory(DefaultMediaSourceFactory(model.http(), DefaultExtractorsFactory().setConstantBitrateSeekingEnabled(true)))
        .setAudioAttributes(AudioAttributes.Builder().setUsage(C.USAGE_MEDIA).setContentType(C.AUDIO_CONTENT_TYPE_SPEECH).build(), true)
        .setHandleAudioBecomingNoisy(true)
        .build().apply {
            addListener(object : Player.Listener {
                override fun onPlayerError(error: PlaybackException) {
                    stop()
                    failed("The original could not be played. The server may have deleted it.")
                }
            })
        }

    fun play(from: Double, to: Double) {
        job?.cancel()
        if (player.currentMediaItem == null || player.playbackState == Player.STATE_IDLE) { player.setMediaItem(MediaItem.fromUri(uri)); player.prepare() }
        player.seekTo((from.coerceAtLeast(0.0) * 1000).toLong())
        player.play()
        playing = true
        job = model.scope.launch {
            while (true) {
                delay(40)
                waiting = player.playbackState == Player.STATE_BUFFERING
                at = player.currentPosition / 1000.0
                if (at >= to || player.playbackState == Player.STATE_ENDED || !player.playWhenReady) break
            }
            pause()
        }
    }

    fun pause() {
        job?.cancel()
        player.pause()
        playing = false
        waiting = false
        at = -1.0
    }

    fun close() { job?.cancel(); player.release() }
}
