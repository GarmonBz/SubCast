package app.subcast

import androidx.compose.runtime.mutableStateMapOf
import app.subcast.core.EpisodeKey
import app.subcast.core.SubCastException
import app.subcast.core.Wave
import kotlinx.coroutines.launch

/** How the episodes sound that are shown with their progress. */
class Waves(private val model: Model) {
    private val known = mutableStateMapOf<EpisodeKey, Wave>()
    private val asked = HashSet<EpisodeKey>()

    fun ready(key: EpisodeKey): Wave? = known[key]

    /** Asks once, and goes on when the screen that wanted it is gone. */
    fun want(key: EpisodeKey, urgent: Boolean) {
        val server = model.server ?: return
        val file = model.downloadOf(key)?.path
        if (key in known || !asked.add(key)) return
        model.scope.launch {
            try {
                val length = model.lists.listened[key]?.duration?.takeIf { it > 0 }
                val wave = server.wave(key, file, length, urgent)
                if (wave != null) known[key] = wave
            } catch (_: SubCastException) {
                asked.remove(key)
            }
        }
    }

    /** A copy on the phone can be measured even if the server could not tell. */
    fun arrived(key: EpisodeKey) { if (key !in known) asked.remove(key) }
}
