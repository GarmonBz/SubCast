package app.subcast

import android.app.PendingIntent
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.pm.PackageInstaller
import android.os.Build
import android.os.SystemClock
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.core.content.IntentCompat
import app.subcast.core.DownloadProgress
import app.subcast.core.NewVersion
import app.subcast.core.SubCastException
import app.subcast.core.lookForUpdate
import java.io.File
import java.io.IOException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

private const val SIX_HOURS = 6 * 3600_000L

/** Offers a newer SubCast from GitHub and hands it to Android, which asks the listener before it installs it. */
class Updater(private val m: Model) {
    var new by mutableStateOf<NewVersion?>(null)
        private set
    /** From 0 to 1 while it comes in, and 1 while Android installs it. */
    var progress by mutableStateOf<Float?>(null)
    private var looked: Long? = null

    fun look() {
        val now = SystemClock.elapsedRealtime()
        if (progress != null || looked?.let { now - it < SIX_HOURS } == true) return
        looked = now
        m.scope.launch {
            // Nobody needs to hear that GitHub cannot be reached. The next start tries again.
            try { new = lookForUpdate() ?: new } catch (_: SubCastException) { looked = null }
        }
    }

    fun install() {
        val version = new ?: return
        if (progress != null) return
        progress = 0f
        m.scope.launch {
            val file = File(m.app.cacheDir, "update/SubCast.apk")
            try {
                val size = version.bytes().toFloat()
                version.fetch(file.path, object : DownloadProgress {
                    override fun at(bytes: ULong, total: ULong) { m.scope.launch { if (progress != null) progress = bytes.toFloat() / size } }
                })
                withContext(Dispatchers.IO) { hand(file) }
                progress = 1f
            } catch (e: SubCastException) {
                failed(e.text())
            } catch (e: IOException) {
                failed("The update could not be saved. ${e.text()}")
            } finally {
                file.delete()
            }
        }
    }

    private fun failed(why: String) { progress = null; m.tell(why) }

    private fun hand(file: File) {
        val installer = m.app.packageManager.packageInstaller
        val about = PackageInstaller.SessionParams(PackageInstaller.SessionParams.MODE_FULL_INSTALL)
        about.setAppPackageName(m.app.packageName)
        about.setSize(file.length())
        // After the first update from here, newer Androids need not ask any more.
        if (Build.VERSION.SDK_INT >= 31) about.setRequireUserAction(PackageInstaller.SessionParams.USER_ACTION_NOT_REQUIRED)
        val id = installer.createSession(about)
        try {
            installer.openSession(id).use { session ->
                session.openWrite("SubCast", 0, file.length()).use { out -> file.inputStream().use { it.copyTo(out) }; session.fsync(out) }
                // Android writes its answer into the intent.
                val flags = PendingIntent.FLAG_UPDATE_CURRENT or if (Build.VERSION.SDK_INT >= 31) PendingIntent.FLAG_MUTABLE else 0
                val answer = PendingIntent.getBroadcast(m.app, id, Intent(m.app, UpdateReceiver::class.java), flags)
                session.commit(answer.intentSender)
            }
        } catch (e: Exception) {
            installer.abandonSession(id)
            throw e
        }
    }

    fun answer(intent: Intent) {
        when (intent.getIntExtra(PackageInstaller.EXTRA_STATUS, PackageInstaller.STATUS_FAILURE)) {
            PackageInstaller.STATUS_PENDING_USER_ACTION -> {
                val question = IntentCompat.getParcelableExtra(intent, Intent.EXTRA_INTENT, Intent::class.java) ?: return
                m.app.startActivity(question.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
            }
            // Android closes the app to replace it.
            PackageInstaller.STATUS_SUCCESS -> {}
            PackageInstaller.STATUS_FAILURE_ABORTED -> progress = null
            PackageInstaller.STATUS_FAILURE_CONFLICT -> failed("Android did not accept the update, because it was signed by someone else than this SubCast.")
            else -> failed("Android did not install the update. ${intent.getStringExtra(PackageInstaller.EXTRA_STATUS_MESSAGE).orEmpty()}")
        }
    }
}

class UpdateReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) = (context.applicationContext as SubCast).model.updater.answer(intent)
}
