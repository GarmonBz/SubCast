package app.subcast

import android.content.Context
import androidx.work.BackoffPolicy
import androidx.work.Constraints
import androidx.work.CoroutineWorker
import androidx.work.ExistingWorkPolicy
import androidx.work.NetworkType
import androidx.work.OneTimeWorkRequestBuilder
import androidx.work.WorkManager
import androidx.work.WorkerParameters
import app.subcast.core.EpisodeKey
import app.subcast.core.EpisodeState
import app.subcast.core.Listed
import app.subcast.core.SubCastException
import java.util.concurrent.TimeUnit
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import org.json.JSONObject

/** An episode that is downloaded as soon as the server has removed its ads. */
data class Expected(val episode: Listed, val since: Long) {
    fun json(): JSONObject = JSONObject().put("slug", episode.key.slug).put("id", episode.key.episodeId)
        .put("title", episode.title).put("podcast", episode.podcast).put("duration", episode.duration ?: -1.0).put("since", since)

    companion object {
        fun read(o: JSONObject) = Expected(
            Listed(EpisodeKey(o.getString("slug"), o.getString("id")), o.getString("title"), o.getString("podcast"), o.getDouble("duration").takeIf { it > 0 }),
            o.getLong("since"),
        )
    }
}

enum class Next { Download, GiveUp, Wait }

private const val MINUTE = 60_000L

/** What to do about it now. The server may still show an old state right after it was asked. */
fun whatNext(state: EpisodeState?, since: Long, now: Long): Next = when (state) {
    is EpisodeState.Ready -> Next.Download
    is EpisodeState.Queued, is EpisodeState.Processing -> Next.Wait
    is EpisodeState.Failed -> if (now - since > MINUTE) Next.GiveUp else Next.Wait
    // Somebody stopped it, or it is gone.
    else -> if (now - since > 24 * 60 * MINUTE) Next.GiveUp else Next.Wait
}

/** Downloads an episode. One that still has its ads goes through the server first. */
fun Model.fetch(e: Listed, ready: Boolean, busy: Boolean = false) {
    if (e.key in expected || e.key in downloading || downloadOf(e.key) != null) return
    if (ready) return download(e)
    val s = server ?: return
    unarchive(e)
    keep(expected + (e.key to Expected(e, System.currentTimeMillis())))
    lookLater()
    ask("It downloads when its ads are removed") {
        try {
            if (!busy) it.process(e.key)
        } catch (x: SubCastException) {
            if (s === server) keep(expected - e.key)
            throw x
        }
        refreshStatus()
        changes++
    }
}

fun Model.expectNoMore(key: EpisodeKey) { if (key in expected) keep(expected - key) }

private fun Model.keep(all: Map<EpisodeKey, Expected>) {
    expected = all
    server?.address()?.let { settings.saveExpected(it, all.values) }
}

private val looking = Mutex()

/** Starts the downloads of what became ready. */
suspend fun Model.checkExpected() = looking.withLock {
    val s = server ?: return@withLock
    val running = status?.running?.map { it.key }.orEmpty()
    for ((key, wanted) in expected.filterKeys { it !in running }) {
        val found = try { s.episodeDetails(key).episode } catch (e: SubCastException) {
            // The server is away or wants a break. There is a next time.
            if (e is SubCastException.RateLimited || e is SubCastException.Other) return@withLock
            // It is gone from the server.
            null
        }
        if (s !== server) return@withLock
        // It may have been taken back while the server answered.
        if (key !in expected) continue
        when (whatNext(found?.state, wanted.since, System.currentTimeMillis())) {
            Next.Download -> { keep(expected - key); download(wanted.episode) }
            Next.GiveUp -> { keep(expected - key); tell("${wanted.episode.title}: the server could not remove its ads.") }
            Next.Wait -> {}
        }
    }
}

/** Looks again while the app is closed. */
private fun Model.lookLater() {
    val request = OneTimeWorkRequestBuilder<ExpectedWorker>()
        .setConstraints(Constraints(requiredNetworkType = NetworkType.CONNECTED))
        .setInitialDelay(5, TimeUnit.MINUTES)
        .setBackoffCriteria(BackoffPolicy.LINEAR, 5, TimeUnit.MINUTES)
        .build()
    // Starts over, so that a new episode does not get the long breaks of an old one.
    WorkManager.getInstance(app).enqueueUniqueWork("expected", ExistingWorkPolicy.REPLACE, request)
}

class ExpectedWorker(context: Context, params: WorkerParameters) : CoroutineWorker(context, params) {
    private val model = (context.applicationContext as SubCast).model

    override suspend fun doWork(): Result = withContext(Dispatchers.Main) {
        model.start.await()
        model.checkExpected()
        if (model.expected.isEmpty()) Result.success() else Result.retry()
    }
}
