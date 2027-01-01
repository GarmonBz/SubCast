package app.subcast

import android.app.Application
import android.content.Intent
import android.net.ConnectivityManager
import android.net.Network
import android.net.Uri
import android.os.Build
import android.os.SystemClock
import android.provider.OpenableColumns
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.lifecycle.DefaultLifecycleObserver
import androidx.lifecycle.LifecycleOwner
import androidx.lifecycle.ProcessLifecycleOwner
import app.subcast.core.CountedPlaylist
import app.subcast.core.Download
import app.subcast.core.Episode
import app.subcast.core.EpisodeState
import app.subcast.core.EpisodeKey
import app.subcast.core.Feed
import app.subcast.core.Listed
import app.subcast.core.Lists
import app.subcast.core.ListSort
import app.subcast.core.PhoneStore
import app.subcast.core.Playlist
import app.subcast.core.Redo
import app.subcast.core.Server
import app.subcast.core.ServerStatus
import app.subcast.core.SubCastException
import app.subcast.core.trustCertificates
import java.io.ByteArrayOutputStream
import java.io.File
import java.io.InputStream
import java.security.KeyStore
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.async
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeoutOrNull
import org.json.JSONObject

/** Messages from the core are already written for the listener. */
fun Throwable.text(): String = when (this) {
    is SubCastException.Unauthorized -> reason
    is SubCastException.NotFound -> reason
    is SubCastException.RateLimited -> reason
    is SubCastException.Other -> reason
    else -> message ?: "Something went wrong."
}

/** The podcast that the listener's own files belong to, as the core calls it. */
const val FILES = "~files"
val EpisodeKey.isFile get() = slug == FILES

fun isAddress(text: String) = text.startsWith("http://") || text.startsWith("https://")

/** How old the index of all episodes may get while playlists are on screen, and otherwise. */
private const val FRESH = 5 * 60_000L
private const val FRESH_ENOUGH = 30 * 60_000L

fun Episode.listed() = Listed(key, title, podcast, duration)
fun Download.listed() = Listed(key, title, podcast, null)

sealed interface SyncState {
    data object Unknown : SyncState
    data object Done : SyncState
    /** Nothing here keeps progress for other devices. */
    data object Unavailable : SyncState
    data class Failed(val why: String) : SyncState
}

/** No list of podcasts is larger. */
private const val LIST_LIMIT = 10_000_000

private fun InputStream.readAtMost(limit: Int): ByteArray? {
    val out = ByteArrayOutputStream()
    val part = ByteArray(64 * 1024)
    while (true) {
        val n = read(part)
        if (n < 0) return out.toByteArray()
        out.write(part, 0, n)
        if (out.size() > limit) return null
    }
}

/** What the app knows and can do. Only touched from the main thread. */
class Model(val app: Application) {
    val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate)
    val settings = Settings(app)
    val art = Art(this)
    val waves = Waves(this)
    /** What New releases showed last, and of which server. */
    var released: Pair<Server, List<Episode>>? = null
    /** The preview that is in the player. */
    var early by mutableStateOf<Preview?>(null)
        private set
    val player = PlayerLink(this)
    val discover = Discover(this)
    val updater = Updater(this)
    /** The YouTube link that another app shared, until it is dealt with. */
    var shared by mutableStateOf<String?>(null)
    private var link: Linked? = null
    /** The last link is kept, so that turning the phone does not ask the server again. */
    fun linked(to: String): Linked = link?.takeIf { it.link == to && it.server === server } ?: Linked(this, to).also { link = it }

    var server by mutableStateOf<Server?>(null)
        private set
    /** A MinusPod server does the work. Without one, all that is about it is left out. */
    var served by mutableStateOf(true)
        private set
    /** How many podcasts of the server are not followed without it. Null if that is not known. */
    var toBring by mutableStateOf<Int?>(null)
        private set
    var bringing by mutableStateOf(false)
        private set
    private var changing = false
    private var loaded by mutableStateOf<List<Feed>?>(null)
    /** Without those that are about to be removed. */
    val feeds get() = loaded?.filter { it.slug !in leaving }
    /** Podcasts that go in a moment, unless the listener takes it back. */
    var leaving by mutableStateOf(emptySet<String>())
        private set
    private var goodbye: Job? = null
    /** The server no longer accepts the saved token. */
    var refused by mutableStateOf(false)
        private set
    var feedsProblem by mutableStateOf<String?>(null)
        private set
    var lists by mutableStateOf(Lists(emptyList(), emptyList(), emptyList(), emptyList(), emptyList(), emptyList(), emptyMap(), emptyMap(), emptyMap(), emptyMap(), emptyMap(), emptyMap()))
        private set
    /** The seconds that were cut out of each episode. */
    var cuts by mutableStateOf<Map<EpisodeKey, Double>>(emptyMap())
        private set
    var playlists by mutableStateOf<List<CountedPlaylist>>(emptyList())
        private set
    var folders by mutableStateOf<List<Folder>>(emptyList())
        private set
    /** Something that was just deleted and can be brought back. */
    class Dropped(val text: String, val undo: () -> Unit)
    var dropped by mutableStateOf<Dropped?>(null)
        private set
    private var forget: Job? = null
    /** The index of all episodes, which playlists and search use, is being read. */
    var indexing by mutableStateOf(false)
        private set
    private var indexed = 0L
    /** When the sound is to stop by itself. The service sees to it. */
    var sleep by mutableStateOf<Sleep?>(null)
    var prefs by mutableStateOf(settings.prefs)
        private set
    /** What is set for single podcasts, by their slug. */
    var shows by mutableStateOf(emptyMap<String, Show>())
        private set
    /** How many changes to them are on the way to the lists that all devices share. */
    private var sharing = 0
    var order by mutableStateOf(settings.order)
        private set
    var view by mutableStateOf(settings.view)
        private set
    var badges by mutableStateOf(settings.badges)
        private set
    private var arranged by mutableStateOf(settings.actions)
    /** Only a server can cut what it missed. */
    val actions get() = if (served) arranged else arranged - Action.Missed
    val review = Review(this)
    /** Set while the listener marks missed ads in the player. */
    var marking by mutableStateOf<Marking?>(null)
    private var speed by mutableFloatStateOf(settings.speed)
    private var lookedForNews = 0L
    /** The list that the last episode was started from, to go on with. */
    var playingFrom: List<Listed> = emptyList()
        private set
    var status by mutableStateOf<ServerStatus?>(null)
        private set
    /** Why [status] may be old. */
    var statusProblem by mutableStateOf<String?>(null)
        private set
    /** Goes up when episodes on the server may look different now. */
    var changes by mutableIntStateOf(0)
    /** Like [changes], after something was deleted. New releases knows that already, and asking for all of it is a lot of work for the server. */
    var removals by mutableIntStateOf(0)
    /** What the server is deleting right now. */
    var deleting by mutableStateOf(emptySet<EpisodeKey>())
    private var podcastsVersion: String? = null
    var sync by mutableStateOf<SyncState>(SyncState.Unknown)
        private set
    /** Goes up when something came in from other devices. */
    var exchanged by mutableIntStateOf(0)
        private set
    /** Downloads under way, from 0 to 1. */
    val downloading = mutableStateMapOf<EpisodeKey, Float>()
    /** To be downloaded once their ads are removed. */
    var expected by mutableStateOf<Map<EpisodeKey, Expected>>(emptyMap())
    val notices = Channel<String>(Channel.CONFLATED)
    val stack = mutableStateListOf<Screen>(Screen.Podcasts)
    var look by mutableStateOf(settings.look)
        private set
    var accent by mutableStateOf(settings.accent)
        private set
    var ready by mutableStateOf(false)
        private set
    /** The Server page shows progress and is refreshed more often. */
    var watchingServer = false
    /** The episode whose page is open while the server works on it or has it in its queue. */
    var following: EpisodeKey? = null

    private lateinit var library: PhoneStore
    /** One at a time and in order, so that quick taps cannot overtake each other. */
    private val database = Dispatchers.IO.limitedParallelism(1)
    val statusWanted = Channel<Unit>(Channel.CONFLATED)
    private val syncWanted = Channel<Unit>(Channel.CONFLATED)
    private var visible = false
    /** The server did not answer last time. What is on screen may be old or missing. */
    private var offline = false
    private var quietUntil = 0L
    private var syncing: Job? = null

    /** Done once the library is open and the last server is set. */
    val start = scope.async {
        val origin = settings.origin
        val last = withContext(Dispatchers.IO) {
            trustCertificates(trustedByPhone())
            val episodes = (app.getExternalFilesDir(null) ?: app.filesDir).resolve("episodes")
            library = PhoneStore.open(app.filesDir.path, episodes.path)
            if (origin == null) null else runCatching { library(origin).also(::setSyncService) }.getOrNull()
        }
        val address = last?.address() ?: settings.server
        server = last
        served = last?.hasServer() != false
        shows = settings.shows(address)
        expected = settings.expected(address).associateBy { it.episode.key }
        if (last != null) { archiveOld(); reload(); loadCuts(last) }
        ready = true
    }

    init {
        scope.launch {
            start.await()
            if (server != null) { loadFeeds(); offline = loaded == null }
            launch { syncLoop() }
            launch { statusLoop() }
        }
        app.getSystemService(ConnectivityManager::class.java)
            .registerDefaultNetworkCallback(object : ConnectivityManager.NetworkCallback() {
                override fun onAvailable(network: Network) { statusWanted.trySend(Unit) }
            })
        ProcessLifecycleOwner.get().lifecycle.addObserver(object : DefaultLifecycleObserver {
            override fun onStart(owner: LifecycleOwner) {
                visible = true
                scope.launch { start.await(); updater.look(); syncNow().join(); askPublishers(); if (SystemClock.elapsedRealtime() - lookedForNews > FRESH || lookedForNews == 0L) lookForNews() }
            }
            override fun onStop(owner: LifecycleOwner) {
                visible = false
                // Android may end the app before the time is up.
                removeNow()
                if (ready) syncNow()
            }
        })
    }

    private fun trustedByPhone(): List<ByteArray> {
        val store = KeyStore.getInstance("AndroidCAStore").apply { load(null) }
        return store.aliases().toList().mapNotNull { store.getCertificate(it)?.encoded }
    }

    fun tell(text: String) { notices.trySend(text) }

    fun setAppearance(new: Look) { settings.look = new; look = new; refreshWidgets() }
    fun paint(new: Accent) { settings.accent = new; accent = new; refreshWidgets() }

    /** Changes between how loud an episode is and which tones it has. */
    fun showSpectrum(on: Boolean) {
        set(prefs.copy(spectrum = on))
        marking?.lookAtTones()
        val now = player.now ?: return
        if (on && marking?.view == null && downloadOf(now.key) == null)
            tell("Download the episode to see the spectrum of all of it. Beside an ad that you mark it shows without that.")
    }

    fun set(new: Prefs) {
        val archive = new.archiveAfter != prefs.archiveAfter || new.archiveStarred != prefs.archiveStarred
        settings.prefs = new
        prefs = new
        if (archive) scope.launch { archiveOld(); reload() }
    }

    fun arrange(new: Order) { settings.order = new; order = new }
    fun showAs(new: View) { settings.view = new; view = new }
    fun badge(new: Badges) { settings.badges = new; badges = new }
    fun arrange(new: List<Action>) {
        // One that is out of sight keeps its place.
        val all = new.toMutableList()
        for (a in arranged) if (a !in all) all.add(arranged.indexOf(a).coerceAtMost(all.size), a)
        settings.actions = all
        arranged = all
    }

    fun show(slug: String?) = shows[slug] ?: Show()

    fun setShow(slug: String, change: (Show) -> Show) = setShows(listOf(slug), change)

    fun setShows(slugs: List<String>, change: (Show) -> Show) {
        val address = server?.address() ?: return
        val old = shows
        val new = old + slugs.associateWith { change(show(it)) }
        shows = new
        settings.saveShows(address, new)
        share(slugs.filter { new.getValue(it).shared() != old[it]?.shared() })
        // Who was not watched for a while starts anew, or everything since then would be news.
        val fresh = slugs.filter { new.getValue(it).watched && old[it]?.watched != true }.toSet()
        if (fresh.isNotEmpty()) settings.saveSeen(address, settings.seen(address) - fresh)
        if (slugs.any { new.getValue(it).archive != old[it]?.archive }) scope.launch { archiveOld(); reload() }
        if (fresh.isNotEmpty() || slugs.any { new.getValue(it).download != (old[it]?.download ?: 0) }) lookForNews()
    }

    private fun share(slugs: List<String>) {
        if (slugs.isEmpty()) return
        val all = slugs.associateWith { show(it).shared() }
        sharing++
        scope.launch {
            try { changeNow { s -> all.forEach { (slug, json) -> s.saveShared("podcast", slug, json) } } } finally { sharing-- }
        }
    }

    /** Takes over what other devices set for podcasts. */
    private fun takeShared(address: String) {
        if (sharing > 0) return
        if (!settings.sharesShows(address)) {
            settings.saveSharesShows(address)
            share(shows.filter { (slug, show) -> slug !in lists.podcasts && show.shared() != null }.keys.toList())
            if (sharing > 0) return
        }
        val new = (shows.keys + lists.podcasts.keys).associateWith {
            show(it).with(runCatching { JSONObject(lists.podcasts[it] ?: "{}") }.getOrDefault(JSONObject()))
        }.filterValues { it != Show() }
        if (new != shows) { shows = new; settings.saveShows(address, new) }
    }

    /** How a podcast sounds. */
    fun effects(slug: String?) = show(slug).effects ?: Effects(speed, prefs.trim, prefs.boost)

    /** Changes it for this podcast if it has its own sound, or else for all others. */
    fun setEffects(slug: String?, change: (Effects) -> Effects) {
        val new = change(effects(slug))
        if (slug != null && show(slug).effects != null) return setShow(slug) { it.copy(effects = new) }
        settings.speed = new.speed
        speed = new.speed
        if (new.trim != prefs.trim || new.boost != prefs.boost) set(prefs.copy(trim = new.trim, boost = new.boost))
    }

    /** What the player service has, for the widgets. */
    var onAir: OnAir? = null
    private var drawing: Job? = null

    /** Several changes in a row are drawn once. */
    fun refreshWidgets() {
        if (drawing?.isActive == true) return
        drawing = scope.launch { delay(300); drawing = null; drawWidgets() }
    }

    /** What played last, or what comes next if that is done. */
    fun lastOrNext(): Listed? {
        val last = settings.last.takeIf { it.isNotEmpty() }?.let { Listed(EpisodeKey(it[0], it[1]), it[2], it[3], null) }
        val heard = last?.let { lists.listened[it.key] }
        return last?.takeIf { heard?.finished != true }?.copy(duration = heard?.duration) ?: lists.upNext.firstOrNull() ?: last
    }

    fun resume() { lastOrNext()?.let { player.play(it) } }

    /** Goes on with this list when the episode ends, if the settings say so. */
    fun goOnWith(list: List<Listed>) { playingFrom = list }

    /** Lets go of the player if no screen needs it. */
    fun letGo() { if (!visible) player.release() }

    /** Opens what a notification is about. */
    fun follow(e: Listed, play: Boolean) = scope.launch {
        start.await()
        if (server == null) return@launch
        open(Screen.Episode(e))
        if (play) player.play(e)
    }

    // Navigation

    /** Opens one of the pages at the bottom. */
    fun tab(screen: Screen) { stack.clear(); stack.add(screen) }

    fun open(screen: Screen) {
        if (screen.isTab) stack.clear()
        if (stack.lastOrNull() != screen) stack.add(screen)
    }

    fun back() { if (stack.size > 1) stack.removeAt(stack.lastIndex) else open(Screen.Podcasts) }

    // The server

    /** Returns what went wrong, or null. */
    suspend fun connect(address: String, secret: String, password: Boolean): String? = try {
        val new = if (password && secret.isNotBlank()) {
            val old = settings.token(library.server(address, "").address())
            library.signIn(address, secret, "SubCast on ${Build.MODEL}", old)
        } else library.server(address, secret)
        // Before anything can fail, or the server keeps a token that nobody knows.
        if (password && secret.isNotBlank()) settings.saveToken(new.address(), new.token())
        val found = new.feeds()
        if (server != null && !served) leaveOrigin()
        settings.server = new.address()
        settings.saveToken(new.address(), new.token())
        settings.origin = Origin.Server
        enter(new, found)
        open(Screen.Podcasts)
        reload()
        syncNow()
        null
    } catch (e: CancellationException) {
        throw e
    } catch (e: Exception) {
        e.text()
    }

    private fun library(origin: Origin): Server = when (origin) {
        Origin.Publishers -> library.publishers()
        Origin.Server -> settings.server.let { library.server(it, settings.token(it)) }
    }

    private fun enter(new: Server, found: List<Feed>?) {
        setSyncService(new)
        server = new
        served = new.hasServer()
        shows = settings.shows(new.address())
        expected = settings.expected(new.address()).associateBy { it.episode.key }
        loaded = found
        feedsProblem = null
        refused = false
        status = null
        statusProblem = null
        sync = SyncState.Unknown
        quietUntil = 0
        toBring = null
        offline = false
        review.forget()
        art.forget()
        waves.forget()
        indexed = 0
        playingFrom = emptyList()
        cuts = emptyMap()
        scope.launch { loadCuts(new) }
    }

    /** Ends what goes on with the podcasts so far. Their place is saved before others take over. */
    private suspend fun leaveOrigin() {
        removeNow()
        forget?.cancel()
        dropped = null
        player.now?.let { if (player.duration > 0 && player.position > 0) savePosition(it, player.position, player.duration).join() }
        player.stop()
        // The player tells once more where it was.
        delay(400)
        settings.forgetLast()
    }

    /** Changes where the podcasts come from. What belongs to the other origin stays as it is. */
    fun choose(to: Origin) = scope.launch {
        start.await()
        if (changing || server != null && served == (to == Origin.Server)) return@launch
        // The change comes once the server has answered.
        if (to == Origin.Server && settings.server.isEmpty()) return@launch open(Screen.SignIn)
        changing = true
        try {
            val new = withContext(Dispatchers.IO) { library(to) }
            leaveOrigin()
            settings.origin = to
            enter(new, null)
            if (stack.lastOrNull() != Screen.Preferences) tab(Screen.Podcasts)
        } catch (e: SubCastException) {
            return@launch tell(e.text())
        } finally {
            changing = false
        }
        archiveOld()
        reload()
        loadFeeds()
        changes++
        syncNow()
        statusWanted.trySend(Unit)
    }

    /** Whether there is a server whose podcasts could come along. */
    val canBring get() = !served && settings.server.isNotEmpty()

    /** Finds out how many podcasts the server has that are not followed here. */
    suspend fun countToBring() {
        val s = server ?: return
        if (!canBring) return
        val n = try { s.stillToBring(withContext(Dispatchers.IO) { library(Origin.Server) }).toInt() } catch (_: SubCastException) { null }
        if (s === server) toBring = n
    }

    /** Follows what the server follows, with stars and progress where the episodes match. */
    fun bring() {
        if (bringing || !canBring) return
        bringing = true
        ask { s ->
            try {
                val b = s.bringAlong(withContext(Dispatchers.IO) { library(Origin.Server) })
                tell(brought(b.podcasts.toInt(), b.episodes.toInt(), b.failed.toInt()))
            } finally {
                bringing = false
            }
            if (s !== server) return@ask
            reload()
            loadFeeds()
            changes++
            indexed = 0
            countToBring()
        }
    }

    /** Without a server the app looks for new episodes itself, once an hour. */
    suspend fun askPublishers() {
        val s = server ?: return
        if (served) return
        val found = try { s.checkWhenDue(60u) } catch (_: SubCastException) { return }
        if (s !== server || found.newEpisodes == 0uL) return
        loadFeeds()
        changes++
        indexed = 0
        lookForNews()
    }

    /** Downloads and lists stay on the phone for the next time. */
    fun disconnect() {
        val s = server ?: return
        removeNow()
        player.stop()
        settings.saveToken(s.address(), "")
        settings.saveToken(settings.syncService, "")
        settings.server = ""
        settings.syncService = ""
        settings.syncResting = false
        settings.origin = null
        settings.forgetLast()
        server = null
        served = true
        expected = emptyMap()
        loaded = null
        refused = false
        status = null
        statusProblem = null
        sync = SyncState.Unknown
        open(Screen.Podcasts)
    }

    suspend fun loadFeeds() {
        val s = server ?: return
        try {
            val new = s.feeds()
            if (s === server) loaded = new
            // New episodes are counted as soon as the feeds are read.
            if (s === server && !served) reload()
            feedsProblem = null
            refused = false
        } catch (e: SubCastException) {
            refused = e is SubCastException.Unauthorized
            // An old list must not look like everything is fine.
            if (refused && loaded != null) tell(e.text())
            feedsProblem = e.text()
        }
    }

    /** What the listener asks for by pulling the list down. */
    suspend fun refresh() {
        loadFeeds()
        indexed = 0
        refreshIndex()
    }

    /** Something that asks the server. Problems are shown to the listener. */
    fun ask(done: String? = null, what: suspend (Server) -> Unit) {
        val s = server ?: return
        scope.launch {
            try {
                what(s)
                if (done != null) tell(done)
            } catch (e: SubCastException) {
                tell(e.text())
            }
        }
    }

    fun process(e: Episode) {
        unarchive(e.listed())
        ask("Removing ads from ${e.title}") { it.process(e.key); refreshStatus(); changes++ }
    }
    fun redo(key: EpisodeKey, how: Redo) = ask(when (how) {
        Redo.RECUT -> "The server is cutting it again"
        Redo.DETECT -> "The server is looking for ads again"
        Redo.AGAIN, Redo.FRESH -> "The server is starting it over"
    }) { it.redo(key, how); refreshStatus(); changes++ }

    fun evenOut(key: EpisodeKey) = ask("The server is evening out how loud it is") { it.evenOut(key); refreshStatus(); changes++ }

    /** What the server has evened out by now. A copy on this phone still has the old sound. */
    private suspend fun settleEvening(s: Server) {
        val all = try { s.settleEvening() } catch (_: SubCastException) { return }
        if (s !== server) return
        for (e in all) {
            val old = lists.downloads.find { it.key == e.key }
            if (e.done && old != null) download(old.listed(), quiet = true)
            tell(when {
                !e.done -> "The episode was not evened out"
                old != null -> "${old.title} is evened out. The new version replaces the one on this phone."
                else -> "The episode is evened out"
            })
        }
        if (all.isNotEmpty()) changes++
    }

    fun moveInLine(key: EpisodeKey, first: Boolean) =
        ask(if (first) "It is next on the server" else "It is last on the server") { it.moveInLine(key, first); refreshStatus() }

    /** The server is looking for new episodes, which can take minutes. */
    var checking by mutableStateOf(false)
        private set

    /** Has it look now, for one podcast or for all. */
    fun check(slug: String? = null) {
        if (checking || server == null) return
        checking = true
        ask { s ->
            try {
                val found = s.check(slug)
                val new = found.newEpisodes.toInt()
                tell((if (new == 0) "No new episodes." else if (new == 1) "Found 1 new episode." else "Found $new new episodes.") +
                    if (found.failed > 0u) " The ${if (served) "server" else "app"} could not read ${podcasts(found.failed.toInt())}." else "")
                loadFeeds()
                refreshStatus()
                changes++
            } finally {
                checking = false
            }
        }
    }
    fun cancel(key: EpisodeKey) {
        expectNoMore(key)
        ask { it.cancel(key); refreshStatus(); changes++ }
    }

    /** They leave the screen at once. The server is only told when the time for "Undo" is over. */
    fun removeFeeds(slugs: Set<String>) {
        removeNow()
        if (slugs.isEmpty()) return
        dropped = null
        leaving = slugs
        if (stack.any { it is Screen.Podcast && it.slug in slugs }) open(Screen.Podcasts)
        goodbye = scope.launch { delay(8_000); removeNow() }
    }

    fun keepFeeds() { goodbye?.cancel(); leaving = emptySet() }

    private fun removeNow() {
        val slugs = leaving.ifEmpty { return }
        goodbye?.cancel()
        loaded = loaded?.filter { it.slug !in slugs }
        leaving = emptySet()
        ask { s ->
            val gone = HashSet<String>()
            var problem: SubCastException? = null
            for (slug in slugs) try { s.removeFeed(slug); gone.add(slug) } catch (e: SubCastException) { problem = e }
            if (!player.local && player.now?.key?.slug in gone) player.stop()
            reload()
            loadFeeds()
            changes++
            putInFolder(gone, null)
            syncSoon()
            problem?.let { throw it }
            val kept = if (lists.downloads.any { it.key.slug in gone }) " Episodes you downloaded stay on this phone." else ""
            tell("Removed ${podcasts(gone.size)}${if (s.hasServer()) " from the server" else ""}.$kept")
        }
    }

    fun importOpml(from: Uri) = ask { s ->
        val file = withContext(Dispatchers.IO) {
            runCatching { app.contentResolver.openInputStream(from)?.use { it.readAtMost(LIST_LIMIT) } }.getOrNull()
        }
        if (file == null) return@ask tell("This file cannot be read as a list of podcasts.")
        tell("Importing. This can take a while.")
        val r = s.importOpml(file)
        loadFeeds()
        changes++
        tell(buildList {
            add("Imported ${podcasts(r.imported.toInt())}.")
            if (r.skipped > 0u) add("${r.skipped} were there already.")
            if (r.failed > 0u) add("${r.failed} could not be added.")
        }.joinToString(" "))
    }

    private var exported: ByteArray? = null

    /** Gets the list first, so that no empty file is left behind if the server does not answer. */
    fun prepareOpml(choosePlace: () -> Unit) = ask { exported = it.exportOpml(); choosePlace() }

    fun saveOpml(to: Uri?) {
        val list = exported
        exported = null
        if (to == null) return
        scope.launch {
            val done = list != null && withContext(Dispatchers.IO) {
                runCatching { app.contentResolver.openOutputStream(to)!!.use { it.write(list) } }.isSuccess
            }
            tell(if (done) "Podcasts exported." else "Could not save the file.")
        }
    }

    /** The publisher's own page. The server's addresses are private. `at` is a place to point to. */
    fun shareLink(key: EpisodeKey, at: Double? = null) = ask { s ->
        val found = s.episodeDetails(key)
        val link = found.details.link
        if (!link.startsWith("http://") && !link.startsWith("https://")) return@ask tell("The publisher gives no link for this episode.")
        share(if (at == null) link else shared(found.episode?.title ?: player.now?.title.orEmpty(), at, link, served))
    }

    fun share(text: String) {
        val send = Intent(Intent.ACTION_SEND).setType("text/plain").putExtra(Intent.EXTRA_TEXT, text)
        app.startActivity(Intent.createChooser(send, null).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
    }

    suspend fun refreshStatus() {
        val s = server ?: return
        val before = status?.running?.map { it.key }.orEmpty()
        // Only asked for where the whole line matters, as it asks more of the server.
        val waits = following?.let { it !in before } ?: false
        val new = try {
            s.status(watchingServer || waits)
        } catch (e: SubCastException) {
            if (s === server) statusProblem = e.text()
            throw e
        }
        if (s !== server) return
        val known = following?.takeIf { k -> status?.let { it.running + it.waiting }.orEmpty().any { it.key == k } }
        status = new
        statusProblem = null
        // Its page shows what came of it, even if it was done between two looks.
        if (known != null && known !in before && (new.running + new.waiting).none { it.key == known }) changes++
        if (expected.isNotEmpty()) scope.launch { checkExpected() }
        if (!new.running.map { it.key }.containsAll(before)) {
            changes++
            // There is something new to play, which the numbers on the covers count.
            indexed = 0
            lookForNews()
        }
    }

    private suspend fun statusLoop() {
        while (true) {
            var wait = 30_000L
            if (visible && server != null && !served) {
                // Nothing is at work anywhere, so there is only the hourly look.
                wait = 5 * 60_000L
                askPublishers()
                refreshIndex()
            } else if (visible && server != null) {
                try {
                    refreshStatus()
                    server?.let { settleEvening(it) }
                    if (offline) {
                        offline = false
                        loadFeeds()
                        changes++
                    }
                    refreshIndex()
                    // MinusPod allows 1000 of these an hour for everyone at one address, so also for a PC.
                    if (watchingServer || following != null || status?.running?.isNotEmpty() == true) wait = 10_000
                } catch (e: SubCastException) {
                    offline = offline || e is SubCastException.Other
                    if (e is SubCastException.RateLimited) wait = e.waitSecs.toLong().coerceIn(30, 3600) * 1000
                }
            }
            withTimeoutOrNull(wait) { statusWanted.receive() }
        }
    }

    // Lists on the phone

    private suspend fun loadCuts(s: Server) {
        val all = try { withContext(database) { s.timeCut() } } catch (_: SubCastException) { return }
        if (s === server) cuts = all
    }

    private suspend fun reload() {
        val s = server ?: return
        try {
            val (new, all) = withContext(database) { s.lists() to s.playlists() }
            if (s !== server) return
            lists = new
            playlists = all
            folders = new.folders.mapNotNull { (id, json) -> Folder.read(id, json) }.sorted()
            takeShared(s.address())
            refreshWidgets()
        } catch (e: SubCastException) {
            tell(e.text())
        }
    }

    /** Changes a list on the phone. */
    fun change(what: (Server) -> Unit) = scope.launch { changeNow(what) }

    suspend fun changeNow(what: (Server) -> Unit) {
        val s = server ?: return
        try {
            withContext(database) { what(s) }
        } catch (e: SubCastException) {
            tell(e.text())
        }
        archiveOld()
        reload()
        syncWanted.trySend(Unit)
    }

    /** Archives what was played long enough ago, if the settings say so. */
    private suspend fun archiveOld() {
        val s = server ?: return
        val own = shows.mapNotNull { (slug, show) -> show.archive?.let { slug to it.takeIf { h -> h != Show.NEVER }?.toUInt() } }.toMap()
        val hours = prefs.archiveAfter?.toUInt()
        if (hours == null && own.values.all { it == null }) return
        val starred = prefs.archiveStarred
        try { withContext(database) { s.archivePlayed(hours, starred, own) } } catch (e: SubCastException) { tell(e.text()) }
    }

    /** Asks the lists on the phone for something. */
    suspend fun <T> read(what: (Server) -> T): T? {
        val s = server ?: return null
        return withContext(database) { what(s) }
    }

    /** Statistics are not worth a message when they cannot be kept. */
    private fun count(what: (Server) -> Unit) { scope.launch { try { read(what) } catch (_: SubCastException) { } } }
    fun heard(e: Listed, real: Double, content: Double, trimmed: Double) = count { it.addHeard(e, real, content, trimmed) }
    fun skipped(e: Listed, seconds: Double) = count { it.addSkipped(e.key, seconds) }

    /** Where to go on with an episode, in seconds before where it was left. */
    suspend fun rewind(key: EpisodeKey): Double = if (!prefs.rewind) 0.0 else try {
        read { it.rewindAfterBreak(key) } ?: 0.0
    } catch (_: SubCastException) { 0.0 }

    fun keepSearch(words: String) = count { it.addSearch(words) }

    // Playlists

    /** Reads which episodes there are, if that was long ago. */
    fun refreshIndex(): Job? {
        val s = server ?: return null
        val looking = stack.any { it is Screen.Playlist || it == Screen.Playlists }
        val age = SystemClock.elapsedRealtime() - indexed
        if (indexing || loaded == null || indexed > 0 && age < if (looking) FRESH else FRESH_ENOUGH) return null
        indexing = true
        // Whatever comes of it, the next try has to wait.
        indexed = SystemClock.elapsedRealtime()
        return scope.launch {
            try {
                // A server that wants a break gets a minute.
                if (!s.refreshIndex() && s === server) indexed = SystemClock.elapsedRealtime() - FRESH_ENOUGH + 60_000
                if (s !== server) return@launch
                reload()
                loadCuts(s)
                changes++
                downloadWanted()
            } catch (_: SubCastException) {
                // Other parts of the app say when the server is away.
            } finally {
                indexing = false
            }
        }
    }

    fun looked() { lookedForNews = SystemClock.elapsedRealtime() }

    private suspend fun downloadWanted() {
        val wanted = try { read { it.wantedDownloads() } } catch (e: SubCastException) { tell(e.text()); null }
        for (e in wanted.orEmpty()) if (e.key !in downloading) download(e, quiet = true)
    }

    fun savePlaylist(p: Playlist) = scope.launch {
        val named = p.copy(name = p.name.trim().ifEmpty { "My playlist" })
        val id = try { read { it.savePlaylist(named) } } catch (e: SubCastException) { tell(e.text()); null } ?: return@launch
        reload()
        syncWanted.trySend(Unit)
        // The editor goes, and what it was about opens.
        if (stack.lastOrNull() is Screen.EditPlaylist) stack.removeAt(stack.lastIndex)
        if (p.id == 0L) open(Screen.Playlist(id))
        downloadWanted()
    }

    fun sortPlaylist(p: Playlist, by: ListSort) = change { it.savePlaylist(p.copy(sort = by)) }

    /** Makes a playlist of these episodes and opens it, ready for a name. */
    fun playlistOf(all: List<Listed>, name: String) = scope.launch {
        val new = Playlist(0, name, null, ListSort.BY_HAND, 0u, true)
        val id = try {
            read { s -> s.savePlaylist(new).also { s.changePlaylist(it, all, true) } }
        } catch (e: SubCastException) { tell(e.text()); null } ?: return@launch
        reload()
        syncWanted.trySend(Unit)
        open(Screen.Playlist(id))
        open(Screen.EditPlaylist(new.copy(id = id, name = "")))
    }

    fun putIn(p: Playlist, all: List<Listed>, add: Boolean) = scope.launch {
        val n = try { read { it.changePlaylist(p.id, all, add) } } catch (e: SubCastException) { tell(e.text()); null } ?: return@launch
        reload()
        syncWanted.trySend(Unit)
        changes++
        tell(when {
            add && n == 0u -> "Already in ${p.name}"
            add -> "Added ${episodes(n.toInt())} to ${p.name}"
            else -> "Took ${episodes(n.toInt())} out of ${p.name}"
        })
    }

    fun orderPlaylist(id: Long, keys: List<EpisodeKey>) = scope.launch { changeNow { it.orderPlaylist(id, keys) }; changes++ }

    fun movePlaylist(id: Long, by: Int) {
        val ids = playlists.map { it.playlist.id }.moved(id, by) ?: return
        change { it.orderPlaylists(ids) }
    }

    fun deletePlaylist(p: Playlist) {
        change { it.deletePlaylist(p.id, true) }
        offerUndo("Deleted the playlist ${p.name}.") { change { it.deletePlaylist(p.id, false) } }
        stack.removeAll { it == Screen.Playlist(p.id) || it is Screen.EditPlaylist }
        if (stack.isEmpty()) stack.add(Screen.Playlists)
    }

    fun bringBack() {
        val gone = dropped ?: return
        forget?.cancel()
        dropped = null
        gone.undo()
    }

    private fun offerUndo(text: String, undo: () -> Unit) {
        // Only one thing can be taken back at a time.
        removeNow()
        dropped = Dropped(text, undo)
        forget?.cancel()
        forget = scope.launch { delay(8_000); dropped = null }
    }

    // Folders

    private fun save(all: List<Folder>) {
        if (all.isNotEmpty()) change { s -> all.forEach { s.saveShared("folder", it.id, it.json()) } }
    }

    fun saveFolder(f: Folder) {
        val new = f.copy(name = f.name.trim().ifEmpty { "My folder" })
        save(moved(folders.filter { it.id != f.id }, f.slugs, null) + new)
        stack.removeAll { it is Screen.EditFolder }
    }

    /** Into no folder if there is none given. */
    fun putInFolder(slugs: Collection<String>, to: Folder?) = save(moved(folders, slugs, to?.id))

    /** The podcasts in it stay. */
    fun deleteFolder(f: Folder) {
        change { it.saveShared("folder", f.id, null) }
        stack.removeAll { it == Screen.Folder(f.id) || it is Screen.EditFolder }
        if (stack.isEmpty()) stack.add(Screen.Podcasts)
        offerUndo("Deleted the folder ${f.name}. Its podcasts are still here.") { save(listOf(f)) }
    }

    // Playing from a list

    /** Remembers the list, to go on with it if the settings say so. */
    fun play(e: Listed, from: List<Listed>) {
        if (from.any { it.key == e.key }) playingFrom = from
        player.play(e)
    }

    /** Plays a whole list. What was lined up waits behind it. */
    fun playAll(all: List<Listed>) {
        val first = all.firstOrNull() ?: return tell("None of these can be played yet.")
        val had = lists.upNext.isNotEmpty()
        change { s -> all.drop(1).asReversed().forEach { s.queue(it, true) } }
        play(first, all)
        if (had) tell("What was in Up next comes after this playlist.")
    }

    /** What the list that `key` was started from has next. */
    fun nextInList(key: EpisodeKey): Listed? {
        if (!prefs.autoplay) return null
        val rest = playingFrom.dropWhile { it.key != key }.drop(1)
        return rest.firstOrNull { lists.listened[it.key]?.finished != true }
    }

    // The listener's own files

    fun addFiles(all: List<Uri>) = scope.launch {
        if (all.isEmpty()) return@launch
        val s = server ?: return@launch
        tell(if (all.size == 1) "Copying the file" else "Copying ${all.size} files")
        val added = ArrayList<Listed>()
        var problem: String? = null
        for (uri in all) try {
            added.add(withContext(Dispatchers.IO) {
                val name = app.contentResolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)
                    ?.use { if (it.moveToFirst()) it.getString(0) else null }
                val copy = File.createTempFile("own", null, app.cacheDir)
                try {
                    app.contentResolver.openInputStream(uri)!!.use { from -> copy.outputStream().use { from.copyTo(it) } }
                    s.addFile(copy.path, name?.substringBeforeLast('.').orEmpty().ifEmpty { "Audio file" })
                } finally {
                    copy.delete()
                }
            }.listed())
        } catch (e: CancellationException) {
            throw e
        } catch (e: Exception) {
            problem = e.text()
        }
        if (prefs.queueFiles) changeNow { added.forEach { e -> it.queue(e, false) } } else reload()
        tell(problem ?: if (added.size == 1) "Added 1 file" else "Added ${added.size} files")
    }

    fun queue(e: Listed, first: Boolean) {
        change { it.queue(e, first) }
        tell(if (first) "Plays next" else "Added to Up next")
    }

    fun clearQueue() {
        val all = lists.upNext.map { it.key }
        if (all.isEmpty()) return
        change { it.clearQueue() }
        offerUndo("Cleared Up next.") {
            // It may have been started since.
            val playing = player.now?.key
            change { s -> s.restoreQueue(all.filter { it != playing }) }
        }
    }

    /** Which of these chapters play. */
    suspend fun chaptersPlaying(key: EpisodeKey, titles: List<String>): List<Boolean> = try {
        val s = server
        if (s == null || titles.isEmpty()) emptyList() else withContext(database) { s.chaptersPlaying(key, titles) }
    } catch (_: SubCastException) { emptyList() }

    private fun choose(what: (Server) -> Boolean) = scope.launch {
        var done = true
        changeNow { done = what(it) }
        if (!done) tell("One chapter has to play.")
    }

    fun chooseChapter(key: EpisodeKey, titles: List<String>, chapter: Int, play: Boolean) {
        choose { it.chooseChapter(key, titles, chapter.toUInt(), play) }
    }

    /** Leaves out the chapters called like this one in the whole podcast, or stops doing so. */
    fun skipChapterAlways(key: EpisodeKey, titles: List<String>, chapter: Int, skip: Boolean) {
        choose { it.skipChapterAlways(key, titles, chapter.toUInt(), skip) }
    }

    /** A podcast no longer leaves out the chapters with this name. */
    fun playChaptersNamed(slug: String, name: String) {
        change { it.skipChaptersNamed(slug, name, false) }
        offerUndo("“$name” plays again.") { change { it.skipChaptersNamed(slug, name, true) } }
    }

    fun queueAll(all: List<Listed>) {
        change { s -> all.forEach { s.queue(it, false) } }
        tell("Added ${episodes(all.size)} to Up next")
    }

    fun setPlayed(e: Listed, played: Boolean) = setPlayed(listOf(e), played)

    fun setPlayed(all: List<Listed>, played: Boolean) = scope.launch {
        // First, because closing saves the position it had reached.
        if (played && all.any { it.key == player.now?.key }) player.stop()
        changeNow { s -> all.forEach { s.setPlayed(it, played) } }
    }

    fun star(all: List<Listed>, on: Boolean) = change { s -> all.forEach { s.setStarred(it, on) } }

    fun archive(all: List<Listed>, on: Boolean) {
        change { s -> all.forEach { s.setArchived(it, on) } }
        tell(if (on) "Archived ${episodes(all.size)}" else "Back in New releases")
    }

    /** One episode. It may leave the list at once, so it can be taken back. */
    fun putAway(e: Listed, on: Boolean) {
        if (!on) return archive(listOf(e), false)
        change { it.setArchived(e, true) }
        offerUndo("Archived ${e.title}.") { change { it.setArchived(e, false) } }
    }

    /** Who wants an episode again wants to see it again. */
    fun unarchive(e: Listed) { if (e.key in lists.archived) change { it.setArchived(e, false) } }

    fun bookmark(e: Listed, at: Double, title: String) {
        val preview = player.early
        val length = player.duration
        change { it.addBookmark(e, at, title, length, preview?.core) }
        tell("Bookmark added at ${clock(at)}")
    }

    /** Whether an episode without finished audio can be heard already. */
    fun playsEarly(e: Episode) = e.state !is EpisodeState.Ready && (e.early || early?.key == e.key)

    /** Opens the preview of an episode if it has to be played that way, and lets go of any other. */
    suspend fun preview(key: EpisodeKey): Boolean {
        val s = server ?: return false
        val open = early?.takeIf { it.key == key }
        val had = open != null
        val wanted = !key.isFile && downloadOf(key) == null && try {
            withContext(Dispatchers.IO) { s.playsEarly(key) }
        } catch (_: SubCastException) {
            // The place is hardly off, and playing tells what is wrong.
            had
        }
        if (wanted && had) return true
        val new = if (!wanted) null else try {
            Preview(this, key, withContext(Dispatchers.IO) { s.openEarly(key, app.cacheDir.resolve("early").path) })
        } catch (e: SubCastException) {
            tell(e.text())
            null
        }
        closePreview()
        early = new
        if (!wanted) { waves.arrived(key); reload(); if (had) changes++ }
        return new != null
    }

    /** Moves the saved position to the same words if the server has cut the episode again since. Tells whether it had to. */
    suspend fun keepPlace(key: EpisodeKey): Boolean {
        val s = server ?: return false
        if (key.isFile) return false
        // Without it, the episode still plays.
        val moved = try { withContext(Dispatchers.IO) { s.keepPlace(key) } } catch (_: SubCastException) { false }
        if (moved && s === server) {
            reload()
            changes++
            waves.renew(key)
            syncWanted.trySend(Unit)
        } else moveBookmarks(key)
        return moved
    }

    /** Whether [keepPlace] is worth asking. This is far less work for the server. */
    suspend fun cutAgain(key: EpisodeKey): Boolean = server?.let { withContext(Dispatchers.IO) { it.cutAgain(key) } } == true

    /** Shows the bookmarks of an episode where they are now, after the server was asked how it is cut. */
    suspend fun moveBookmarks(key: EpisodeKey) { if (lists.bookmarks.any { it.episode.key == key }) reload() }

    fun closePreview() { early?.close(); early = null }

    fun savePosition(e: Listed, position: Double, duration: Double) = scope.launch {
        val s = server ?: return@launch
        val preview = early?.takeIf { it.key == e.key }
        try {
            val saved = withContext(database) {
                s.savePosition(e, position, duration).also { if (it && preview != null) s.noteEarly(preview.core, position) }
            }
            if (saved) {
                reload()
                // While it plays, the regular exchange is soon enough.
                if (!player.playing) syncWanted.trySend(Unit)
            }
        } catch (e: SubCastException) {
            tell(e.text())
        }
    }

    fun downloadOf(key: EpisodeKey) = lists.downloads.find { it.key == key && File(it.path).exists() }

    suspend fun downloaded() = reload()

    /** From the server or from this phone. The other copy stays. */
    fun delete(keys: List<EpisodeKey>, fromServer: Boolean) = ask { s ->
        // What plays loses its sound only if it comes from there.
        if (player.now?.key in keys && player.local != fromServer) player.stop()
        if (fromServer && keys.size > 1) tell("Deleting ${episodes(keys.size)} from the server.")
        if (fromServer) deleting = deleting + keys
        val r = try { s.delete(keys, !fromServer, fromServer).also { reload() } } finally { deleting = deleting - keys.toSet() }
        if (fromServer) removals++
        syncWanted.trySend(Unit)
        tell(deleted(r))
    }

    // Sync with other devices

    private fun setSyncService(s: Server) {
        val address = if (settings.syncResting) "" else settings.syncService
        s.useSyncService(address, settings.token(address))
    }

    /** Returns what went wrong, or null. */
    suspend fun useSyncService(address: String, token: String): String? {
        val s = server ?: return null
        syncing?.join()
        return try {
            s.useSyncService(address, token)
            val changed = s.sync()
            settings.syncService = address.trim()
            settings.syncResting = false
            settings.saveToken(address.trim(), token)
            sync = SyncState.Done
            follow(changed)
            null
        } catch (e: SubCastException) {
            runCatching { setSyncService(s) }
            if (e is SubCastException.NotFound) "There is no SubCast sync service at this address." else e.text()
        }
    }

    /** Tries MinusPod's own sync, and stays with it if that works. Returns what went wrong, or null. */
    suspend fun switchToMinusPod(): String? {
        val s = server ?: return null
        syncing?.join()
        return try {
            s.useSyncService("", "")
            val changed = s.sync()
            settings.syncResting = true
            sync = SyncState.Done
            follow(changed)
            null
        } catch (e: SubCastException) {
            runCatching { setSyncService(s) }
            syncWanted.trySend(Unit)
            if (e is SubCastException.NotFound) "Your MinusPod server has no sync of its own yet. It needs version 2.107.1 or newer. Nothing was changed."
            else e.text() + " Nothing was changed."
        }
    }

    fun backToSyncService() {
        settings.syncResting = false
        server?.let { runCatching { setSyncService(it) } }
        quietUntil = 0
        sync = SyncState.Unknown
        syncNow()
    }

    /** Podcasts that stay on this phone, because their address seems to hold a personal key. */
    var heldBack by mutableStateOf(0)
        private set

    fun shareHeldBack() = ask { s ->
        withContext(database) { s.shareHeldBack() }
        heldBack = 0
        syncNow()
    }

    fun stopSyncService() {
        settings.saveToken(settings.syncService, "")
        settings.syncService = ""
        settings.syncResting = false
        server?.let { runCatching { setSyncService(it) } }
        sync = SyncState.Unknown
        syncNow()
    }

    /** For changes that the other devices should see soon. */
    fun syncSoon() { syncWanted.trySend(Unit) }

    fun syncNow(): Job {
        syncing?.takeIf { it.isActive }?.let { return it }
        val s = server
        return scope.launch {
            if (s == null || System.currentTimeMillis() < quietUntil) return@launch
            // Publishers keep no progress.
            if (!served && (settings.syncService.isEmpty() || settings.syncResting)) { sync = SyncState.Unavailable; return@launch }
            try {
                val changed = s.sync()
                if (s !== server) return@launch
                sync = SyncState.Done
                follow(changed)
                takeOver()
            } catch (e: SubCastException) {
                sync = when {
                    e is SubCastException.NotFound && (settings.syncService.isEmpty() || settings.syncResting) -> SyncState.Unavailable
                    else -> SyncState.Failed(e.text())
                }
                if (e is SubCastException.RateLimited) {
                    quietUntil = System.currentTimeMillis() + e.waitSecs.toLong().coerceAtMost(3600) * 1000
                }
            }
        }.also { syncing = it }
    }

    private suspend fun follow(changed: List<EpisodeKey>?) {
        heldBack = server?.let { s -> withContext(database) { runCatching { s.heldBack() }.getOrNull() } }?.toInt() ?: 0
        if (changed == null) return
        exchanged++
        val before = lists.archived.toSet()
        // First what the other devices set for archiving.
        reload()
        if (lists.archived.any { it !in before }) removals++
        val version = server?.let { s -> withContext(database) { runCatching { s.podcastsVersion() }.getOrNull() } }
        if (version != podcastsVersion) { podcastsVersion = version; loadFeeds(); changes++; scope.launch { askPublishers() } }
        archiveOld()
        reload()
        // What plays here right now is never moved.
        val key = player.now?.key
        if (key != null && key in changed && !player.playing) {
            lists.listened[key]?.let { player.seekTo(it.position) }
        }
    }

    /** Tells the other devices what plays here, so that they can go on with it. */
    fun tellOthers(e: Listed) = scope.launch {
        val s = server ?: return@launch
        try {
            val (news, last) = withContext(database) { s.setPlaying(e) to s.playing() }
            last?.let { settings.handed = it.key.slug + "/" + it.key.episodeId }
            if (news) syncWanted.trySend(Unit)
        } catch (e: SubCastException) {
            tell(e.text())
        }
    }

    /**
     * Puts the episode that another device has started into the player, paused, to go on with it here.
     * What plays here right now is never replaced. While nobody looks, only the widget and the headset
     * go over to it, and the player follows when the app is opened.
     */
    private suspend fun takeOver() {
        val s = server ?: return
        val e = withContext(database) { runCatching { s.playing() }.getOrNull() } ?: return
        val id = e.key.slug + "/" + e.key.episodeId
        if (id == settings.handed || marking != null || player.away != null) return
        if (player.playing || onAir?.playing == true || player.now?.key == e.key) { settings.handed = id; return }
        // One that was heard before may only be reported as unfinished again a little later.
        if (lists.listened[e.key]?.finished == true) return
        settings.remember(e)
        if (!visible) return
        settings.handed = id
        // The server would start to work on a preview. That can wait until somebody wants to hear it.
        val early = downloadOf(e.key) == null && withContext(Dispatchers.IO) { runCatching { s.playsEarly(e.key) }.getOrDefault(false) }
        if (!early) player.show(e)
    }

    private suspend fun syncLoop() {
        while (true) {
            val wanted = withTimeoutOrNull(30_000) { syncWanted.receive() } != null
            // Several changes in a row go out together.
            if (wanted) delay(4_000)
            if (sync == SyncState.Unavailable) continue
            if (wanted || visible || player.playing) syncNow().join()
        }
    }
}
