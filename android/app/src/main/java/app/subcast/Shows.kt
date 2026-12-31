package app.subcast

import app.subcast.core.Episode
import app.subcast.core.EpisodeKey
import app.subcast.core.EpisodeState
import app.subcast.core.Feed
import app.subcast.core.SubCastException
import java.time.LocalDate
import java.time.OffsetDateTime
import java.time.ZoneOffset
import kotlin.math.roundToInt
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import org.json.JSONObject

/** How something sounds. */
data class Effects(val speed: Float, val trim: Boolean, val boost: Boolean)

/** What is set for one podcast. */
data class Show(
    /** Tells about new episodes. */
    val notify: Boolean = false,
    /** Puts new episodes at the end of Up next. */
    val queue: Boolean = false,
    /** How many of its newest episodes are kept on the phone. */
    val download: Int = 0,
    /** Hours after which a played episode is archived, `NEVER`, or null for the same as everywhere. */
    val archive: Int? = null,
    /** Seconds that are left out at the start and the end of each episode. */
    val skipFirst: Int = 0,
    val skipLast: Int = 0,
    /** Null for the same as everywhere. */
    val effects: Effects? = null,
) {
    /** New episodes are looked out for one by one. */
    val watched get() = notify || queue

    /** Writes the part that is the same on all devices. What new episodes start is up to each device. */
    fun share(to: JSONObject): JSONObject {
        to.put("first", skipFirst).put("last", skipLast)
        archive?.let { to.put("archive", it) }
        // A float as a double has digits that nobody chose.
        effects?.let { to.put("speed", (it.speed * 100).roundToInt() / 100.0).put("trim", it.trim).put("boost", it.boost) }
        return to
    }
    fun shared(): String? = if (copy(notify = false, queue = false, download = 0) == Show()) null else share(JSONObject()).toString()
    fun with(o: JSONObject) = copy(
        archive = if (o.has("archive")) o.optInt("archive", NEVER) else null, skipFirst = o.optInt("first").coerceIn(0, 600), skipLast = o.optInt("last").coerceIn(0, 600),
        effects = if (o.has("speed")) Effects(o.optDouble("speed", 1.0).toFloat().coerceIn(.5f, 3f), o.optBoolean("trim"), o.optBoolean("boost")) else null,
    )

    companion object { const val NEVER = -1 }
}

/** What new episodes of a podcast can start by themselves, to choose for many podcasts at once. */
enum class Auto(val title: String, val about: String) {
    Notify("Notifications", "Tells you when a new episode is ready without ads."),
    Download("Automatic downloads", "Keeps the newest episodes on this phone, also while the app is closed."),
    Queue("Add to Up next", "New episodes line up at the end of Up next.");

    fun about(served: Boolean) = if (this == Notify && !served) "Tells you when there is a new episode." else about

    fun of(s: Show) = when (this) { Notify -> s.notify; Download -> s.download > 0; Queue -> s.queue }
    fun set(s: Show, on: Boolean) = when (this) {
        Notify -> s.copy(notify = on)
        Download -> s.copy(download = if (!on) 0 else s.download.coerceAtLeast(2))
        Queue -> s.copy(queue = on)
    }
}

/** The order of the podcasts. */
enum class Order(val title: String) { Server("As on the server"), Name("Name"), Newest("Newest episode"), Played("Recently played") }

/** Without a server there is no order of it. */
fun Order.here(served: Boolean) = if (this == Order.Server && !served) Order.Name else this

private fun moment(iso: String?): Long? = iso?.let {
    runCatching { OffsetDateTime.parse(it).toEpochSecond() }
        .recoverCatching { _ -> LocalDate.parse(it.take(10)).atStartOfDay().toEpochSecond(ZoneOffset.UTC) }.getOrNull()
}

/** `played` are the podcasts heard, the last one first. */
fun List<Feed>.ordered(by: Order, played: List<String> = emptyList()): List<Feed> = when (by) {
    Order.Server -> this
    Order.Name -> sortedBy { it.name.trim().lowercase().removePrefix("the ") }
    Order.Newest -> sortedByDescending { moment(it.latest) ?: Long.MIN_VALUE }
    Order.Played -> played.distinct().withIndex().associate { it.value to it.index }.let { at -> sortedBy { at[it.slug] ?: Int.MAX_VALUE } }
}

/** What is known of a podcast's episodes: when the newest came out, and which new ones are not ready yet. */
data class Seen(val latest: Long, val waiting: Set<String>)

/**
 * Finds the episodes that became ready since the last look, the oldest first. The first look at a
 * podcast finds nothing, and old episodes that are processed later are no news.
 */
fun news(all: List<Episode>, seen: Map<String, Seen>): Pair<List<Episode>, Map<String, Seen>> {
    val fresh = ArrayList<Episode>()
    val next = seen.toMutableMap()
    for ((slug, episodes) in all.groupBy { it.key.slug }) {
        val before = seen[slug]
        val latest = maxOf(before?.latest ?: 0, episodes.maxOf { moment(it.published) ?: 0 })
        val waiting = episodes.filter {
            if (before == null) it.state is EpisodeState.Queued || it.state is EpisodeState.Processing
            else it.key.episodeId in before.waiting || (moment(it.published) ?: 0) > before.latest
        }
        val (ready, not) = waiting.partition { before != null && it.state is EpisodeState.Ready }
        fresh += ready
        next[slug] = Seen(latest, not.map { it.key.episodeId }.toSet())
    }
    return fresh.sortedBy { moment(it.published) ?: 0 } to next
}

/** The newest episodes that are to be on the phone. Played and deleted ones do not make room for older ones. */
fun newest(all: List<Episode>, count: Int): List<Episode> =
    all.filter { it.state is EpisodeState.Ready }.sortedByDescending { moment(it.published) ?: 0 }.take(count)

private val looking = Mutex()

/** Looks for new episodes and does what the podcasts' settings say. */
suspend fun Model.checkNews() = looking.withLock {
    val s = server ?: return@withLock
    val address = s.address()
    val wanted = shows.filter { (slug, show) -> slug !in leaving && (show.watched || show.download > 0) }
    if (wanted.isEmpty()) return@withLock
    looked()
    val all = s.newReleases().filter { it.key.slug in wanted }
    if (s !== server) return@withLock

    val watched = wanted.filterValues { it.watched }.keys
    val (fresh, seen) = news(all.filter { it.key.slug in watched }, settings.seen(address).filterKeys { it in watched })
    settings.saveSeen(address, seen)
    val news = fresh.filter { lists.listened[it.key]?.finished != true && it.key !in lists.archived }
    val line = news.filter { e -> wanted.getValue(e.key.slug).queue && e.key != player.now?.key && lists.upNext.none { it.key == e.key } }
    if (line.isNotEmpty()) changeNow { on -> line.forEach { on.queue(it.listed(), false) } }
    for (e in news) if (wanted.getValue(e.key.slug).notify) announce(e)

    val mine = settings.automatic(address).toMutableSet()
    val keep = HashSet<EpisodeKey>()
    for ((slug, show) in wanted) for (e in newest(all.filter { it.key.slug == slug }, show.download)) {
        keep += e.key
        val done = lists.listened[e.key]?.finished == true || e.key in lists.archived
        if (done || e.key in downloading || downloadOf(e.key) != null) continue
        mine += e.key
        download(e.listed(), quiet = true)
    }
    // Only what came by itself goes by itself, and not while the listener still wants it.
    val busy = (lists.upNext + lists.inProgress + lists.starred).map { it.key } + listOfNotNull(player.now?.key)
    val old = mine.filter { it !in keep && (wanted[it.slug]?.download ?: 0) > 0 && it !in busy && all.any { e -> e.key.slug == it.slug } }
    val here = old.filter { downloadOf(it) != null }
    if (here.isNotEmpty()) {
        s.forgetDownloads(here)
        downloaded()
    }
    settings.saveAutomatic(address, mine.filter { it !in old || it in downloading }.toSet())
}

/** The same without waiting for it. The next look comes anyway if this one fails. */
fun Model.lookForNews() = scope.launch { try { checkNews() } catch (_: SubCastException) { } }
