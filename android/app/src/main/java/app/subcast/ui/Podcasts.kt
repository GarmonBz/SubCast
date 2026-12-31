package app.subcast.ui

import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.grid.GridCells
import androidx.compose.foundation.lazy.grid.GridItemSpan
import androidx.compose.foundation.lazy.grid.LazyVerticalGrid
import androidx.compose.foundation.lazy.grid.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.Text
import androidx.compose.material3.pulltorefresh.PullToRefreshBox
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import app.subcast.Badges
import app.subcast.Cover
import app.subcast.Folder
import app.subcast.Order
import app.subcast.Screen
import app.subcast.Shelf
import app.subcast.View
import app.subcast.core.Feed
import app.subcast.day
import app.subcast.episodes
import app.subcast.here
import app.subcast.podcasts
import app.subcast.shelves
import kotlinx.coroutines.launch

/** The podcasts heard, the last one first, if the order asks for it. */
@Composable
fun played(): List<String> {
    val m = model
    return load(m.order, m.lists.listened) { if (m.order == Order.Played) m.read { s -> s.history().map { it.episode.key.slug } } else null }.value.orEmpty()
}

@Composable
fun PodcastsScreen() {
    val m = model
    val picks = rememberPicks<String, String>()
    val played = played()
    val all = remember(m.feeds, m.folders, m.order, m.served, played) { m.feeds?.let { shelves(it, m.folders, m.order.here(m.served), played) } }
    var menu by remember { mutableStateOf(false) }
    Column {
        UpdateBar()
        Top("Podcasts", back = false) {
            CastButton()
            Press(Icons.Search, "Search") { m.open(Screen.Search) }
            SelectButton(picks)
            Press(Icons.More, "Layout, folders, import and export") { menu = true }
        }
        Podcasts(all, picks, Modifier.weight(1f)) { if (m.served) Problem("No podcasts yet. Find some in Discover.") else FirstPodcast() }
        PodcastsBar(picks, m.feeds.orEmpty().associate { it.slug to it.name })
    }
    PodcastsMenu(menu) { menu = false }
}

/** Podcasts and folders as the settings want to see them. Null means that they are on the way. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun Podcasts(all: List<Shelf>?, picks: Picks<String, String>, modifier: Modifier, empty: @Composable () -> Unit) {
    val m = model
    val scope = rememberCoroutineScope()
    var refreshing by remember { mutableStateOf(false) }
    val tiles = m.view.tiles
    PullToRefreshBox(refreshing, { scope.launch { refreshing = true; m.refresh(); refreshing = false } }, modifier) {
        val gap = if (m.view == View.Small) 6.dp else 8.dp
        LazyVerticalGrid(
            GridCells.Adaptive(when (m.view) { View.Large -> 160.dp; View.Tiles -> 108.dp; View.Small -> 76.dp; else -> 340.dp }), Modifier.fillMaxSize(),
            contentPadding = if (tiles) PaddingValues(12.dp) else PaddingValues(bottom = 12.dp),
            horizontalArrangement = Arrangement.spacedBy(gap), verticalArrangement = Arrangement.spacedBy(if (tiles) gap else 0.dp),
        ) {
            if (all.isNullOrEmpty()) item(span = { GridItemSpan(maxLineSpan) }) {
                val problem = m.feedsProblem
                when {
                    all != null -> empty()
                    problem == null -> Waiting()
                    m.refused -> Problem(problem, "Sign in again") { m.open(Screen.SignIn) }
                    else -> Problem(problem) { scope.launch { m.loadFeeds() } }
                }
            }
            items(all.orEmpty(), { it.id }) { if (it is Shelf.Of) FolderEntry(it, picks) else PodcastEntry((it as Shelf.Single).feed, picks) }
        }
    }
}

/** What is left to hear of these podcasts, if the settings want to see it: as a number, or 0 for a dot. */
@Composable
private fun badge(feeds: List<Feed>): Int? {
    val m = model
    val left = feeds.mapNotNull { m.lists.unplayed[it.slug] }
    return when (m.badges) {
        Badges.Off -> null
        Badges.Newest -> if (left.any { it.newest }) 0 else null
        Badges.Unplayed -> left.sumOf { it.count.toInt() }.takeIf { it > 0 }
    }
}

private fun about(badge: Int?) = when (badge) { null -> ""; 0 -> ", new episode"; else -> ", $badge unplayed" }

@Composable
private fun Badge(n: Int, modifier: Modifier = Modifier) {
    // The ring sets it off from covers of the same colour.
    val shape = modifier.clip(CircleShape).background(colors.accent).border(1.5.dp, colors.bg, CircleShape)
    if (n == 0) Box(shape.size(14.dp))
    else Box(shape.heightIn(22.dp).widthIn(22.dp).padding(horizontal = 6.dp), Alignment.Center) {
        Text(if (n > 99) "99+" else "$n", color = colors.onAccent, fontSize = 11.sp, fontWeight = FontWeight.Bold, maxLines = 1)
    }
}

@Composable
private fun Tile(name: String, badge: Int?, press: Modifier, ticked: Boolean?, picture: @Composable (Modifier) -> Unit) {
    val small = model.view == View.Small
    Column(press.semantics(mergeDescendants = true) { contentDescription = name + about(badge) }) {
        Box {
            picture(Modifier.fillMaxWidth().aspectRatio(1f))
            if (ticked != null) Box(Modifier.padding(6.dp)) { Tickbox(ticked) }
            if (badge != null) Badge(badge, Modifier.align(Alignment.TopEnd).padding(4.dp))
        }
        if (!small) Text(name, Modifier.padding(top = 4.dp), fontSize = if (model.view == View.Large) 14.sp else 12.sp, maxLines = 1, overflow = TextOverflow.Ellipsis, color = colors.text2)
    }
}

@Composable
private fun Row(name: String, badge: Int?, press: Modifier, ticked: Boolean?, picture: @Composable (Modifier) -> Unit, about: @Composable () -> Unit) {
    val details = model.view == View.Details
    Row(press.semantics(mergeDescendants = true) {}.fillMaxWidth().padding(16.dp, if (details) 10.dp else 6.dp), Arrangement.spacedBy(12.dp), Alignment.CenterVertically) {
        if (ticked != null) Tickbox(ticked)
        picture(Modifier.size(if (details) 72.dp else 44.dp))
        Column(Modifier.weight(1f), Arrangement.spacedBy(2.dp)) {
            Text(name, fontWeight = FontWeight.Medium, maxLines = if (details) 2 else 1, overflow = TextOverflow.Ellipsis)
            about()
        }
        if (badge != null) Badge(badge, Modifier.semantics { contentDescription = about(badge).removePrefix(", ") })
    }
}

@Composable
private fun PodcastEntry(feed: Feed, picks: Picks<String, String>) {
    val m = model
    val on = feed.slug in picks.all
    val press = Modifier.combinedClickable(onLongClickLabel = "Select", onLongClick = { picks.toggle(feed.slug, feed.name) }) {
        if (picks.on) picks.toggle(feed.slug, feed.name) else m.open(Screen.Podcast(feed.slug))
    }.semantics { if (picks.on) selected = on }
    val ticked = if (picks.on) on else null
    val badge = badge(listOf(feed))
    if (m.view.tiles) return Tile(feed.name, badge, press, ticked) { Picture(Cover.OfFeed(feed.slug), feed.name, it) }
    Row(feed.name, badge, press, ticked, { Picture(Cover.OfFeed(feed.slug), feed.name, it, 6.dp) }) {
        if (m.view == View.Details) {
            if (feed.author.isNotEmpty()) Text(feed.author, color = colors.text2, fontSize = 13.sp, maxLines = 1, overflow = TextOverflow.Ellipsis)
            Text(episodes(feed.episodeCount.toInt()) + if (m.served) ", ${feed.processedCount} without ads" else "", color = colors.text3, fontSize = 13.sp)
            val latest = day(feed.latest)
            if (latest.isNotEmpty()) Text("Newest: $latest", color = colors.text3, fontSize = 13.sp)
            if (feed.problem != null) Text("Could not be refreshed", color = colors.dangerText, fontSize = 13.sp)
        } else Text(episodes(feed.episodeCount.toInt()), color = colors.text3, fontSize = 13.sp)
    }
}

/** Selecting a folder selects what is in it. */
@Composable
private fun FolderEntry(shelf: Shelf.Of, picks: Picks<String, String>) {
    val m = model
    val (folder, feeds) = shelf
    val on = feeds.isNotEmpty() && feeds.all { it.slug in picks.all }
    val press = Modifier.combinedClickable(onLongClickLabel = "Edit folder", onLongClick = { if (!picks.on) m.open(Screen.EditFolder(folder)) }) {
        if (!picks.on) m.open(Screen.Folder(folder.id))
        else for (f in feeds) if (f.slug in picks.all == on) picks.toggle(f.slug, f.name)
    }.semantics { if (picks.on) selected = on }
    val ticked = if (picks.on) on else null
    val badge = badge(feeds)
    if (m.view.tiles) return Tile("${folder.name}", badge, press, ticked) {
        Box(it) {
            FolderPicture(folder, feeds, Modifier.fillMaxSize())
            // Small tiles have no name below them, and a folder has none on its picture.
            if (m.view == View.Small) Text(
                folder.name, Modifier.align(Alignment.BottomStart).fillMaxWidth().background(folder.paint, RoundedCornerShape(bottomStart = 8.dp, bottomEnd = 8.dp)).padding(6.dp, 3.dp),
                color = Color.White, fontSize = 12.sp, fontWeight = FontWeight.Medium, maxLines = 1, overflow = TextOverflow.Ellipsis,
            )
        }
    }
    Row(folder.name, badge, press, ticked, { FolderPicture(folder, feeds, it) }) {
        Text("Folder, ${podcasts(feeds.size)}", color = colors.text3, fontSize = 13.sp)
        if (m.view == View.Details) Text(feeds.joinToString { it.name }, color = colors.text3, fontSize = 13.sp, maxLines = 2, overflow = TextOverflow.Ellipsis)
    }
}

/** Always there, because the file chooser answers after the menu has closed. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun PodcastsMenu(open: Boolean, close: () -> Unit) {
    val m = model
    val import = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { if (it != null) m.importOpml(it) }
    // As plain bytes, or some phones add another ending to the name.
    val export = rememberLauncherForActivityResult(ActivityResultContracts.CreateDocument("application/octet-stream")) { m.saveOpml(it) }
    if (open) ModalBottomSheet(close, sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true), containerColor = colors.surface) {
        Column(Modifier.verticalScroll(rememberScrollState()).padding(16.dp, 0.dp, 16.dp, 24.dp), Arrangement.spacedBy(18.dp)) {
            Group("Tiles") { for (v in View.entries) if (v.tiles) Chip(v.title, m.view == v) { m.showAs(v) } }
            Group("Rows") { for (v in View.entries) if (!v.tiles) Chip(v.title, m.view == v) { m.showAs(v) } }
            Group("On the covers") { for (b in Badges.entries) Chip(b.title, m.badges == b) { m.badge(b) } }
            Group("Sort by") { for (o in Order.entries) if (m.served || o != Order.Server) Chip(o.title, m.order.here(m.served) == o) { m.arrange(o) } }
            Quiet(if (m.checking) "Checking for new episodes" else "Check for new episodes", Modifier.fillMaxWidth(), Icons.Sync, !m.checking) { close(); m.check() }
            Quiet("New folder", Modifier.fillMaxWidth(), Icons.Folder) { close(); m.open(Screen.EditFolder(Folder.new())) }
            Group("Your podcasts as a file (OPML)") {
                Quiet("Import", icon = Icons.Import) { close(); import.launch(arrayOf("*/*")) }
                Quiet("Export", icon = Icons.Export) { close(); m.prepareOpml { export.launch("SubCast podcasts.opml") } }
            }
        }
    }
}
