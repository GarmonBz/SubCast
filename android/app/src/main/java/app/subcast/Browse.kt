package app.subcast

import android.net.Uri
import android.os.Bundle
import androidx.annotation.OptIn
import androidx.media3.common.C
import androidx.media3.common.MediaItem
import androidx.media3.common.MediaMetadata
import androidx.media3.common.util.UnstableApi
import androidx.media3.session.LibraryResult
import androidx.media3.session.MediaConstants
import androidx.media3.session.MediaLibraryService.LibraryParams
import androidx.media3.session.MediaLibraryService.MediaLibrarySession
import androidx.media3.session.MediaSession
import app.subcast.core.Episode
import app.subcast.core.EpisodeKey
import app.subcast.core.Feed
import app.subcast.core.Listed
import app.subcast.core.Sort
import app.subcast.core.SubCastException
import app.subcast.ui.playable
import com.google.common.collect.ImmutableList
import com.google.common.util.concurrent.ListenableFuture
import com.google.common.util.concurrent.SettableFuture
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.launch

/** The car and the assistant. Others may press play, but learn nothing about what is listened to. */
private val GUESTS = setOf(
    "com.google.android.projection.gearhead", "com.google.android.googlequicksearchbox",
    "com.google.android.carassistant", "com.google.android.apps.gemini", "com.google.android.wearable.app",
)

private const val ROOT = "dir:root"
private const val LISTEN = "dir:listen"
private const val NEW = "dir:new"
private const val PODCASTS = "dir:podcasts"
private const val LIBRARY = "dir:library"
private const val PHONE = "dir:phone"
private const val STARRED = "dir:starred"
private const val PODCAST = "dir:podcast:"
private const val PLAYLIST = "dir:playlist:"
private const val FOLDER = "dir:folder:"

/** What a car shows of the app, and how it finds things to play. */
@OptIn(UnstableApi::class)
open class Browsing(private val model: Model, private val scope: CoroutineScope) : MediaLibrarySession.Callback {
    /** The lists shown last, to know an episode again and to go on with its list. */
    private val shown = LinkedHashMap<String, List<Listed>>()

    private fun remember(id: String, all: List<Listed>) {
        shown.remove(id)
        shown[id] = all
        if (shown.size > 12) shown.remove(shown.keys.first())
    }

    private fun <T> future(what: suspend () -> T): ListenableFuture<T> {
        val result = SettableFuture.create<T>()
        scope.launch {
            try {
                model.start.await()
                result.set(what())
            } catch (e: CancellationException) {
                result.cancel(false)
                throw e
            } catch (e: Exception) {
                result.setException(e)
            }
        }
        return result
    }

    protected fun knows(by: MediaSession.ControllerInfo) =
        by.packageName == model.app.packageName || by.isTrusted || by.isPackageNameVerified && by.packageName in GUESTS

    private fun folder(id: String, title: String, icon: Uri? = null, type: Int = MediaMetadata.MEDIA_TYPE_FOLDER_MIXED, grid: Boolean = false, about: String? = null) =
        MediaItem.Builder().setMediaId(id).setMediaMetadata(
            MediaMetadata.Builder().setTitle(title).setSubtitle(about).setIsBrowsable(true).setIsPlayable(false).setMediaType(type).setArtworkUri(icon)
                .setExtras(Bundle().apply {
                    if (grid) putInt(MediaConstants.EXTRAS_KEY_CONTENT_STYLE_BROWSABLE, MediaConstants.EXTRAS_VALUE_CONTENT_STYLE_GRID_ITEM)
                }).build()
        ).build()

    private fun podcast(f: Feed) = folder(PODCAST + f.slug, f.name, Covers.of(f.slug), MediaMetadata.MEDIA_TYPE_PODCAST, about = f.author)

    private fun drawing(name: String) = Uri.parse("android.resource://${model.app.packageName}/drawable/$name")

    private fun episode(e: Listed, group: String? = null): MediaItem {
        val heard = model.lists.listened[e.key]
        return model.item(e, Bundle().apply {
            if (group != null) putString(MediaConstants.EXTRAS_KEY_CONTENT_STYLE_GROUP_TITLE, group)
            putInt(MediaConstants.EXTRAS_KEY_COMPLETION_STATUS, when {
                heard?.finished == true -> MediaConstants.EXTRAS_VALUE_COMPLETION_STATUS_FULLY_PLAYED
                heard != null && heard.position > 0 -> MediaConstants.EXTRAS_VALUE_COMPLETION_STATUS_PARTIALLY_PLAYED
                else -> MediaConstants.EXTRAS_VALUE_COMPLETION_STATUS_NOT_PLAYED
            })
            if (heard != null && !heard.finished && heard.duration > 0) putDouble(MediaConstants.EXTRAS_KEY_COMPLETION_PERCENTAGE, (heard.position / heard.duration).coerceIn(0.0, 1.0))
        })
    }

    private fun here() = model.lists.downloads.map { it.key }.toSet()

    /** Nothing where there is no such folder. */
    private suspend fun children(id: String): List<MediaItem>? {
        val s = model.server ?: return null
        val lists = model.lists
        fun episodes(all: List<Listed>, group: String? = null) = all.also { remember(id, it) }.map { episode(it, group) }
        fun ready(all: List<Episode>) = all.playable(here())
        suspend fun feeds() = model.feeds ?: run { model.loadFeeds(); model.feeds }.orEmpty()
        return when {
            id == ROOT -> listOf(
                folder(LISTEN, "Listen", drawing("ic_queue")), folder(NEW, "New", drawing("ic_new")),
                folder(PODCASTS, "Podcasts", drawing("ic_podcasts"), MediaMetadata.MEDIA_TYPE_FOLDER_PODCASTS, grid = true), folder(LIBRARY, "Library", drawing("ic_library")),
            )
            id == LISTEN -> {
                val line = lists.upNext.map { it.key }.toSet()
                val begun = lists.inProgress.filter { it.key !in line }
                episodes(lists.upNext, "Up next") + begun.map { episode(it, "In progress") }.also { remember("$LISTEN:begun", begun) }
            }
            id == NEW -> episodes(ready(s.newReleases()).filter { it.key !in lists.archived && it.key.slug !in model.leaving && lists.listened[it.key]?.finished != true }.take(60))
            id == PODCASTS -> shelves(feeds(), model.folders, model.order).mapNotNull {
                when (it) {
                    is Shelf.Single -> podcast(it.feed)
                    is Shelf.Of -> it.feeds.firstOrNull()?.let { first ->
                        folder(FOLDER + it.folder.id, it.folder.name, Covers.of(first.slug), MediaMetadata.MEDIA_TYPE_FOLDER_PODCASTS, grid = true, about = podcasts(it.feeds.size))
                    }
                }
            }
            id.startsWith(FOLDER) -> shelves(feeds(), model.folders, model.order).filterIsInstance<Shelf.Of>()
                .find { it.folder.id == id.removePrefix(FOLDER) }?.feeds?.map(::podcast)
            id == LIBRARY -> listOfNotNull(folder(PHONE, "On this phone"), folder(STARRED, "Starred").takeIf { model.playlists.none { it.playlist.name == "Starred" } }) +
                model.playlists.map { folder(PLAYLIST + it.playlist.id, it.playlist.name, type = MediaMetadata.MEDIA_TYPE_PLAYLIST, about = episodes(it.episodes.toInt())) }
            id == PHONE -> episodes(lists.downloads.map { it.listed() })
            id == STARRED -> episodes(lists.starred)
            id.startsWith(PODCAST) -> episodes(ready(s.episodes(id.removePrefix(PODCAST), "", Sort.NEWEST, 0uL, 50u).episodes))
            id.startsWith(PLAYLIST) -> episodes(ready(model.read { it.playlistEpisodes(id.removePrefix(PLAYLIST).toLong()) }.orEmpty()))
            else -> null
        }
    }

    /** Podcasts and episodes with these words in the title. */
    private suspend fun search(words: String): Pair<List<MediaItem>, List<Listed>> {
        val found = model.read { it.findHere(words) } ?: return emptyList<MediaItem>() to emptyList()
        val feeds = model.feeds.orEmpty().filter { it.slug in found.podcasts }
        val episodes = found.episodes.playable(here()).also { remember("search", it) }
        return feeds.map(::podcast) to episodes
    }

    /** What to play when someone says so without choosing: the podcast's newest that was not heard yet. */
    private suspend fun spoken(words: String): Listed? {
        if (words.isBlank()) return model.lastOrNext()
        val (podcasts, episodes) = search(words)
        val slug = podcasts.firstOrNull()?.mediaId?.removePrefix(PODCAST) ?: return episodes.firstOrNull()
        children(PODCAST + slug)
        val all = shown[PODCAST + slug].orEmpty()
        return all.firstOrNull { model.lists.listened[it.key]?.finished != true } ?: all.firstOrNull() ?: episodes.firstOrNull()
    }

    /** The episode with this id, with the list it was chosen from. */
    private suspend fun find(id: String): Pair<Listed, List<Listed>>? {
        val (slug, episode) = id.split('/').takeIf { it.size == 2 } ?: return null
        val key = EpisodeKey(slug, episode)
        for (list in shown.values.reversed()) list.find { it.key == key }?.let { return it to list }
        val lists = model.lists
        (lists.upNext + lists.inProgress + lists.starred + lists.downloads.map { it.listed() }).find { it.key == key }?.let { return it to emptyList() }
        if (key.isFile) return null
        return model.server?.episodeDetails(key)?.episode?.let { it.listed() to emptyList() }
    }

    override fun onGetLibraryRoot(session: MediaLibrarySession, by: MediaSession.ControllerInfo, params: LibraryParams?): ListenableFuture<LibraryResult<MediaItem>> = future {
        if (!knows(by)) LibraryResult.ofError(LibraryResult.RESULT_ERROR_PERMISSION_DENIED)
        else LibraryResult.ofItem(folder(ROOT, "SubCast"), params)
    }

    override fun onGetItem(session: MediaLibrarySession, by: MediaSession.ControllerInfo, id: String): ListenableFuture<LibraryResult<MediaItem>> = future {
        val e = if (knows(by)) find(id)?.first else null
        if (e == null) LibraryResult.ofError(LibraryResult.RESULT_ERROR_BAD_VALUE) else LibraryResult.ofItem(episode(e), null)
    }

    override fun onGetChildren(session: MediaLibrarySession, by: MediaSession.ControllerInfo, id: String, page: Int, size: Int, params: LibraryParams?): ListenableFuture<LibraryResult<ImmutableList<MediaItem>>> = future {
        if (!knows(by)) return@future LibraryResult.ofError(LibraryResult.RESULT_ERROR_PERMISSION_DENIED)
        val all = try { children(id) } catch (_: SubCastException) { return@future LibraryResult.ofError(LibraryResult.RESULT_ERROR_IO) }
        if (all == null) LibraryResult.ofError(LibraryResult.RESULT_ERROR_BAD_VALUE) else LibraryResult.ofItemList(all.page(page, size), params)
    }

    override fun onSearch(session: MediaLibrarySession, by: MediaSession.ControllerInfo, query: String, params: LibraryParams?): ListenableFuture<LibraryResult<Void>> = future {
        if (!knows(by)) return@future LibraryResult.ofError(LibraryResult.RESULT_ERROR_PERMISSION_DENIED)
        val (podcasts, episodes) = search(query)
        session.notifySearchResultChanged(by, query, podcasts.size + episodes.size, params)
        LibraryResult.ofVoid(params)
    }

    override fun onGetSearchResult(session: MediaLibrarySession, by: MediaSession.ControllerInfo, query: String, page: Int, size: Int, params: LibraryParams?): ListenableFuture<LibraryResult<ImmutableList<MediaItem>>> = future {
        if (!knows(by)) return@future LibraryResult.ofError(LibraryResult.RESULT_ERROR_PERMISSION_DENIED)
        val (podcasts, episodes) = search(query)
        LibraryResult.ofItemList((podcasts + episodes.map { episode(it) }).page(page, size), params)
    }

    override fun onSetMediaItems(session: MediaSession, by: MediaSession.ControllerInfo, items: List<MediaItem>, index: Int, at: Long): ListenableFuture<MediaSession.MediaItemsWithStartPosition> = future {
        val item = items.getOrNull(if (index == C.INDEX_UNSET) 0 else index) ?: throw UnsupportedOperationException()
        // The app itself knows exactly what it wants. Others may choose, but not what is fetched.
        val own = item.requestMetadata.mediaUri.takeIf { by.packageName == model.app.packageName }
        if (own != null) return@future MediaSession.MediaItemsWithStartPosition(listOf(item.buildUpon().setUri(own).build()), 0, at)
        if (!knows(by)) throw UnsupportedOperationException()
        val words = item.requestMetadata.searchQuery
        val (e, from) = if (words != null) (spoken(words) ?: throw UnsupportedOperationException()).let { e -> e to (shown.values.lastOrNull { l -> l.any { it.key == e.key } }.orEmpty()) }
            else find(item.mediaId) ?: throw UnsupportedOperationException()
        model.goOnWith(from)
        val (playable, start) = model.playable(e)
        val same = session.player.currentPosition.takeIf { session.player.currentMediaItem?.mediaId == playable.mediaId }
        MediaSession.MediaItemsWithStartPosition(listOf(playable), 0, if (at == C.TIME_UNSET) same ?: start else at)
    }

    /** Only whole lists are set, see above. */
    override fun onAddMediaItems(session: MediaSession, by: MediaSession.ControllerInfo, items: List<MediaItem>): ListenableFuture<List<MediaItem>> =
        future { throw UnsupportedOperationException() }

    override fun onPlaybackResumption(session: MediaSession, by: MediaSession.ControllerInfo, isForPlayback: Boolean): ListenableFuture<MediaSession.MediaItemsWithStartPosition> = future {
        val e = model.lastOrNext()
        if (e == null || model.server == null) throw UnsupportedOperationException()
        // Android only wants to show it. Making it ready would close the preview of another episode.
        val (item, at) = if (isForPlayback) model.playable(e)
            else model.item(e) to ((model.lists.listened[e.key]?.position ?: 0.0) * 1000).toLong()
        MediaSession.MediaItemsWithStartPosition(listOf(item), 0, at)
    }

    /** Tells the car that lists look different now. */
    fun changed(session: MediaLibrarySession) {
        for (id in listOf(LISTEN, PHONE, STARRED)) session.connectedControllers.filter(::knows).forEach { session.notifyChildrenChanged(it, id, Int.MAX_VALUE, null) }
    }
}

private fun <T> List<T>.page(page: Int, size: Int): List<T> = if (size <= 0 || size == Int.MAX_VALUE) this else drop(page * size).take(size)
