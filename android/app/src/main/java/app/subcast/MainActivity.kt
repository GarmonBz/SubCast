package app.subcast

import android.Manifest
import android.content.Intent
import android.os.Build
import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.SystemBarStyle
import androidx.activity.compose.BackHandler
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.background
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.Icon
import androidx.compose.material3.LocalContentColor
import androidx.compose.material3.NavigationBar
import androidx.compose.material3.NavigationBarItem
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Snackbar
import androidx.compose.material3.SnackbarHost
import androidx.compose.material3.SnackbarHostState
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveableStateHolder
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.unit.dp
import androidx.annotation.OptIn
import androidx.media3.common.util.UnstableApi
import androidx.media3.cast.Cast
import app.subcast.ui.BookmarksScreen
import app.subcast.ui.ConnectScreen
import app.subcast.ui.CutsScreen
import app.subcast.ui.CategoriesScreen
import app.subcast.ui.ChartScreen
import app.subcast.ui.DiscoverScreen
import app.subcast.ui.PreviewScreen
import app.subcast.ui.DownloadsScreen
import app.subcast.ui.EachScreen
import app.subcast.ui.EditFolderScreen
import app.subcast.ui.EditPlaylistScreen
import app.subcast.ui.EpisodeScreen
import app.subcast.ui.FilesScreen
import app.subcast.ui.FolderScreen
import app.subcast.ui.HistoryScreen
import app.subcast.ui.Icons
import app.subcast.ui.InProgressScreen
import app.subcast.ui.LicenceScreen
import app.subcast.ui.LicencesScreen
import app.subcast.ui.LocalModel
import app.subcast.ui.MiniPlayer
import app.subcast.ui.MissedScreen
import app.subcast.ui.NewReleasesScreen
import app.subcast.ui.PlayerScreen
import app.subcast.ui.PlaylistScreen
import app.subcast.ui.PlaylistsScreen
import app.subcast.ui.PodcastScreen
import app.subcast.ui.PodcastsScreen
import app.subcast.ui.PreferencesScreen
import app.subcast.ui.ProfileScreen
import app.subcast.ui.ReviewScreen
import app.subcast.ui.SearchScreen
import app.subcast.ui.ServerScreen
import app.subcast.ui.ShareSheet
import app.subcast.ui.ShowSettingsScreen
import app.subcast.ui.StarredScreen
import app.subcast.ui.StatsScreen
import app.subcast.ui.SubCastTheme
import app.subcast.ui.SyncScreen
import app.subcast.ui.Ticking
import app.subcast.ui.UpNextScreen
import app.subcast.ui.WelcomeScreen
import app.subcast.ui.Painted
import app.subcast.ui.colors
import app.subcast.ui.fade
import kotlinx.coroutines.flow.collectLatest
import kotlinx.coroutines.flow.receiveAsFlow

@OptIn(UnstableApi::class)
class MainActivity : ComponentActivity() {
    private val model get() = (application as SubCast).model
    private val notifications = registerForActivityResult(ActivityResultContracts.RequestPermission()) { }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        // Without Google's services, there is just no Chromecast.
        runCatching { Cast.getSingletonInstance(this).initialize() }
        if (savedInstanceState == null) follow(intent)
        setContent {
            val dark = when (model.look) {
                Look.Dark -> true
                Look.Light -> false
                Look.Phone -> isSystemInDarkTheme()
            }
            // The clock and the other symbols at the top have to stand out too.
            LaunchedEffect(dark) {
                val none = android.graphics.Color.TRANSPARENT
                val bars = if (dark) SystemBarStyle.dark(none) else SystemBarStyle.light(none, none)
                enableEdgeToEdge(bars, bars)
            }
            SubCastTheme(dark, model.accent) {
                CompositionLocalProvider(LocalModel provides model, LocalContentColor provides colors.text) { Root() }
            }
        }
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        follow(intent)
    }

    /** Goes to the episode of a notification, or takes what another app shares. */
    private fun follow(intent: Intent) {
        // An old notification does not count again when the app is opened from the recent ones.
        if (intent.flags and Intent.FLAG_ACTIVITY_LAUNCHED_FROM_HISTORY != 0) return
        if (intent.action == Intent.ACTION_SEND) {
            intent.getStringExtra(Intent.EXTRA_TEXT)?.let { model.receive(it) }
            return
        }
        val e = intent.episode() ?: return
        model.silence(e.key)
        model.follow(e, intent.getBooleanExtra("play", false))
    }

    override fun onStart() {
        super.onStart()
        model.player.attach()
    }

    override fun onStop() {
        model.player.release()
        super.onStop()
    }

    @Composable
    private fun Root() {
        val m = model
        val snackbar = remember { SnackbarHostState() }
        LaunchedEffect(Unit) { m.notices.receiveAsFlow().collectLatest { snackbar.showSnackbar(it, withDismissAction = true) } }
        if (!m.ready) return Box(Modifier.fillMaxSize().background(colors.bg))
        val screen = m.stack.last()
        val connected = m.server != null
        // The controls on the lock screen and the download progress are notifications.
        LaunchedEffect(connected) {
            if (connected && Build.VERSION.SDK_INT >= 33) notifications.launch(Manifest.permission.POST_NOTIFICATIONS)
        }
        BackHandler(connected && (m.stack.size > 1 || screen != Screen.Podcasts)) { m.back() }
        Ticking()
        val saved = rememberSaveableStateHolder()
        val full = !connected || screen == Screen.Player
        Scaffold(
            containerColor = colors.bg, contentColor = colors.text, snackbarHost = {
                Column {
                    if (m.leaving.isNotEmpty()) Snackbar(
                        Modifier.padding(12.dp), containerColor = colors.raised, contentColor = colors.text,
                        action = { TextButton({ m.keepFeeds() }) { Text("Undo") } },
                    ) { Text("Removing ${podcasts(m.leaving.size)}${if (m.served) " from the server" else ""}.") }
                    m.dropped?.let {
                        Snackbar(Modifier.padding(12.dp), containerColor = colors.raised, contentColor = colors.text, action = { TextButton({ m.bringBack() }) { Text("Undo") } }) { Text(it.text) }
                    }
                    SnackbarHost(snackbar) { Snackbar(it, containerColor = colors.raised, contentColor = colors.text, dismissActionContentColor = colors.text2) }
                }
            },
            bottomBar = {
                if (!full) Column(Modifier.background(colors.bg)) {
                    m.player.now?.let { Painted(Cover.OfEpisode(it.key)) { MiniPlayer() } }
                    NavigationBar(containerColor = colors.bg) {
                        val tab = m.stack.first()
                        @Composable fun entry(to: Screen, icon: ImageVector, tint: Color, name: String) =
                            NavigationBarItem(tab == to, { m.tab(to) }, { Icon(icon, null, tint = tint) }, label = { Text(name, maxLines = 1) })
                        entry(Screen.Podcasts, Icons.Podcasts, colors.place.podcasts, "Podcasts")
                        entry(Screen.Playlists, Icons.Playlist, colors.place.new, "Playlists")
                        entry(Screen.Discover, Icons.Compass, colors.place.discover, "Discover")
                        entry(Screen.UpNext, Icons.Queue, colors.place.upNext, "Up next")
                        entry(Screen.Profile, Icons.Person, colors.place.progress, "Profile")
                    }
                }
            },
        ) { inside ->
            // Pages about one podcast begin in the colour of its cover, up to behind the clock.
            val of = when (screen) {
                is Screen.Podcast -> Cover.OfFeed(screen.slug)
                is Screen.Episode -> Cover.OfEpisode(screen.episode.key)
                else -> null
            }
            val behind = if (of != null && connected) Modifier.background(fade(of)) else Modifier
            Box(Modifier.fillMaxSize().then(behind).then(if (screen == Screen.Player && connected) Modifier else Modifier.padding(inside))) {
                if (!connected) WelcomeScreen()
                // Scroll positions and searches survive going deeper and back.
                else saved.SaveableStateProvider(screen.toString()) { Show(screen) }
                if (connected && m.served) m.shared?.let { ShareSheet(it) { m.shared = null } }
            }
        }
    }

    @Composable
    private fun Show(screen: Screen) = when (screen) {
        Screen.Podcasts -> PodcastsScreen()
        Screen.Playlists -> PlaylistsScreen()
        Screen.Discover -> DiscoverScreen()
        Screen.Profile -> ProfileScreen()
        is Screen.Podcast -> Painted(Cover.OfFeed(screen.slug)) { PodcastScreen(screen.slug) }
        is Screen.Chart -> ChartScreen(screen.genre)
        Screen.Categories -> CategoriesScreen()
        is Screen.Preview -> PreviewScreen(screen.show)
        is Screen.Folder -> FolderScreen(screen.id)
        is Screen.EditFolder -> EditFolderScreen(screen)
        Screen.Cuts -> CutsScreen()
        is Screen.Review -> ReviewScreen(screen.cut)
        is Screen.Missed -> MissedScreen(screen)
        is Screen.ShowSettings -> ShowSettingsScreen(screen.slug)
        is Screen.Each -> EachScreen(screen.what)
        is Screen.Episode -> Painted(Cover.OfEpisode(screen.episode.key)) { EpisodeScreen(screen.episode) }
        Screen.NewReleases -> NewReleasesScreen()
        Screen.InProgress -> InProgressScreen()
        Screen.Downloads -> DownloadsScreen()
        Screen.UpNext -> UpNextScreen()
        Screen.Starred -> StarredScreen()
        Screen.Bookmarks -> BookmarksScreen()
        Screen.Search -> SearchScreen()
        is Screen.Playlist -> PlaylistScreen(screen.id)
        is Screen.EditPlaylist -> EditPlaylistScreen(screen)
        Screen.History -> HistoryScreen()
        Screen.Stats -> StatsScreen()
        Screen.Files -> FilesScreen()
        Screen.Preferences -> PreferencesScreen()
        Screen.SignIn -> ConnectScreen()
        Screen.ServerJobs -> ServerScreen()
        Screen.Sync -> SyncScreen()
        Screen.Player -> model.player.now.let { now -> if (now == null) PlayerScreen() else Painted(Cover.OfEpisode(now.key)) { PlayerScreen() } }
        Screen.Licences -> LicencesScreen()
        is Screen.Licence -> LicenceScreen(screen.of)
    }
}
