package app.subcast

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import app.subcast.core.EpisodeKey
import app.subcast.core.Listed
import app.subcast.core.Server
import app.subcast.core.SubCastException
import app.subcast.core.Video
import app.subcast.core.youtubeLink
import kotlinx.coroutines.launch

/** A YouTube link that was pasted in Discover or shared by another app, and what is behind it. */
class Linked(private val model: Model, val link: String) {
    val server: Server? = model.server
    var video by mutableStateOf<Video?>(null)
        private set
    /** YouTube is turned off on the server. */
    var off by mutableStateOf(false)
        private set
    var problem by mutableStateOf<String?>(null)
        private set
    /** Whether the server is doing what a button asked for. */
    var busy by mutableStateOf(false)
        private set
    var saved by mutableStateOf<EpisodeKey?>(null)
        private set

    init { look() }

    fun look() {
        off = false
        work { video = it.lookAtVideo(link); off = video == null }
    }

    fun allow() = work { it.allowVideos(); video = it.lookAtVideo(link); off = video == null }

    fun save(next: Boolean, then: () -> Unit = {}) = work {
        val new = it.saveVideo(link)
        if (new == null) { off = true; return@work }
        model.loadFeeds()
        val podcast = model.feeds.orEmpty().find { f -> f.slug == new.key.slug }?.name ?: "Single videos"
        if (next) model.change { s -> s.queue(Listed(new.key, new.title, podcast, new.duration), true) }
        saved = new.key
        model.changes++
        model.tell(when {
            next && new.isNew -> "Saved. It plays next, once its ads are removed."
            next -> "Your server has it already. It plays next."
            new.isNew -> "Saved in $podcast"
            else -> "Your server has this video already"
        })
        then()
    }

    fun follow() = work {
        val of = video ?: return@work
        val slug = it.followVideos(of)
        model.loadFeeds()
        video = of.copy(added = slug)
        model.tell("${of.title} is now on your MinusPod server")
    }

    private fun work(what: suspend (Server) -> Unit) {
        val s = server ?: return
        if (busy) return
        busy = true
        problem = null
        model.scope.launch {
            try { what(s) } catch (e: SubCastException) {
                problem = e.text()
                // Nobody sees it here any more.
                if (model.shared == null && model.stack.lastOrNull() !in listOf(Screen.Discover, Screen.Search)) model.tell(e.text())
            } finally { busy = false }
        }
    }
}

/** Takes what another app shares. Only YouTube links are of use. */
fun Model.receive(text: String) = scope.launch {
    val link = youtubeLink(text)
    start.await()
    if (link == null) return@launch tell("SubCast can only save YouTube links.")
    if (server != null && !served) return@launch tell("Saving YouTube videos needs a MinusPod server.")
    shared = link
    if (server == null) tell("Connect to your MinusPod server first, then you can save the video.")
}
