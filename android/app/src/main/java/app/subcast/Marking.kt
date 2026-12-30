package app.subcast

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.graphics.ImageBitmap
import app.subcast.core.EpisodeKey
import app.subcast.core.Span
import app.subcast.core.Spot
import app.subcast.core.Spots
import app.subcast.core.SubCastException
import app.subcast.core.Wave
import app.subcast.core.closeView
import app.subcast.ui.image
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlin.math.abs

/** The shortest and the longest ad that can be marked, in seconds. */
private const val SHORTEST = 3.0
private const val LONGEST = 900.0
/** How much is heard before a mark and after it. */
private const val BESIDE = 4.0

/** Marked ads, in order and apart from each other, and which of them is chosen. */
data class Marks(val all: List<Spot> = emptyList(), val chosen: Int? = null) {
    val spot get() = chosen?.let(all::getOrNull)

    /** Puts one in its place. What another one covers is left to that one. */
    fun plus(new: Spot): Marks {
        var (start, end) = new.start to new.end
        for (m in all) {
            if (m.start <= start && m.end > start) start = m.end
            else if (m.start > start && m.start < end) end = m.start
        }
        // There is one already.
        if (end - start < SHORTEST) return copy(chosen = all.indexOfFirst { it.start <= start && start <= it.end }.takeIf { it >= 0 } ?: chosen)
        val sorted = (all + new.copy(start = start, end = end)).sortedBy { it.start }
        return Marks(sorted, sorted.indexOfFirst { it.start == start })
    }

    /** Moves one end, but not over the other one or into the next mark. */
    fun moved(i: Int, first: Boolean, to: Double, length: Double): Marks {
        val m = all.getOrNull(i) ?: return this
        val before = all.getOrNull(i - 1)?.end ?: 0.0
        val after = all.getOrNull(i + 1)?.start ?: length
        val new = if (first) m.copy(start = maxOf(minOf(maxOf(to, m.end - LONGEST), m.end - SHORTEST), before))
        else m.copy(end = minOf(maxOf(minOf(to, m.start + LONGEST), m.start + SHORTEST), after))
        return Marks(all.mapIndexed { n, s -> if (n == i) new else s }, i)
    }

    fun named(sponsor: String) = copy(all = all.mapIndexed { n, s -> if (n == chosen) s.copy(sponsor = sponsor) else s })

    fun without(i: Int): Marks {
        val left = all.filterIndexed { n, _ -> n != i }
        return Marks(left, if (left.isEmpty()) null else (i - 1).coerceAtLeast(0))
    }
}

/** Goes over to the new audio at the same words, once the server has cut the episode again. A copy on the phone stays as it is. */
private suspend fun Model.follow(key: EpisodeKey, ads: List<Spot>, before: Double) {
    val s = server ?: return
    val after = try { s.waitUntilCut(key, before) } catch (e: SubCastException) { return tell(e.text()) }
    if (s !== server) return
    changes++
    if (downloadOf(key) != null) return
    if (player.now?.key == key) player.renew { it.moveAfterCut(key, ads, before, after) }
    else changeNow { it.moveAfterCut(key, ads, before, after) }
    waves.renew(key)
}

/** The start or the end of a sentence if there is one within `reach` seconds. */
fun List<Double>.near(at: Double, reach: Double) = filter { abs(it - at) <= reach }.minByOrNull { abs(it - at) } ?: at

/** Marking the ads that the server missed, on the waveform of the player. */
class Marking(private val model: Model, val key: EpisodeKey) {
    /** Null until the server has answered. */
    var spots by mutableStateOf<Spots?>(null)
        private set
    var marks by mutableStateOf(Marks())
        private set
    var busy by mutableStateOf(false)
        private set
    var hearing by mutableStateOf(false)
        private set
    private var job: Job? = null

    /** The surroundings of the chosen mark, which are shown larger, and how they sound. */
    var view by mutableStateOf<Span?>(null)
        private set
    var near by mutableStateOf<Wave?>(null)
        private set
    private var looking: Job? = null
    /** The tones there, once they are known and if they are to be shown. */
    var tones by mutableStateOf<ImageBitmap?>(null)
        private set
    private var listening: Job? = null

    /** Not while an end is dragged, as the picture must not move under the finger. */
    private fun look() {
        val length = model.player.duration
        val new = marks.spot?.let { closeView(Span(it.start, it.end), length, view) }
        if (new == view) return
        looking?.cancel()
        listening?.cancel()
        listening = null
        view = new
        near = null
        tones = null
        lookAtTones()
        val server = model.server
        if (new == null || server == null) return
        looking = model.scope.launch {
            // Without it, the ends can still be moved.
            near = try { server.closeUp(key, model.downloadOf(key)?.path, length, new) } catch (_: SubCastException) { null }
        }
    }

    fun lookAtTones() {
        val (server, part) = (model.server ?: return) to (view ?: return)
        if (!model.prefs.spectrum || tones != null || listening?.isActive == true) return
        listening = model.scope.launch {
            // Without them, the waveform stays.
            tones = try { server.spectrumNear(key, model.downloadOf(key)?.path, model.player.duration, part)?.image() } catch (_: SubCastException) { null }
        }
    }

    /** What may be an ad and is not marked yet. */
    val offers get() = spots?.all.orEmpty().filter { s -> marks.all.all { it.end <= s.start || it.start >= s.end } }

    init {
        model.scope.launch {
            spots = try {
                model.server?.adSpots(key) ?: NONE
            } catch (e: SubCastException) {
                // They can still be marked by hand.
                model.tell(e.text())
                NONE
            }
        }
    }

    fun take(spot: Spot) { if (!busy) marks = marks.plus(spot); look() }
    fun choose(i: Int) { marks = marks.copy(chosen = i); look() }
    fun drag(i: Int, first: Boolean, to: Double) { if (!busy) marks = marks.moved(i, first, to, model.player.duration) }
    fun name(sponsor: String) { if (!busy) marks = marks.named(sponsor) }
    fun remove() { val i = marks.chosen; if (!busy && i != null) marks = marks.without(i); look() }

    /** It is let go. A sentence within this many seconds holds it. */
    fun drop(i: Int, first: Boolean, reach: Double) {
        val m = marks.all.getOrNull(i) ?: return
        val (at, ends) = if (first) m.start to spots?.starts else m.end to spots?.ends
        drag(i, first, ends.orEmpty().near(at, reach))
        look()
    }

    fun nudge(first: Boolean, by: Double) {
        val i = marks.chosen ?: return
        val m = marks.spot ?: return
        drag(i, first, (if (first) m.start else m.end) + by)
        look()
    }

    /** Another ad, where the player is. */
    fun here() {
        val server = model.server ?: return
        take(server.guessAd(spots ?: NONE, model.player.position, model.player.duration))
    }

    /** Plays what comes before the chosen mark and then what comes after it, as it will be once the ad is gone. Then goes back. */
    fun hear() {
        if (hearing) return stop()
        val m = marks.spot ?: return
        val p = model.player
        val parts = listOf((m.start - BESIDE).coerceAtLeast(0.0) to m.start, m.end to minOf(m.end + BESIDE, p.duration - 1)).filter { it.second - it.first > .2 }
        if (parts.isEmpty()) return
        val (back, playing) = p.position to p.playing
        hearing = true
        job = model.scope.launch {
            try {
                for ((from, to) in parts) {
                    p.seekTo(from)
                    p.resume()
                    // The player needs a moment to get there.
                    var patience = 500
                    while (patience-- > 0 && (p.loading || p.position !in from - 1..to)) { delay(20); p.tick() }
                    while (p.position < to && p.position >= from - 1 && (p.playing || p.loading)) { delay(20); p.tick() }
                    if (!p.playing) break
                }
            } finally {
                hearing = false
                if (p.now?.key == key) {
                    if (!playing) p.pause()
                    p.seekTo(back)
                }
            }
        }
    }

    fun stop() { job?.cancel(); job = null }

    /** Tells the server, and has it cut the episode again. */
    fun cut() {
        val server = model.server ?: return
        if (busy || marks.all.isEmpty()) return
        stop()
        val nameless = marks.all.indexOfFirst { it.sponsor.isBlank() }
        if (nameless >= 0) { choose(nameless); return model.tell("Name the sponsor. The server uses it to find its ads next time.") }
        busy = true
        val ads = if (marks.all.size == 1) "1 ad" else "${marks.all.size} ads"
        val (all, length) = marks.all to model.player.duration
        model.scope.launch {
            try {
                val problem = server.markAds(key, all, length)
                if (model.marking === this@Marking) model.marking = null
                model.tell(if (problem == null) "$ads noted. The server is cutting the episode again." else "$ads noted, but the episode could not be cut again. $problem")
                model.changes++
                model.refreshStatus()
                if (problem == null) model.scope.launch { model.follow(key, all, length) }
            } catch (e: SubCastException) {
                model.tell(e.text())
            } finally {
                busy = false
            }
        }
    }

    private companion object { val NONE = Spots(emptyList(), emptyList(), emptyList()) }
}
