package app.subcast

import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.graphics.BitmapFactory
import android.net.Uri
import androidx.core.app.NotificationCompat
import androidx.work.Constraints
import androidx.work.CoroutineWorker
import androidx.work.ExistingPeriodicWorkPolicy
import androidx.work.NetworkType
import androidx.work.PeriodicWorkRequestBuilder
import androidx.work.WorkManager
import androidx.work.WorkerParameters
import app.subcast.core.Episode
import app.subcast.core.EpisodeKey
import app.subcast.core.Listed
import app.subcast.core.SubCastException
import java.util.concurrent.TimeUnit
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

private const val NEWS = "new"

/** Looks for new episodes about every hour, also while the app is closed. */
fun lookEveryHour(context: Context) {
    val request = PeriodicWorkRequestBuilder<NewsWorker>(1, TimeUnit.HOURS)
        .setConstraints(Constraints(requiredNetworkType = NetworkType.CONNECTED)).build()
    WorkManager.getInstance(context).enqueueUniquePeriodicWork("news", ExistingPeriodicWorkPolicy.KEEP, request)
}

class NewsWorker(context: Context, params: WorkerParameters) : CoroutineWorker(context, params) {
    private val model = (context.applicationContext as SubCast).model

    override suspend fun doWork(): Result = withContext(Dispatchers.Main) {
        model.start.await()
        // What was played elsewhere is not wanted here any more.
        model.syncNow().join()
        model.askPublishers()
        try { model.checkNews() } catch (_: SubCastException) { }
        if (model.server != null && model.feeds == null) model.loadFeeds()
        if (model.playlists.any { it.playlist.autoDownload > 0u }) model.refreshIndex()?.join()
        // Without an answer, the next hour is soon enough.
        Result.success()
    }
}

fun Intent.with(e: Listed) = putExtra("slug", e.key.slug).putExtra("id", e.key.episodeId)
    .putExtra("title", e.title).putExtra("podcast", e.podcast).putExtra("duration", e.duration ?: -1.0)
    // Tells the intents of different episodes apart.
    .setData(Uri.fromParts("subcast", "${e.key.slug}/${e.key.episodeId}", null))

/** The episode that a notification was about. */
fun Intent.episode(): Listed? {
    val key = EpisodeKey(getStringExtra("slug") ?: return null, getStringExtra("id") ?: return null)
    return Listed(key, getStringExtra("title").orEmpty(), getStringExtra("podcast").orEmpty(), getDoubleExtra("duration", -1.0).takeIf { it > 0 })
}

/** Shows that an episode is new. */
suspend fun Model.announce(e: Episode) {
    val manager = app.getSystemService(NotificationManager::class.java)
    if (!manager.areNotificationsEnabled()) return
    manager.createNotificationChannel(NotificationChannel(NEWS, "New episodes", NotificationManager.IMPORTANCE_DEFAULT))
    val listed = e.listed()
    val flags = PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT
    fun page(play: Boolean) = PendingIntent.getActivity(app, if (play) 1 else 0,
        Intent(app, MainActivity::class.java).with(listed).putExtra("play", play).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK), flags)
    fun order(what: String) = PendingIntent.getBroadcast(app, 0, Intent(app, NewsReceiver::class.java).setAction(what).with(listed), flags)
    val cover = art.file(Cover.OfFeed(e.key.slug))
    val picture = cover?.let { withContext(Dispatchers.Default) { BitmapFactory.decodeByteArray(it, 0, it.size) } }
    val shown = NotificationCompat.Builder(app, NEWS)
        .setSmallIcon(R.drawable.ic_new_episode)
        .setLargeIcon(picture)
        .setContentTitle(e.title)
        .setContentText(e.podcast)
        .setCategory(NotificationCompat.CATEGORY_RECOMMENDATION)
        .setAutoCancel(true)
        .setContentIntent(page(false))
        .addAction(0, "Play", page(true))
        .addAction(0, "Play next", order(NewsReceiver.QUEUE))
        .apply { if (show(e.key.slug).download == 0) addAction(0, "Download", order(NewsReceiver.DOWNLOAD)) }
        .build()
    manager.notify(NEWS, e.key.hashCode(), shown)
}

fun Model.silence(key: EpisodeKey) = app.getSystemService(NotificationManager::class.java).cancel(NEWS, key.hashCode())

/** The buttons of a notification that need no screen. */
class NewsReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        val e = intent.episode() ?: return
        val model = (context.applicationContext as SubCast).model
        val pending = goAsync()
        model.scope.launch {
            try {
                model.start.await()
                model.silence(e.key)
                when (intent.action) {
                    QUEUE -> model.changeNow { it.queue(e, true) }
                    DOWNLOAD -> model.download(e)
                }
            } finally {
                pending.finish()
            }
        }
    }

    companion object {
        const val QUEUE = "app.subcast.QUEUE"
        const val DOWNLOAD = "app.subcast.DOWNLOAD"
    }
}
