package app.subcast

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.content.Context
import android.content.pm.ServiceInfo
import android.os.Build
import androidx.core.app.NotificationCompat
import androidx.work.Constraints
import androidx.work.CoroutineWorker
import androidx.work.ExistingWorkPolicy
import androidx.work.ForegroundInfo
import androidx.work.NetworkType
import androidx.work.OneTimeWorkRequestBuilder
import androidx.work.WorkManager
import androidx.work.WorkerParameters
import androidx.work.workDataOf
import app.subcast.core.DownloadProgress
import app.subcast.core.EpisodeKey
import app.subcast.core.Listed
import app.subcast.core.SubCastException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Semaphore
import kotlinx.coroutines.sync.withPermit
import kotlinx.coroutines.withContext

private fun name(key: EpisodeKey) = "download ${key.slug}/${key.episodeId}"

/** Downloads in the background, also when the app is closed. */
/** `quiet` is for what the listener did not ask for just now. */
fun Model.download(e: Listed, quiet: Boolean = false) {
    if (!quiet) {
        unarchive(e)
        // What the listener asks for is not cleared away.
        server?.address()?.let { settings.saveAutomatic(it, settings.automatic(it) - e.key) }
    }
    val network = if (settings.wifiOnly) NetworkType.UNMETERED else NetworkType.CONNECTED
    val request = OneTimeWorkRequestBuilder<DownloadWorker>()
        .setConstraints(Constraints(requiredNetworkType = network))
        .setInputData(workDataOf(
            "server" to server?.address(), "slug" to e.key.slug, "id" to e.key.episodeId,
            "title" to e.title, "podcast" to e.podcast, "duration" to (e.duration ?: -1.0),
        ))
        .build()
    downloading[e.key] = 0f
    WorkManager.getInstance(app).enqueueUniqueWork(name(e.key), ExistingWorkPolicy.KEEP, request)
    if (!quiet && settings.wifiOnly && app.getSystemService(android.net.ConnectivityManager::class.java).isActiveNetworkMetered) {
        tell("Waiting for Wi-Fi")
    }
}

fun Model.cancelDownload(key: EpisodeKey) {
    WorkManager.getInstance(app).cancelUniqueWork(name(key))
    downloading.remove(key)
}

class DownloadWorker(context: Context, params: WorkerParameters) : CoroutineWorker(context, params) {
    private val model = (context.applicationContext as SubCast).model
    private val title = inputData.getString("title").orEmpty()

    override suspend fun doWork(): Result {
        val key = EpisodeKey(inputData.getString("slug")!!, inputData.getString("id")!!)
        val duration = inputData.getDouble("duration", -1.0).takeIf { it > 0 }
        val episode = Listed(key, title, inputData.getString("podcast").orEmpty(), duration)
        return withContext(Dispatchers.Main) {
            model.start.await()
            // The listener may have connected to another server meanwhile.
            val server = model.server?.takeIf { it.address() == inputData.getString("server") }
                ?: return@withContext Result.failure()
            try {
                model.downloading[key] = 0f
                few.withPermit {
                    // Not allowed in every situation. The download then runs as ordinary work.
                    runCatching { setForeground(getForegroundInfo()) }
                    server.download(episode, object : DownloadProgress {
                        override fun at(bytes: ULong, total: ULong) {
                            val part = if (total > 0u) bytes.toFloat() / total.toFloat() else 0f
                            model.scope.launch { if (key in model.downloading) model.downloading[key] = part }
                        }
                    })
                    model.scope.launch { model.waves.arrived(key) }
                }
                model.downloaded()
                Result.success()
            } catch (e: SubCastException) {
                model.tell("$title: ${e.text()}")
                Result.failure()
            } finally {
                model.downloading.remove(key)
            }
        }
    }

    override suspend fun getForegroundInfo(): ForegroundInfo {
        val manager = applicationContext.getSystemService(NotificationManager::class.java)
        manager.createNotificationChannel(
            NotificationChannel("downloads", "Downloads", NotificationManager.IMPORTANCE_LOW)
        )
        val shown: Notification = NotificationCompat.Builder(applicationContext, "downloads")
            .setSmallIcon(R.drawable.ic_notification)
            .setContentTitle("Downloading")
            .setContentText(title)
            .setProgress(0, 0, true)
            .setOngoing(true)
            .build()
        val type = if (Build.VERSION.SDK_INT >= 29) ServiceInfo.FOREGROUND_SERVICE_TYPE_DATA_SYNC else 0
        return ForegroundInfo(id.hashCode(), shown, type)
    }

    private companion object {
        val few = Semaphore(2)
    }
}
