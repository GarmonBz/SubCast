package app.subcast

import android.app.PendingIntent
import android.content.ComponentName
import android.content.Intent
import android.net.Uri
import android.net.wifi.WifiManager
import android.os.PowerManager
import android.os.SystemClock
import androidx.annotation.OptIn
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableDoubleStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.core.content.ContextCompat
import androidx.core.net.toUri
import androidx.media3.cast.Cast
import androidx.media3.cast.CastPlayer
import androidx.media3.cast.RemoteCastPlayer
import androidx.media3.common.AudioAttributes
import androidx.media3.common.C
import androidx.media3.common.DeviceInfo
import androidx.media3.common.ForwardingPlayer
import androidx.media3.common.MediaItem
import androidx.media3.common.MediaMetadata
import androidx.media3.common.PlaybackException
import androidx.media3.common.PlaybackParameters
import androidx.media3.common.Player
import androidx.media3.common.util.UnstableApi
import androidx.media3.datasource.DefaultDataSource
import androidx.media3.exoplayer.ExoPlayer
import androidx.media3.exoplayer.source.DefaultMediaSourceFactory
import androidx.media3.extractor.DefaultExtractorsFactory
import androidx.media3.session.CommandButton
import androidx.media3.session.MediaController
import androidx.media3.session.MediaSession
import androidx.media3.session.MediaLibraryService
import androidx.media3.session.SessionToken
import app.subcast.core.EpisodeKey
import app.subcast.core.Listed
import app.subcast.core.Server
import app.subcast.core.SubCastException
import app.subcast.core.chapterJump
import com.google.common.util.concurrent.Futures
import com.google.common.util.concurrent.ListenableFuture
import com.google.common.util.concurrent.SettableFuture
import java.io.File
import kotlin.math.abs
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.collectLatest
import kotlinx.coroutines.launch

private const val DURATION = "duration"

/** Seconds before the end of the sleep timer in which the sound gets quieter. */
private const val FADE = 10.0

/** After this many milliseconds the server may have cut the episode again. */
private const val LOOK_AGAIN = 120_000L
/** Between two short looks meanwhile. */
private const val GLANCE = 15_000L

/** When the sound is to stop by itself. */
sealed interface Sleep {
    /** Seconds left. They only go by while something plays. */
    data class After(val left: Double) : Sleep
    /** At the end of the chapter being played, or that many later. */
    data class Chapter(val left: Int = 1) : Sleep
    data class Episode(val left: Int = 1) : Sleep
    /** At this time of day, in milliseconds since 1970. */
    data class At(val time: Long) : Sleep
}

/** The episode as the player and other apps know it. */
fun Model.item(e: Listed, extras: android.os.Bundle = android.os.Bundle()): MediaItem {
    val file = downloadOf(e.key)?.path
    val uri = if (file != null || e.key.isFile) File(file.orEmpty()).toUri()
        else if (early?.key == e.key) earlyUri(e.key) else if (!served) publishedUri(e.key) else server?.streamUrl(e.key).orEmpty().toUri()
    val about = MediaMetadata.Builder()
        .setTitle(e.title)
        .setArtist(e.podcast)
        .setIsPlayable(true)
        .setIsBrowsable(false)
        .setMediaType(MediaMetadata.MEDIA_TYPE_PODCAST_EPISODE)
        .setArtworkUri(Covers.of(e.key))
        .setExtras(extras.apply { e.duration?.let { putDouble(DURATION, it) } })
        .build()
    return MediaItem.Builder()
        .setMediaId("${e.key.slug}/${e.key.episodeId}")
        .setUri(uri)
        // The address itself does not reach the service, this does.
        .setRequestMetadata(MediaItem.RequestMetadata.Builder().setMediaUri(uri).build())
        .setMediaMetadata(about)
        .build()
}

/** The episode to play and where to start, in milliseconds. If it starts `paused`, going back a little is for later. */
suspend fun Model.playable(e: Listed, paused: Boolean = false): Pair<MediaItem, Long> {
    if (!preview(e.key)) keepPlace(e.key)
    val item = item(e)
    val heard = lists.listened[e.key]?.takeIf { !it.finished }
    val at = heard?.position ?: 0.0
    if (at <= 0) return item to show(e.key.slug).skipFirst * 1000L
    val back = if (paused) 0.0 else rewind(e.key)
    return item to ((at - back).coerceAtLeast(0.0) * 1000).toLong()
}

fun MediaItem.listed(): Listed? {
    val (slug, id) = mediaId.split('/').takeIf { it.size == 2 } ?: return null
    val about = mediaMetadata
    val duration = about.extras?.getDouble(DURATION)?.takeIf { it > 0 }
    return Listed(EpisodeKey(slug, id), about.title?.toString().orEmpty(), about.artist?.toString().orEmpty(), duration)
}

/** The screens' connection to the player. */
class PlayerLink(private val model: Model) {
    var now by mutableStateOf<Listed?>(null)
        private set
    var playing by mutableStateOf(false)
        private set
    /** It plays the copy on this phone, not the server's. */
    var local by mutableStateOf(false)
        private set
    /** The server is still at work on it. */
    val early get() = model.early?.takeIf { it.key == now?.key && !local }
    var loading by mutableStateOf(false)
        private set
    var position by mutableDoubleStateOf(0.0)
        private set
    var duration by mutableDoubleStateOf(0.0)
        private set
    /** The name of the Chromecast that plays, or null. */
    var away by mutableStateOf<String?>(null)
        private set
    val speed get() = model.effects(now?.key?.slug).speed

    private var controller: MediaController? = null
    private var connecting: ListenableFuture<MediaController>? = null

    /** Runs `what` with the player, starting its service first if needed. */
    private fun use(what: (MediaController) -> Unit) {
        controller?.takeIf { it.isConnected }?.let { return what(it) }
        val c = connecting ?: MediaController.Builder(
            model.app, SessionToken(model.app, ComponentName(model.app, PlaybackService::class.java))
        ).setListener(object : MediaController.Listener {
            override fun onDisconnected(controller: MediaController) = release()
        }).buildAsync().also { connecting = it }
        c.addListener({
            val new = runCatching { c.get() }.getOrNull() ?: return@addListener
            if (controller !== new) {
                controller = new
                new.addListener(object : Player.Listener {
                    override fun onEvents(player: Player, events: Player.Events) = read(player)
                })
                read(new)
            }
            what(new)
        }, ContextCompat.getMainExecutor(model.app))
    }

    /** While a screen shows it. */
    fun attach() = use { }

    /** Lets the service stop when it is not playing and nobody looks. */
    fun release() {
        controller?.release()
        controller = null
        connecting = null
    }

    private fun read(p: Player) {
        now = p.currentMediaItem?.listed()
        // The marks are those of another episode.
        model.marking?.takeIf { it.key != now?.key }?.let { it.stop(); model.marking = null }
        local = p.currentMediaItem?.requestMetadata?.mediaUri?.scheme == "file"
        playing = p.playWhenReady && p.playbackState in listOf(Player.STATE_READY, Player.STATE_BUFFERING)
        loading = p.playbackState == Player.STATE_BUFFERING
        away = if (p.deviceInfo.playbackType != DeviceInfo.PLAYBACK_TYPE_REMOTE) null
            else runCatching { Cast.getSingletonInstance(model.app).currentCastSession?.castDevice?.friendlyName }.getOrNull() ?: "another device"
        tick()
    }

    fun tick() {
        val p = controller ?: return
        position = p.currentPosition.coerceAtLeast(0) / 1000.0
        val known = now?.let { it.duration ?: model.lists.listened[it.key]?.duration } ?: 0.0
        early?.let { duration = it.length(now?.duration); return }
        duration = if (p.duration != C.TIME_UNSET) p.duration / 1000.0 else known
    }

    /** `mark` is the bookmark to play from. It may turn out to be elsewhere, if the server has cut the episode again. */
    fun play(e: Listed, at: Double? = null, mark: Long? = null) = use { c ->
        if (now?.key == e.key && c.playbackState != Player.STATE_IDLE) {
            at?.let { c.seekTo((it * 1000).toLong()) }
        } else {
            model.scope.launch {
                val (item, from) = model.playable(e)
                // Leaving the app meanwhile lets go of the player.
                if (!c.isConnected) return@launch
                val start = model.lists.bookmarks.find { it.id == mark }?.position ?: at
                c.setMediaItem(item, start?.let { (it * 1000).toLong() } ?: from)
                c.prepare()
                c.play()
            }
            return@use
        }
        c.play()
    }

    /** Puts an episode here without playing it, unless something plays by then. */
    fun show(e: Listed) = use { c ->
        model.scope.launch {
            if (c.playWhenReady || now?.key == e.key) return@launch
            val (item, from) = model.playable(e, paused = true)
            if (!c.isConnected || c.playWhenReady) return@launch
            c.setMediaItem(item, from)
            c.prepare()
        }
    }

    fun toggle() = use { c ->
        when {
            c.playWhenReady && c.playbackState != Player.STATE_IDLE -> c.pause()
            c.currentMediaItem == null -> model.resume()
            // After a problem, for example without a connection.
            // A preview may be finished by now, or closed.
            uri(c) == EARLY && early?.state?.let { it.complete || it.problem != null } != false -> again(c)
            c.playbackState == Player.STATE_IDLE -> { c.prepare(); c.play() }
            else -> c.play()
        }
    }

    /** Loads the same episode anew, after `move` has put its saved position in the right place. */
    suspend fun renew(move: (Server) -> Unit) {
        val e = now ?: return
        val c = controller?.takeIf { it.isConnected } ?: return model.changeNow(move)
        val playing = c.playWhenReady
        model.savePosition(e, position, duration).join()
        model.changeNow(move)
        val (item, from) = model.playable(e)
        if (!c.isConnected || now?.key != e.key) return
        c.setMediaItem(item, from)
        c.prepare()
        c.playWhenReady = playing
    }

    fun resume() = use { it.play() }
    fun pause() = use { it.pause() }

    private fun uri(c: MediaController) = c.currentMediaItem?.requestMetadata?.mediaUri?.scheme

    /** Goes on with the finished version if there is one, and else with the preview. */
    private fun again(c: MediaController) {
        val e = now ?: return
        model.scope.launch {
            model.savePosition(e, position, duration).join()
            val (item, from) = model.playable(e)
            if (!c.isConnected) return@launch
            if (item.requestMetadata.mediaUri?.scheme != EARLY || c.playbackState == Player.STATE_IDLE) {
                c.setMediaItem(item, from)
                c.prepare()
            }
            c.play()
        }
    }

    fun skip(seconds: Int) = use { c -> if (seconds < 0) c.seekBack() else c.seekForward() }
    fun seekTo(seconds: Double) = use { c -> c.seekTo((seconds * 1000).toLong()) }
    fun setPlaybackSpeed(new: Float) = model.setEffects(now?.key?.slug) { it.copy(speed = new) }
    fun stop() {
        model.sleep = null
        val c = controller?.takeIf { it.isConnected } ?: return
        c.pause()
        c.clearMediaItems()
    }
}

/** Plays in the background and shows the controls on the lock screen, headset and car. */
@OptIn(UnstableApi::class)
class PlaybackService : MediaLibraryService() {
    private lateinit var model: Model
    /** The sound of this phone. */
    private lateinit var phone: ExoPlayer
    /** The phone, or a Chromecast while there is one. */
    private lateinit var player: Player
    private lateinit var cast: CastItems
    private var session: MediaLibrarySession? = null
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate)

    override fun onCreate() {
        super.onCreate()
        model = (application as SubCast).model
        // Of a preview nobody knows the size.
        val extractors = DefaultExtractorsFactory().setConstantBitrateSeekingEnabled(true).setConstantBitrateSeekingAlwaysEnabled(true)
        val files = DefaultDataSource.Factory(this, model.http())
        val sources = DefaultMediaSourceFactory({ EarlySource(model, files.createDataSource()) }, extractors).setLoadErrorHandlingPolicy(Patience())
        val speech = AudioAttributes.Builder().setUsage(C.USAGE_MEDIA).setContentType(C.AUDIO_CONTENT_TYPE_SPEECH).build()
        phone = ExoPlayer.Builder(this, boost.renderers(this))
            .setMediaSourceFactory(sources)
            // The server may take long for the next part of a preview.
            .setStuckBufferingDetectionTimeoutMs(30 * 60_000)
            .setAudioAttributes(speech, true)
            .setHandleAudioBecomingNoisy(true)
            .setWakeMode(C.WAKE_MODE_NETWORK)
            .build()
        cast = CastItems(model)
        val browsing = Browsing(model, scope)
        player = try {
            CastPlayer.Builder(this).setLocalPlayer(phone)
                .setRemotePlayer(RemoteCastPlayer.Builder(this).setMediaItemConverter(cast).build())
                .setTransferCallback { from, to ->
                    CastPlayer.TransferCallback.DEFAULT.transferState(from, to)
                    // Nobody expects the phone to talk when the Chromecast is gone.
                    if (to === phone) to.pause()
                }.build()
        } catch (_: RuntimeException) {
            // Phones without Google's services have no Chromecast.
            phone
        }
        sound(model.effects(null))
        player.addListener(Watcher())
        val open = PendingIntent.getActivity(this, 0, Intent(this, MainActivity::class.java), PendingIntent.FLAG_IMMUTABLE)
        session = MediaLibrarySession.Builder(this, Skipping(player), browsing)
            .setSessionActivity(open)
            .setMediaButtonPreferences(buttons(model.prefs))
            .build()
        scope.launch { snapshotFlow { model.prefs }.collect { session?.setMediaButtonPreferences(buttons(it)) } }
        scope.launch { snapshotFlow { model.shows to model.effects(null) }.collect { sound(model.effects(slug())) } }
        scope.launch { while (true) { delay(500); leaveEnd() } }
        scope.launch { while (true) { delay(200); goOver() } }
        scope.launch { snapshotFlow { model.lists }.collectLatest { loadPlays() } }
        scope.launch { snapshotFlow { model.lists }.collectLatest { delay(1_000); session?.let(browsing::changed) } }
        scope.launch { snapshotFlow { model.sleep?.let { it::class } }.collectLatest { if (it == null) phone.volume = 1f else fallAsleep() } }
        scope.launch {
            while (true) {
                delay(10_000)
                if (player.isPlaying && !newCut()) { save(); count(); air() }
            }
        }
    }

    private fun buttons(p: Prefs): List<CommandButton> {
        fun button(icon: Int, command: Int, name: String) =
            CommandButton.Builder(icon).setPlayerCommand(command).setDisplayName(name).build()
        val back = when (p.skipBack) {
            5 -> CommandButton.ICON_SKIP_BACK_5
            10 -> CommandButton.ICON_SKIP_BACK_10
            15 -> CommandButton.ICON_SKIP_BACK_15
            30 -> CommandButton.ICON_SKIP_BACK_30
            else -> CommandButton.ICON_SKIP_BACK
        }
        val forward = when (p.skipForward) {
            5 -> CommandButton.ICON_SKIP_FORWARD_5
            10 -> CommandButton.ICON_SKIP_FORWARD_10
            15 -> CommandButton.ICON_SKIP_FORWARD_15
            30 -> CommandButton.ICON_SKIP_FORWARD_30
            else -> CommandButton.ICON_SKIP_FORWARD
        }
        return listOf(
            button(back, Player.COMMAND_SEEK_BACK, "Back ${p.skipBack} seconds"),
            button(forward, Player.COMMAND_SEEK_FORWARD, "Forward ${p.skipForward} seconds"),
        )
    }

    private val boost = Boost()

    /** Whether a Chromecast plays. */
    private fun away() = player.deviceInfo.playbackType == DeviceInfo.PLAYBACK_TYPE_REMOTE

    // The phone hands the audio over, so it has to stay awake even though it makes no sound.
    private val awake by lazy { getSystemService(PowerManager::class.java).newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "subcast:cast").apply { setReferenceCounted(false) } }
    @Suppress("DEPRECATION")
    private val wifi by lazy { getSystemService(WifiManager::class.java).createWifiLock(WifiManager.WIFI_MODE_FULL_HIGH_PERF, "subcast:cast").apply { setReferenceCounted(false) } }
    private fun stayAwake() {
        if (away() && player.isPlaying) { awake.acquire(6 * 3600_000L); wifi.acquire() }
        else { if (awake.isHeld) awake.release(); if (wifi.isHeld) wifi.release() }
    }
    private fun slug() = player.currentMediaItem?.listed()?.key?.slug

    private fun sound(e: Effects) {
        if (phone.skipSilenceEnabled != e.trim) { count(); phone.skipSilenceEnabled = e.trim }
        if (player.playbackParameters.speed != e.speed) player.setPlaybackSpeed(e.speed)
        boost.on = e.boost
    }

    /** What a Chromecast plays and how much of it is left. It forgets both at the end. */
    private var castEnd: Pair<MediaItem?, Long>? = null

    /** Where it was at the last look. */
    private var before = 0L

    /** Ends an episode early if its podcast is set so. Who jumps into the end wants to hear it. */
    private fun leaveEnd() {
        val at = player.currentPosition
        val from = before
        before = at
        if (away() && player.isPlaying && player.duration > 0) castEnd = player.currentMediaItem to player.duration - at
        val last = model.show(slug()).skipLast * 1000L
        if (last == 0L || !player.isPlaying || player.duration <= last * 2) return
        val end = player.duration - last
        if (from in 1..<end && at >= end && at - from < 5_000) finish()
    }

    /** The episode that has just ended. Its position does not count any more. */
    private var ended: String? = null

    /** Marks what plays as played and goes on with the next. */
    private fun finish(item: MediaItem? = player.currentMediaItem) {
        val e = item?.listed() ?: return
        if (ended == item.mediaId) return
        ended = item.mediaId
        scope.launch {
            model.changeNow { it.setPlayed(e, true) }
            // Without a next chapter, the end of the chapter is the end of the episode.
            val left = when (val s = model.sleep) {
                is Sleep.Episode -> if (s.left > 1) Sleep.Episode(s.left - 1) else null
                is Sleep.Chapter -> if (s.left > 1) Sleep.Chapter(s.left - 1) else null
                else -> s
            }
            val stop = left == null && model.sleep != null
            model.sleep = left
            val next = if (stop) null else model.lists.upNext.firstOrNull() ?: model.nextInList(e.key)
            if (next != null) start(next) else { player.pause(); player.clearMediaItems() }
            if (e.key.isFile && model.prefs.deletePlayedFiles) model.delete(listOf(e.key), fromServer = false)
        }
    }

    /** Follows the sleep timer until it ends or is turned off. */
    private suspend fun fallAsleep() {
        phone.volume = 1f
        var last = SystemClock.elapsedRealtime()
        var chapter: Int? = null
        jumped = true
        while (true) {
            delay(250)
            val now = SystemClock.elapsedRealtime()
            val real = (now - last) / 1000.0
            last = now
            (model.sleep as? Sleep.At)?.let {
                val left = (it.time - System.currentTimeMillis()) / 1000.0
                if (left <= 0) return wakeLater()
                phone.volume = (left / FADE).coerceAtMost(1.0).toFloat()
            }
            if (!player.isPlaying) continue
            when (val s = model.sleep) {
                is Sleep.After -> {
                    val left = s.left - real
                    if (left <= 0) return wakeLater()
                    phone.volume = (left / FADE).coerceAtMost(1.0).toFloat()
                    model.sleep = Sleep.After(left)
                }
                // A chapter that does not play is no chapter to stop in. Going over it counts them.
                is Sleep.Chapter -> if (chapters.isNotEmpty() && hop() == null) {
                    val here = chapters.indexOfLast { it <= player.currentPosition / 1000.0 + .05 }
                    // A jump leads to another chapter to stop after.
                    if (!jumped && chapter != null && here > chapter) {
                        if (s.left <= 1) return wakeLater()
                        model.sleep = Sleep.Chapter(s.left - 1)
                    }
                    chapter = here
                    jumped = false
                }
                else -> {}
            }
        }
    }

    private fun wakeLater() {
        player.pause()
        // Turned off, it also gives the sound back for the next time.
        model.sleep = null
    }

    /** Whether there was a jump since the sleep timer last looked. */
    private var jumped = false

    private class Hearing(val e: Listed, val since: Long, val speed: Float, val from: Long)

    /** What is heard, since when, how fast and from where. */
    private var hearing: Hearing? = null
    /** Milliseconds of the episode jumped over since then. */
    private var skipped = 0L

    /** Adds the time since the last call to the statistics. */
    private fun count() {
        val now = SystemClock.elapsedRealtime()
        val at = player.currentPosition
        hearing?.let { h ->
            val real = (now - h.since) / 1000.0
            val played = real * h.speed
            // The episode gets further than the speed explains where silence was left out.
            val trimmed = if (!phone.skipSilenceEnabled || away()) 0.0 else ((at - h.from - skipped) / 1000.0 - played).takeIf { it > .2 } ?: 0.0
            if (real > 0) model.heard(h.e, real, played + trimmed, trimmed)
        }
        skipped = 0
        val e = player.currentMediaItem?.listed()
        hearing = if (player.isPlaying && e != null) Hearing(e, now, player.playbackParameters.speed, at) else null
    }

    /** Where the chapters of what is playing begin. */
    private var chapters: List<Double> = emptyList()
    private var chaptersOf: EpisodeKey? = null
    private var titles: List<String> = emptyList()
    /** Whether each of them plays. */
    private var plays: List<Boolean> = emptyList()
    /** A chapter that the listener went to. It plays even if it was taken out. */
    private var wanted: Int? = null

    private fun chapterAt(at: Double) = chapters.indexOfLast { it <= at + .05 }.takeIf { it >= 0 }

    private suspend fun loadPlays() {
        val key = chaptersOf ?: return
        val of = titles
        val new = model.chaptersPlaying(key, of)
        if (key != chaptersOf || of !== titles || new == plays) return
        plays = new
        // What is being heard ends at once if it is not to play any more.
        wanted = null
    }

    /** Where to go on, in seconds, if what is heard now is to be left out. */
    private fun hop(): Double? {
        // Who looks for missed ads wants to hear everything.
        if (false !in plays || plays.size != chapters.size || !player.isPlaying || model.marking != null) return null
        val at = player.currentPosition / 1000.0
        val here = chapterAt(at)
        if (here != null && here == wanted) return null
        wanted = null
        return chapterJump(chapters, plays, at)
    }

    private fun goOver() {
        val to = hop() ?: return
        val e = player.currentMediaItem?.listed() ?: return
        val ms = if (to.isInfinite()) Long.MAX_VALUE else (to * 1000).toLong()
        // This also counts for the sleep timer.
        if (player.duration > 0 && ms >= player.duration - 1000) return finish()
        (model.sleep as? Sleep.Chapter)?.let {
            if (it.left <= 1) return wakeLater()
            model.sleep = Sleep.Chapter(it.left - 1)
        }
        model.skipped(e, (ms - player.currentPosition) / 1000.0)
        player.seekTo(ms)
    }

    private fun loadChapters() {
        val key = player.currentMediaItem?.listed()?.key
        val early = player.currentMediaItem?.requestMetadata?.mediaUri?.scheme == EARLY
        if (key == chaptersOf && !early) return
        chaptersOf = key.takeIf { !early }
        chapters = emptyList()
        titles = emptyList()
        plays = emptyList()
        wanted = null
        // Those of a preview come with the finished version.
        if (key == null || key.isFile || early) return
        scope.launch {
            val found = try { model.server?.episodeDetails(key)?.details?.chapters } catch (_: SubCastException) { null }
            if (key != chaptersOf) return@launch
            val all = found.orEmpty().sortedBy { it.start }
            chapters = all.map { it.start }
            titles = all.map { it.title }
            loadPlays()
        }
    }

    /** Tells the widgets what plays. */
    private fun air() {
        val e = player.currentMediaItem?.listed()
        val playing = player.playWhenReady && player.playbackState in listOf(Player.STATE_READY, Player.STATE_BUFFERING)
        val length = player.duration.takeIf { it > 0 }?.div(1000.0) ?: e?.duration ?: 0.0
        model.onAir = e?.let { OnAir(it, playing, player.currentPosition / 1000.0, length) }
        model.refreshWidgets()
    }

    override fun onGetSession(controllerInfo: MediaSession.ControllerInfo) = session

    override fun onDestroy() {
        save()
        count()
        scope.cancel()
        session?.release()
        player.release()
        phone.release()
        cast.close()
        if (awake.isHeld) awake.release()
        if (wifi.isHeld) wifi.release()
        model.onAir = model.onAir?.copy(playing = false)
        super.onDestroy()
    }

    private fun save(item: MediaItem? = player.currentMediaItem, at: Long = player.currentPosition) {
        val e = item?.listed() ?: return
        val known = player.duration.takeIf { it > 0 }?.div(1000.0) ?: e.duration
        val length = model.early?.takeIf { it.key == e.key }?.length(e.duration) ?: known ?: return
        // The end is not a position to come back to.
        if (player.playbackState != Player.STATE_ENDED && item?.mediaId != ended && at > 0) model.savePosition(e, at / 1000.0, length)
    }

    /** When it was last known to be what the server has. */
    private var looked = 0L
    private var glanced = 0L

    /** Goes over to the same words in the new audio if the server has cut what plays here again. */
    private suspend fun newCut(): Boolean {
        val item = player.currentMediaItem
        val e = item?.listed() ?: return false
        val streams = item.requestMetadata.mediaUri?.scheme.let { it == "http" || it == "https" }
        if (!streams || away()) return false
        val now = SystemClock.elapsedRealtime()
        if (now - looked < LOOK_AGAIN) {
            // Nobody has to wait for this to go on listening.
            if (!player.isPlaying || now - maxOf(looked, glanced) < GLANCE) return false
            glanced = now
            if (!model.cutAgain(e.key) || player.currentMediaItem != item) return false
        }
        looked = SystemClock.elapsedRealtime()
        val length = player.duration.takeIf { it > 0 }?.div(1000.0) ?: return false
        val playing = player.isPlaying
        // A jump during a pause may not be saved yet. A place that came from another device is not one in this audio.
        val own = model.lists.listened[e.key]?.let { abs(it.duration - length) <= 1 } != false
        if (playing || own) model.savePosition(e, player.currentPosition / 1000.0, length).join()
        val moved = model.keepPlace(e.key)
        if (player.currentMediaItem != item || playing && !player.playWhenReady) return false
        val heard = model.lists.listened[e.key]?.takeIf { !it.finished } ?: return false
        // Another device may have brought the new place already. The sound is still the old one.
        if (!moved && (playing || abs(heard.duration - length) <= 1)) return false
        renewing = true
        // It may have been downloaded meanwhile.
        player.setMediaItem(model.item(e), (heard.position * 1000).toLong())
        renewing = false
        player.prepare()
        player.playWhenReady = true
        chaptersOf = null
        loadChapters()
        return true
    }

    /** The old audio goes, and its place is saved already. */
    private var renewing = false

    private suspend fun start(e: Listed) {
        val (item, at) = model.playable(e)
        player.setMediaItem(item, at)
        player.prepare()
        player.play()
    }

    private inner class Watcher : Player.Listener {
        override fun onIsPlayingChanged(isPlaying: Boolean) {
            count()
            stayAwake()
            val e = player.currentMediaItem?.listed() ?: return
            if (!isPlaying) return save()
            model.settings.remember(e)
            model.tellOthers(e)
            // It leaves Up next only once it really plays.
            if (model.lists.upNext.any { it.key == e.key }) model.change { it.unqueue(e.key) }
        }

        override fun onDeviceInfoChanged(info: DeviceInfo) { stayAwake(); count() }

        override fun onEvents(player: Player, events: Player.Events) = air()

        override fun onPlaybackParametersChanged(new: PlaybackParameters) = count()

        override fun onPositionDiscontinuity(old: Player.PositionInfo, new: Player.PositionInfo, reason: Int) {
            if (reason != Player.DISCONTINUITY_REASON_SILENCE_SKIP) {
                jumped = true
                if (old.mediaItem?.mediaId == new.mediaItem?.mediaId) skipped += new.positionMs - old.positionMs
            }
            when (reason) {
                Player.DISCONTINUITY_REASON_SEEK -> if (player.playbackState == Player.STATE_READY && old.mediaItem?.mediaId == new.mediaItem?.mediaId) save()
                // Another episode took its place.
                Player.DISCONTINUITY_REASON_REMOVE -> old.mediaItem?.takeIf { !renewing && it.mediaId != ended }?.listed()?.let { e ->
                    val length = e.duration ?: model.lists.listened[e.key]?.duration
                    if (length != null && old.positionMs > 0 && old.positionMs < length * 1000 - 1000) {
                        model.savePosition(e, old.positionMs / 1000.0, length)
                    }
                }
            }
        }

        override fun onMediaItemTransition(mediaItem: MediaItem?, reason: Int) {
            count()
            jumped = true
            ended = null
            before = 0
            // Whoever put it here has just asked.
            looked = SystemClock.elapsedRealtime()
            if (mediaItem == null) model.closePreview()
            sound(model.effects(slug()))
            loadChapters()
        }

        override fun onPlaybackStateChanged(state: Int) {
            val rest = castEnd.takeIf { away() }
            if (state == Player.STATE_ENDED) finish(player.currentMediaItem ?: rest?.first)
            else if (state == Player.STATE_IDLE && rest != null && rest.second < 3_000) finish(rest.first)
            if (state == Player.STATE_ENDED || state == Player.STATE_IDLE) castEnd = null
        }

        override fun onPlayerError(error: PlaybackException) {
            val e = player.currentMediaItem?.listed()
            val early = generateSequence<Throwable>(error) { it.cause }.firstOrNull { it is EarlyException }
            if (early != null) return model.tell(early.message.orEmpty())
            model.tell(when (error.errorCode) {
                PlaybackException.ERROR_CODE_IO_BAD_HTTP_STATUS -> if (!model.served) "The publisher did not hand out ${e?.title}. Try again later." else "The server has no ad-free audio for ${e?.title}. Open the episode to process it."
                PlaybackException.ERROR_CODE_IO_NETWORK_CONNECTION_FAILED,
                PlaybackException.ERROR_CODE_IO_NETWORK_CONNECTION_TIMEOUT -> if (model.served) "Could not reach the server." else "Could not reach the publisher."
                PlaybackException.ERROR_CODE_IO_FILE_NOT_FOUND ->
                    if (e?.key?.isFile == true) "This file is no longer on the phone." else "The downloaded file is gone. Download it again."
                else -> "This episode could not be played (${error.errorCodeName})."
            })
        }
    }

    /** Next and previous on a headset move within the episode, as podcast apps do. */
    private inner class Skipping(player: Player) : ForwardingPlayer(player) {
        private val more = intArrayOf(COMMAND_SEEK_TO_NEXT, COMMAND_SEEK_TO_PREVIOUS)
        override fun getAvailableCommands() = super.getAvailableCommands().buildUpon().addAll(*more).build()
        override fun isCommandAvailable(command: Int) = command in more || super.isCommandAvailable(command)
        override fun getSeekBackIncrement() = model.prefs.skipBack * 1000L
        override fun getSeekForwardIncrement() = model.prefs.skipForward * 1000L
        override fun seekBack() = to(currentPosition - seekBackIncrement)
        override fun seekForward() {
            to(currentPosition + seekForwardIncrement)
            // That is not going to a certain chapter.
            wanted = null
        }
        override fun seekToNext() = key(true)
        override fun seekToPrevious() = key(false)
        override fun seekToNextMediaItem() = key(true)
        override fun seekToPreviousMediaItem() = key(false)

        override fun play() {
            val item = currentMediaItem
            val resumes = !playWhenReady && playbackState == STATE_READY && currentPosition > 0
            if (!resumes) return super.play()
            scope.launch {
                if (newCut()) return@launch
                val back = item?.listed()?.let { model.rewind(it.key) } ?: 0.0
                if (back > 0 && item == currentMediaItem) {
                    val before = wanted
                    seekTo((currentPosition - (back * 1000).toLong()).coerceAtLeast(0))
                    wanted = before
                }
                super.play()
            }
        }

        /** Nobody can jump to what the server has not made yet. */
        private fun ready() = model.early?.takeIf { it.key == currentMediaItem?.listed()?.key }?.let { ((it.core.state().ready - 1) * 1000).toLong().coerceAtLeast(0) }
        override fun seekTo(positionMs: Long) {
            wanted = chapterAt(positionMs / 1000.0)
            super.seekTo(positionMs.coerceAtMost(ready() ?: Long.MAX_VALUE))
        }

        private fun to(ms: Long) {
            val from = currentPosition
            val end = ready() ?: if (duration > 0) duration else Long.MAX_VALUE
            val at = ms.coerceIn(0, end)
            currentMediaItem?.listed()?.takeIf { at > from }?.let { model.skipped(it, (at - from) / 1000.0) }
            seekTo(at)
        }

        private fun key(forward: Boolean) {
            val at = currentPosition / 1000.0
            val chapter = if (!model.prefs.chapterKeys || chapters.isEmpty()) null
                else if (forward) chapterAfter(chapters.playing(plays), at) else chapterBefore(chapters, plays, at)
            if (chapter != null) to((chapter * 1000).toLong()) else if (forward) seekForward() else seekBack()
        }
    }
}
