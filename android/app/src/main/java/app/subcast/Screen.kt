package app.subcast

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import app.subcast.core.Listed

sealed class Screen(val isTab: Boolean = false) {
    data object Podcasts : Screen(true)
    data object Playlists : Screen(true)
    data object Discover : Screen(true)
    data object Profile : Screen(true)
    data class Podcast(val slug: String) : Screen()
    /** A podcast that is not on the server yet. */
    data class Preview(val show: app.subcast.core.Show) : Screen()
    /** The most popular podcasts, of one category or of all. */
    data class Chart(val genre: UInt?) : Screen()
    data object Categories : Screen()
    data class Folder(val id: String) : Screen()
    data class EditFolder(val folder: app.subcast.Folder) : Screen() {
        var draft by mutableStateOf(folder)
    }
    data class ShowSettings(val slug: String) : Screen()
    /** One switch for each podcast. */
    data class Each(val what: Auto) : Screen()
    data class Episode(val episode: Listed) : Screen()
    data object NewReleases : Screen()
    data object InProgress : Screen()
    data object Downloads : Screen()
    /** At the bottom too, but the player also leads here and back. */
    data object UpNext : Screen()
    data object Starred : Screen()
    data object Bookmarks : Screen()
    data object Search : Screen()
    data class Playlist(val id: Long) : Screen()
    /** The playlist to change. One without an id is new. */
    data class EditPlaylist(val playlist: app.subcast.core.Playlist) : Screen() {
        /** Kept here, so that turning the phone loses nothing. */
        var draft by mutableStateOf(playlist)
    }
    data object History : Screen()
    data object Stats : Screen()
    data object Files : Screen()
    data object Preferences : Screen()
    data object SignIn : Screen()
    data object ServerJobs : Screen()
    /** What the server took for ads. */
    data object Cuts : Screen()
    data class Review(val cut: app.subcast.core.Cut) : Screen()
    /** An ad that the server missed, heard at this place of the audio without ads. */
    data class Missed(val episode: Listed, val position: Double) : Screen()
    data object Sync : Screen()
    data object Player : Screen()
    /** The libraries in the app. */
    data object Licences : Screen()
    data class Licence(val of: Library) : Screen()
}
