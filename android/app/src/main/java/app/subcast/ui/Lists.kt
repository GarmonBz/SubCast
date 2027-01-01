package app.subcast.ui

import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.ui.semantics.Role
import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.grid.items
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import app.subcast.Cover
import app.subcast.Screen
import app.subcast.cancelDownload
import app.subcast.clock
import app.subcast.core.Episode
import app.subcast.core.EpisodeKey
import app.subcast.core.EpisodeState
import app.subcast.core.ListSort
import app.subcast.core.Listed
import app.subcast.core.Playlist
import app.subcast.core.Rules
import app.subcast.core.Sort
import app.subcast.core.SubCastException
import app.subcast.day
import app.subcast.download
import app.subcast.episodes
import app.subcast.expectNoMore
import app.subcast.fetch
import app.subcast.isFile
import app.subcast.length
import app.subcast.listed
import app.subcast.megabytes
import app.subcast.text
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.withContext

@Composable
fun Field(value: String, hint: String, modifier: Modifier = Modifier, change: (String) -> Unit) = OutlinedTextField(
    value, change, modifier.fillMaxWidth(), placeholder = { Text(hint, color = colors.text3) }, singleLine = true,
    leadingIcon = { Icon(Icons.Search, null, Modifier.size(20.dp), tint = colors.text2) },
    trailingIcon = { if (value.isNotEmpty()) Press(Icons.Close, "Clear") { change("") } }, shape = CircleShape,
)

private const val PAGE = 50u

/** The episodes on the screen that can be played, so that playing goes on with the next of them. */
private val LocalListed = staticCompositionLocalOf<List<Listed>> { emptyList() }

/** The open playlist, if it is filled by hand, and its episodes in order. */
class OpenPlaylist(val playlist: Playlist, val keys: List<EpisodeKey>)
val LocalPlaylist = staticCompositionLocalOf<OpenPlaylist?> { null }

fun List<Episode>.playable(here: Set<EpisodeKey>) = filter { it.state is EpisodeState.Ready || it.key in here }.map { it.listed() }

@Composable
fun Listing(all: List<Episode>, content: @Composable () -> Unit) {
    val downloads = model.lists.downloads
    val list = remember(all, downloads) { all.playable(downloads.map { it.key }.toSet()) }
    CompositionLocalProvider(LocalListed provides list, content = content)
}

/** Plays an episode, and remembers the list that it is in. */
@Composable
fun player(e: Listed): () -> Unit {
    val m = model
    val from = LocalListed.current
    return { m.play(e, from) }
}

@Composable
fun PodcastScreen(slug: String) {
    val m = model
    val server = m.server ?: return
    val feed = m.feeds?.find { it.slug == slug }
    var search by rememberSaveable { mutableStateOf("") }
    val sort = m.prefs.sort
    val episodes = remember { mutableStateListOf<Episode>() }
    var total by remember { mutableStateOf<ULong?>(null) }
    var problem by remember { mutableStateOf<String?>(null) }
    var tries by remember { mutableStateOf(0) }
    var about by rememberSaveable { mutableStateOf(false) }
    val notify = askToNotify()
    val details = load(slug, m.feeds != null) { if (m.feeds == null) null else server.showDetails(slug) }
    suspend fun more(from: Int) {
        try {
            // A refresh brings back as many as were on screen.
            val count = if (from == 0) maxOf(PAGE, episodes.size.toUInt().coerceAtMost(200u)) else PAGE
            val page = server.episodes(slug, search, sort, from.toULong(), count)
            if (from == 0) episodes.clear()
            val known = episodes.map { it.key }.toSet()
            episodes.addAll(page.episodes.filter { it.key !in known })
            total = page.total
            problem = null
        } catch (e: SubCastException) {
            problem = e.text()
        }
    }
    LaunchedEffect(slug, search, sort, m.changes, m.removals, tries, m.feeds != null) {
        if (search.isNotEmpty()) delay(350)
        more(0)
    }
    val picks = rememberPicks<EpisodeKey, Pick>()
    val archived = m.prefs.showArchived
    var sorting by remember { mutableStateOf(false) }
    var getting by remember { mutableStateOf(false) }
    if (getting) DownloadSheet(slug) { getting = false }
    val hidden = m.lists.archived.toSet()
    val shown = if (archived) episodes.toList() else episodes.filter { it.key !in hidden }
    Column { Listing(shown) { LazyColumn(Modifier.weight(1f), contentPadding = PaddingValues(bottom = 16.dp)) {
        item {
            Top("") {
                val bell = m.show(slug).notify
                Press(if (bell) Icons.BellFull else Icons.Bell, if (bell) "Stop notifications" else "Notify about new episodes", tint = if (bell) colors.accentText else colors.text) {
                    if (!bell) notify()
                    m.setShow(slug) { it.copy(notify = !bell) }
                }
                Press(Icons.Settings, "Podcast settings") { m.open(Screen.ShowSettings(slug)) }
            }
        }
        item {
            Column(Modifier.fillMaxWidth().padding(horizontal = 16.dp), Arrangement.spacedBy(4.dp), Alignment.CenterHorizontally) {
                Picture(Cover.OfFeed(slug), feed?.name ?: slug, Modifier.size(140.dp))
                Text(feed?.name ?: slug, Modifier.padding(top = 8.dp), fontSize = 22.sp, lineHeight = 27.sp, fontWeight = FontWeight.Bold, textAlign = TextAlign.Center, maxLines = 3, overflow = TextOverflow.Ellipsis)
                val author = details.value?.author?.ifEmpty { null } ?: feed?.author.orEmpty()
                if (author.isNotEmpty()) Text(author, color = colors.text2, textAlign = TextAlign.Center)
                feed?.let { Text(if (m.served) "${it.episodeCount} episodes, ${it.processedCount} without ads" else episodes(it.episodeCount.toInt()), color = colors.text3, fontSize = 13.sp) }
            }
        }
        item {
            // The newest one that can be heard. What is playing from this podcast comes first.
            val here = m.lists.downloads.map { it.key }.toSet()
            val current = m.player.now?.takeIf { it.key.slug == slug }
            val newest = remember(episodes.toList(), m.lists) {
                episodes.filter { (it.key in here || it.state is EpisodeState.Ready) && m.lists.listened[it.key]?.finished != true }.maxByOrNull { it.published.orEmpty() }
            }
            val on = current != null && m.player.playing
            Box(Modifier.fillMaxWidth().padding(top = 8.dp), contentAlignment = Alignment.TopCenter) {
                Column(Modifier.padding(top = 38.dp)) {
                    HorizontalDivider(color = colors.line)
                    Row(Modifier.fillMaxWidth().padding(start = 4.dp, end = 4.dp, top = 12.dp, bottom = 4.dp)) {
                        Do(Icons.Download, "Download", colors.ok, "Download episodes") { getting = true }
                        if (m.checking) Do(Icons.Sync, "Checking", colors.text3) else Do(Icons.Sync, "Check", colors.place.sync, "Check for new episodes") { m.check(slug) }
                        Spacer(Modifier.width(92.dp))
                        Do(if (picks.on) Icons.Close else Icons.Select, if (picks.on) "Done" else "Select", colors.accentText, if (picks.on) "Stop selecting" else "Select several") { if (picks.on) picks.close() else picks.begin() }
                        Box(Modifier.weight(1f)) {
                            Row { Do(Icons.Order, SORTED.first { it.first == sort }.second, colors.place.upNext, "Order") { sorting = true } }
                            DropdownMenu(sorting, { sorting = false }, containerColor = colors.raised) {
                                for ((s, name) in SORTED) DropdownMenuItem({ Text(name) }, { sorting = false; m.set(m.prefs.copy(sort = s)) }, trailingIcon = { if (s == sort) Icon(Icons.Tick, "Chosen", tint = colors.accentText) })
                                if (episodes.any { it.key in hidden }) DropdownMenuItem({ Text(if (archived) "Hide archived" else "Show archived") }, { sorting = false; m.set(m.prefs.copy(showArchived = !archived)); picks.close() }, leadingIcon = { Icon(Icons.Archive, null) })
                            }
                        }
                    }
                    HorizontalDivider(color = colors.line)
                }
                val can = current != null || newest != null
                Round(if (on) Icons.Pause else Icons.Play, if (on) "Pause" else "Play", if (can) colors.accent else colors.raised, if (can) colors.onAccent else colors.text3) {
                    when {
                        current != null -> m.player.toggle()
                        newest != null -> m.player.play(newest.listed())
                        !m.served -> m.tell("Nothing is left to play here.")
                        else -> m.tell("No episode without ads yet. Download one to have its ads removed.")
                    }
                }
            }
        }
        feed?.problem?.let { item { Text(if (m.served) "The server could not refresh this podcast. $it" else "This podcast could not be refreshed. $it", Modifier.padding(16.dp, 12.dp, 16.dp, 0.dp), color = colors.dangerText, fontSize = 13.sp) } }
        details.value?.let { d ->
            item {
                Column(Modifier.clickable { about = !about }.padding(16.dp, 12.dp)) {
                    if (about) {
                        Notes(d.description); Facts(d)
                        if (d.server.isNotEmpty()) { Heading("On the server", Modifier.padding(top = 16.dp, bottom = 6.dp)); ServerFacts(d.server) }
                        AdPlaces(d.adPlaces)
                    }
                    else Text(plain(d.description), color = colors.text2, fontSize = 14.sp, maxLines = 3, overflow = TextOverflow.Ellipsis)
                    Text(if (about) "Less" else "More about this podcast", Modifier.padding(top = 6.dp), color = colors.accentText, fontSize = 14.sp)
                }
            }
        }
        item { Field(search, "Search episodes", Modifier.padding(horizontal = 16.dp, vertical = 8.dp)) { search = it } }
        items(shown, { it.key.slug + "/" + it.key.episodeId }) { EpisodeRow(it, picks, inPodcast = true) }
        val known = episodes.size
        when {
            problem != null -> item { Problem(problem!!) { tries++ } }
            total == null -> item { Waiting() }
            known == 0 -> item { Problem("No episodes found.") }
            known.toULong() < total!! -> item(key = "more $known") {
                Waiting()
                LaunchedEffect(known) { more(known) }
            }
            shown.isEmpty() -> item { Problem("All of its episodes are archived.") }
        }
    } }
    EpisodesBar(picks, shown.map { it.pick() }) }
}

private val SORTED = listOf(Sort.NEWEST to "Newest", Sort.OLDEST to "Oldest", Sort.TITLE_AZ to "A to Z", Sort.TITLE_ZA to "Z to A")

/** Gets several of a podcast's episodes at once. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun DownloadSheet(slug: String, close: () -> Unit) = ModalBottomSheet(close, sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true), containerColor = colors.surface) {
    val m = model
    fun get(count: Int) {
        close()
        m.ask { s ->
            val newest = s.episodes(slug, "", Sort.NEWEST, 0uL, count.toUInt()).episodes
            val here = m.lists.downloads.map { it.key }.toSet()
            val new = newest.filter { it.key !in here && it.key !in m.downloading && it.key !in m.expected }
            for (e in new) m.fetch(e.listed(), e.state is EpisodeState.Ready, e.state is EpisodeState.Queued || e.state is EpisodeState.Processing)
            if (new.isEmpty()) m.tell(if (newest.isEmpty()) "No episodes found." else "Already on this phone or on the way")
        }
    }
    Column(Modifier.verticalScroll(rememberScrollState()).padding(bottom = 24.dp)) {
        Heading("Download to this phone", Modifier.padding(horizontal = 16.dp, vertical = 8.dp))
        if (m.served) Text("Episodes that still have ads go through the server first and then download by themselves.", Modifier.padding(horizontal = 16.dp).padding(bottom = 8.dp), color = colors.text2, fontSize = 14.sp)
        for (n in listOf(1, 3, 5, 10)) Row(Modifier.fillMaxWidth().clickable { get(n) }.heightIn(50.dp).padding(horizontal = 16.dp), Arrangement.spacedBy(16.dp), Alignment.CenterVertically) {
            Icon(Icons.Download, null, tint = colors.ok); Text(if (n == 1) "The newest episode" else "The newest $n episodes")
        }
        Row(Modifier.fillMaxWidth().clickable { close(); m.open(Screen.ShowSettings(slug)) }.heightIn(50.dp).padding(horizontal = 16.dp), Arrangement.spacedBy(16.dp), Alignment.CenterVertically) {
            Icon(Icons.Settings, null, tint = colors.text2); Text("Download new ones automatically")
        }
    }
}

/** Has the server look for new episodes now. */
@Composable
fun CheckButton(slug: String? = null) {
    val m = model
    Press(Icons.Sync, if (m.checking) "Checking for new episodes" else "Check for new episodes", tint = if (m.checking) colors.text3 else colors.text, enabled = !m.checking) { m.check(slug) }
}

fun Episode.pick() = Pick(listed(), state is EpisodeState.Ready)

@Composable
fun NewReleasesScreen() {
    val m = model
    val server = m.server ?: return
    val all = load(m.changes, m.feeds != null) { server.newReleases().also { m.released = server to it } }
    // What was known before is there at once. The server takes its time.
    val before = m.released?.takeIf { it.first === server }?.second
        ?: load(server, m.feeds != null) { withContext(Dispatchers.IO) { server.savedReleases() } }.value?.takeIf { it.isNotEmpty() }
    val list = all.value ?: before
    // What was archived or deleted is no news any more.
    val shown = remember(list, m.lists, m.leaving, m.deleting) {
        val archived = m.lists.archived.toSet()
        val here = m.lists.downloads.map { it.key }.toSet()
        list?.filter { it.key !in archived && it.key.slug !in m.leaving && (it.key !in m.deleting || it.key in here) && (!it.audioRemoved || it.key in here) }
    }
    val picks = rememberPicks<EpisodeKey, Pick>()
    Column {
        Top("New releases") { CheckButton(); SelectButton(picks) }
        Listing(shown.orEmpty()) { LazyColumn(Modifier.weight(1f)) {
            all.problem?.let { item { Problem(it, again = all.again) } }
            if (shown == null && all.problem == null) item { Waiting() }
            if (shown?.isEmpty() == true) item { Problem("Nothing new. Archived and deleted episodes are left out.") }
            items(shown.orEmpty(), { it.key.slug + "/" + it.key.episodeId }) { EpisodeRow(it, picks) }
        } }
        EpisodesBar(picks, shown.orEmpty().map { it.pick() })
    }
}

/** One episode from the server, with what can be done next as its button. */
@Composable
fun EpisodeRow(e: Episode, picks: EpisodePicks, inPodcast: Boolean = false) {
    val m = model
    val file = m.lists.downloads.any { it.key == e.key }
    val heard = m.lists.listened[e.key]
    val download = m.downloading[e.key]
    val job = m.status?.running?.find { it.key == e.key }
    val line = when {
        e.key in m.expected && job != null -> "Removing ads ${job.progress.toInt()}%, then downloads"
        e.key in m.expected && e.state !is EpisodeState.Ready -> "Waiting for the server, then downloads"
        download != null -> if (download > 0f) "Downloading ${(download * 100).toInt()}%" else "Waiting to download"
        job != null -> "${job.stage} ${job.progress.toInt()}%"
        e.state is EpisodeState.Queued -> "In the server's queue"
        e.state is EpisodeState.Processing -> "Removing ads"
        e.state is EpisodeState.Failed -> "Processing failed"
        heard?.finished == true -> "Played"
        heard != null && heard.position > 0 -> "${length(heard.duration - heard.position)} left"
        e.audioRemoved && !file -> "Deleted from the server"
        else -> e.duration?.let(::length).orEmpty()
    }
    val busy = download != null || job != null || e.state is EpisodeState.Queued || e.state is EpisodeState.Processing
    val ready = e.state is EpisodeState.Ready
    val art = if (e.hasArtwork) Cover.OfEpisode(e.key) else Cover.OfFeed(e.key.slug)
    val early = !file && !ready && m.playsEarly(e)
    // Its preview is in the player.
    val here = early && m.early?.key == e.key
    Row(e.listed(), if (inPodcast) day(e.published) else "${day(e.published)}, ${e.podcast}", line, episode = e, picks = picks,
        // The list of new releases leaves it out.
        cut = (e.timeSaved.takeIf { it > 0 } ?: m.cuts[e.key]?.takeIf { ready }).takeIf { !busy }, bad = e.state is EpisodeState.Failed, file = file,
        cover = art, done = heard?.finished == true,
        tools = {
            if (download != null) Tool(Icons.Close, "Stop the download") { m.cancelDownload(e.key) }
            else if (file) Tool(Icons.Trash, "Delete from this phone") { m.delete(listOf(e.key), fromServer = false) }
            else if (e.key in m.expected) Tool(Icons.Close, "Do not download") { m.expectNoMore(e.key) }
            else Tool(Icons.Download, "Download ${e.title}", colors.ok) { m.fetch(e.listed(), ready, busy) }
            if (here && busy) Tool(Icons.Close, "Stop processing", colors.cut) { m.cancel(e.key) }
            else if (early && !busy) Tool(Icons.Scissors, if (e.state is EpisodeState.Failed) "Try to remove ads again" else "Remove ads on the server", colors.cut) { m.process(e) }
            if (ready && m.served) Tool(Icons.TrashServer, "Delete from the server") { m.delete(listOf(e.key), fromServer = true) }
        }) {
        when {
            here -> PlayButton(e.listed(), art)
            e.state is EpisodeState.Queued || e.state is EpisodeState.Processing || job != null ->
                Press(Icons.Close, "Stop processing") { m.cancel(e.key) }
            file || ready || download != null -> PlayButton(e.listed(), art)
            early -> PlayNow(e.listed())
            else -> Press(Icons.Scissors, if (e.state is EpisodeState.Failed) "Try to remove ads again" else "Remove ads on the server", tint = colors.cut) { m.process(e) }
        }
    }
}

/** For what the server has not processed yet. */
@Composable
private fun PlayNow(e: Listed) {
    val play = player(e)
    Box(Modifier.heightIn(48.dp).clickable(role = Role.Button) { play() }.semantics { contentDescription = "Play ${e.title} now" }, Alignment.Center) {
        Text("Play now", Modifier.clip(RoundedCornerShape(18.dp)).background(colors.accent).padding(horizontal = 12.dp, vertical = 8.dp), color = colors.onAccent, fontSize = 13.sp, fontWeight = FontWeight.Bold, maxLines = 1)
    }
}

@Composable
fun PlayButton(e: Listed, cover: Cover = Cover.OfEpisode(e.key)) {
    val m = model
    val on = m.player.now?.key == e.key && m.player.playing
    val play = player(e)
    val paint = paint(cover)
    Box(Modifier.size(48.dp).clip(CircleShape).clickable { if (on) m.player.toggle() else play() }
        .semantics { contentDescription = if (on) "Pause ${e.title}" else "Play ${e.title}" }, Alignment.Center) {
        Box(Modifier.size(38.dp).clip(CircleShape).background(paint.fill), Alignment.Center) {
            if (on && m.player.loading) CircularProgressIndicator(Modifier.size(20.dp), paint.on, 2.dp)
            else Icon(if (on) Icons.Pause else Icons.Play, null, Modifier.size(20.dp), tint = paint.on)
        }
    }
}

@OptIn(ExperimentalFoundationApi::class)
@Composable
private fun Row(
    e: Listed, over: String, line: String, cover: Cover, episode: Episode? = null, picks: EpisodePicks? = null, cut: Double? = null,
    bad: Boolean = false, file: Boolean = false, done: Boolean = false, away: Swipe? = null, star: Boolean = true, tools: @Composable () -> Unit = {}, buttons: @Composable () -> Unit,
) {
    val m = model
    var menu by remember { mutableStateOf(false) }
    val picking = picks?.on == true
    val on = picking && e.key in picks!!.all
    fun pick() = picks?.toggle(e.key, Pick(e, !e.key.isFile && (episode == null || episode.state is EpisodeState.Ready)))
    val play = player(e)
    val archived = e.key in m.lists.archived
    val first = m.prefs.swipeFirst
    val right = if (picking || m.player.now?.key == e.key) null
        else Swipe(if (first) Icons.Next else Icons.Last, if (first) "Play next" else "Play last", colors.place.upNext) { m.queue(e, first) }
    val left = if (picking) null
        else away ?: Swipe(if (archived) Icons.Unarchive else Icons.Archive, if (archived) "Take out of the archive" else "Archive", colors.place.progress) { m.putAway(e, !archived) }
    Swipeable(right, left) { Row(
        Modifier.fillMaxWidth().background(if (on) colors.accent.copy(alpha = .14f) else Color.Transparent)
            .combinedClickable(onLongClickLabel = "More", onLongClick = { if (picking) pick() else menu = true }) { 
                when {
                    picking -> pick()
                    // The server has no page about it.
                    e.key.isFile -> play()
                    else -> m.open(Screen.Episode(e))
                }
            }
            .semantics { if (picking) selected = on }
            .heightIn(80.dp).padding(start = 16.dp, end = 8.dp, top = 8.dp, bottom = if (picking) 8.dp else 0.dp),
        Arrangement.spacedBy(12.dp), if (picking) Alignment.CenterVertically else Alignment.Top,
    ) {
        if (picking) Tickbox(on)
        Picture(cover, e.podcast, Modifier.padding(top = 2.dp).size(56.dp).alpha(if (done) .5f else 1f), 6.dp)
        Column(Modifier.weight(1f)) {
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                Text(over, Modifier.weight(1f), color = colors.text3, fontSize = 12.sp, maxLines = 1, overflow = TextOverflow.Ellipsis)
                if (cut != null) Text("${length(cut)} cut", color = colors.cut, fontSize = 12.sp, maxLines = 1)
            }
            Text(e.title.ifEmpty { "Untitled episode" }, color = if (done) colors.text2 else colors.text, fontWeight = FontWeight.Medium, maxLines = 2, overflow = TextOverflow.Ellipsis)
            // An episode that was started has its bar and what is left on a line of their own.
            val heard = m.lists.listened[e.key]?.takeIf { !it.finished && it.position > 0 && it.duration > 0 && line.endsWith(" left") }
            if (heard != null) Row(Modifier.padding(top = 4.dp), Arrangement.spacedBy(8.dp), Alignment.CenterVertically) {
                HeardBar(e.key, cover, (heard.position / heard.duration).toFloat())
                Text(line, color = colors.text2, fontSize = 13.sp, maxLines = 1)
            }
            // The buttons need the whole width.
            if (heard == null && line.isNotEmpty()) Text(line, Modifier.padding(top = 2.dp), color = if (bad) colors.dangerText else colors.text2, fontSize = 13.sp, maxLines = 1, overflow = TextOverflow.Ellipsis)
            if (file || !picking) Row(verticalAlignment = Alignment.CenterVertically) {
                if (file) Icon(Icons.Phone, "On this phone", Modifier.padding(end = 4.dp).size(14.dp), tint = colors.ok)
                Spacer(Modifier.weight(1f))
                if (!picking) {
                    if (star) StarTool(e)
                    ArchiveTool(e)
                    tools()
                    Tool(Icons.More, "More for ${e.title}", colors.text3) { menu = true }
                }
            }
        }
        if (!picking) buttons()
    } }
    if (menu) EpisodeMenu(e, episode, picks) { menu = false }
}

@Composable
fun ListedRow(e: Listed, picks: EpisodePicks? = null, away: Swipe? = null, buttons: @Composable () -> Unit = { PlayButton(e) }) {
    val m = model
    val heard = m.lists.listened[e.key]
    val file = m.lists.downloads.any { it.key == e.key }
    val left = when {
        heard?.finished == true -> "Played"
        heard != null && heard.position > 0 -> "${length(heard.duration - heard.position)} left"
        else -> e.duration?.let(::length).orEmpty()
    }
    Row(e, e.podcast, left, Cover.OfEpisode(e.key), picks = picks, file = file, done = heard?.finished == true, cut = m.cuts[e.key], away = away, star = away == null, tools = {
        // Up next has other buttons. The menu has these too.
        if (file && away == null) Tool(Icons.Trash, "Delete from this phone") { m.delete(listOf(e.key), fromServer = false) }
    }, buttons = buttons)
}

/** A list on this phone, with everything selectable. */
@Composable
fun OwnList(title: String, all: List<Listed>, empty: String, about: String? = null, buttons: @Composable RowScope.() -> Unit = {}) = Column {
    val picks = rememberPicks<EpisodeKey, Pick>()
    Top(title) {
        buttons()
        if (all.isNotEmpty()) SelectButton(picks)
    }
    CompositionLocalProvider(LocalListed provides all) { LazyColumn(Modifier.weight(1f)) {
        if (all.isEmpty()) item { Problem(empty) }
        else if (about != null) item { Text(about, Modifier.padding(16.dp, 4.dp), color = colors.text3, fontSize = 13.sp) }
        items(all, { it.key.slug + "/" + it.key.episodeId }) { ListedRow(it, picks) }
    } }
    EpisodesBar(picks, all.map { Pick(it, !it.key.isFile) })
}

@Composable
fun InProgressScreen() = OwnList("In progress", model.lists.inProgress, "Episodes you have started show up here.")

@Composable
fun StarredScreen() = OwnList("Starred", model.lists.starred, "Tap the star of an episode to keep it here for later.", episodes(model.lists.starred.size))

@Composable
fun DownloadsScreen() {
    val m = model
    val all = m.lists.downloads.filter { !it.key.isFile }
    val played = all.filter { m.lists.listened[it.key]?.finished == true }.map { it.key }
    OwnList("On this phone", all.map { it.listed() }, "Downloaded episodes play without a connection.", "${episodes(all.size)}, ${megabytes(all.sumOf { it.bytes.toLong() })}") {
        if (played.isNotEmpty()) TextButton({ m.delete(played, fromServer = false) }) { Text("Delete played") }
    }
}

@Composable
fun UpNextScreen() = Column {
    val m = model
    val list = m.lists.upNext
    Top("Up next", back = m.stack.size > 1) {
        if (list.isNotEmpty()) {
            Press(Icons.Playlist, "Save as playlist") { m.playlistOf(list, "From Up next") }
            TextButton({ m.clearQueue() }) { Text("Clear") }
        }
    }
    LazyColumn {
        m.player.now?.let { item { Text("Now playing", Modifier.padding(16.dp, 4.dp), color = colors.text3, fontSize = 13.sp); ListedRow(it) } }
        if (list.isEmpty()) item { Problem("Nothing is queued. Use “Play next” or “Play last” on an episode.") }
        else item { Text("${list.size} waiting, ${length(list.sumOf { it.duration ?: 0.0 })}", Modifier.padding(16.dp, 8.dp), color = colors.text3, fontSize = 13.sp) }
        items(list.size, { list[it].key.slug + "/" + list[it].key.episodeId }) { i ->
            val e = list[i]
            ListedRow(e, away = Swipe(Icons.Close, "Remove", colors.dangerText) { m.change { it.unqueue(e.key) } }) {
                Tool(Icons.Up, "Move ${e.title} up", if (i > 0) colors.text2 else colors.line) { if (i > 0) m.change { it.moveInQueue(e.key, (i - 1).toUInt()) } }
                Tool(Icons.Down, "Move ${e.title} down", if (i < list.lastIndex) colors.text2 else colors.line) { if (i < list.lastIndex) m.change { it.moveInQueue(e.key, (i + 1).toUInt()) } }
                Tool(Icons.Close, "Remove ${e.title}") { m.change { it.unqueue(e.key) } }
            }
        }
    }
}

@Composable
fun BookmarksScreen() = Column {
    val m = model
    Top("Bookmarks")
    LazyColumn {
        if (m.lists.bookmarks.isEmpty()) item { Problem("Tap the bookmark in the player to find a place again.") }
        items(m.lists.bookmarks, { it.id }) { b ->
            Row(Modifier.fillMaxWidth().clickable(onClickLabel = "Play from here") { m.player.play(b.episode, b.position, b.id) }.padding(start = 16.dp, end = 4.dp, top = 8.dp, bottom = 8.dp),
                Arrangement.spacedBy(12.dp), Alignment.CenterVertically) {
                Picture(Cover.OfEpisode(b.episode.key), b.episode.podcast, Modifier.size(56.dp), 6.dp)
                Column(Modifier.weight(1f), Arrangement.spacedBy(2.dp)) {
                    Text(b.title.ifEmpty { b.episode.title }, fontWeight = FontWeight.Medium, maxLines = 2, overflow = TextOverflow.Ellipsis)
                    Text(listOf(b.episode.title, b.episode.podcast).filter { it.isNotEmpty() }.joinToString(", "), color = colors.text2, fontSize = 13.sp, maxLines = 1, overflow = TextOverflow.Ellipsis)
                    Text(clock(b.position), color = colors.accentText, fontSize = 13.sp)
                }
                Press(Icons.Close, "Remove the bookmark", tint = colors.text2) { m.change { it.removeBookmark(b.id) } }
            }
        }
    }
}

@Composable
fun PlaylistsScreen() = Column(Modifier.verticalScroll(rememberScrollState())) {
    val m = model
    val c = colors.place
    LaunchedEffect(Unit) { m.refreshIndex() }
    Top("Playlists", back = false) { Press(Icons.Search, "Search") { m.open(Screen.Search) } }
    Way(Icons.New, c.new, "New releases") { m.open(Screen.NewReleases) }
    Way(Icons.Progress, c.progress, "In progress", count = m.lists.inProgress.size) { m.open(Screen.InProgress) }
    Way(Icons.StarFull, colors.star, "Starred", count = m.lists.starred.size) { m.open(Screen.Starred) }
    Way(Icons.Bookmark, colors.bookmark, "Bookmarks", count = m.lists.bookmarks.size) { m.open(Screen.Bookmarks) }
    Way(Icons.Phone, colors.ok, "On this phone", count = m.lists.downloads.count { !it.key.isFile }) { m.open(Screen.Downloads) }
    Heading("Your playlists", Modifier.padding(16.dp, 20.dp, 16.dp, 8.dp))
    m.playlists.forEachIndexed { i, p -> PlaylistRow(p.playlist, p.episodes.toInt(), i == 0, i == m.playlists.lastIndex) }
    if (m.indexing) Text("Reading the list of all episodes…", Modifier.padding(16.dp, 8.dp), color = colors.text3, fontSize = 13.sp)
    Row(Modifier.horizontalScroll(rememberScrollState()).padding(16.dp, 12.dp), Arrangement.spacedBy(8.dp)) {
        Main("New smart playlist", icon = Icons.New) { m.open(Screen.EditPlaylist(Playlist(0, "", Rules(emptyList(), false, false, false, null, null, null, null, false, false), ListSort.NEWEST, 0u, false))) }
        Quiet("New playlist", icon = Icons.Playlist) { m.open(Screen.EditPlaylist(Playlist(0, "", null, ListSort.BY_HAND, 0u, true))) }
    }
}
