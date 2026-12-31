package app.subcast.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.graphics.lerp
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import app.subcast.Cover
import app.subcast.Screen
import app.subcast.core.EpisodeKey
import app.subcast.core.Found
import app.subcast.core.ListSort
import app.subcast.core.Listed
import app.subcast.core.Playlist
import app.subcast.core.Rules
import app.subcast.core.Show
import app.subcast.core.Stats
import app.subcast.core.SubCastException
import app.subcast.core.youtubeLink
import app.subcast.day
import app.subcast.episodes
import app.subcast.isAddress
import app.subcast.long
import app.subcast.podcasts
import app.subcast.shade
import app.subcast.text
import app.subcast.weeks
import java.time.LocalDate
import kotlinx.coroutines.async
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

// Search

private enum class Kind(val title: String) { Top("Top results"), Podcasts("Podcasts"), Episodes("Episodes"), Spoken("In transcripts") }

/** What was found so far. The phone answers at once, the server and the directory a little later. */
private class Results(val mine: Found, val shows: List<Show> = emptyList(), val busy: Boolean = false, val problem: String? = null)

private fun Found.with(more: Found): Found {
    val known = episodes.map { it.key }.toSet()
    return Found((podcasts + more.podcasts).distinct(), episodes + more.episodes.filter { it.key !in known }, more.spoken)
}

@Composable
fun SearchScreen() {
    val m = model
    val server = m.server ?: return
    var text by rememberSaveable { mutableStateOf("") }
    var kind by rememberSaveable { mutableStateOf(Kind.Top) }
    var before by remember { mutableStateOf(emptyList<String>()) }
    var results by remember { mutableStateOf<Results?>(null) }
    val words = text.trim()
    val focus = remember { FocusRequester() }
    LaunchedEffect(Unit) {
        before = runCatching { m.read { it.searches() } }.getOrNull().orEmpty()
        if (text.isEmpty()) focus.requestFocus()
    }
    // Remembered once something is opened or the page is left, not letter by letter.
    val last by rememberUpdatedState(words)
    DisposableEffect(Unit) { onDispose { if (last.length > 1 && !isAddress(last)) m.keepSearch(last) } }
    LaunchedEffect(words, m.changes) {
        if (words.isEmpty() || isAddress(words)) { results = null; return@LaunchedEffect }
        val here = try { m.read { it.findHere(words) } } catch (_: SubCastException) { null } ?: Found(emptyList(), emptyList(), emptyList())
        val ask = words.length > 1
        results = Results(here, busy = ask)
        if (!ask) return@LaunchedEffect
        // The server's directory search allows 30 a minute.
        delay(600)
        coroutineScope {
            val shows = async { try { server.search(words) to null } catch (e: SubCastException) { emptyList<Show>() to e.text() } }
            val mine = try { server.findOnServer(words) to null } catch (e: SubCastException) { null to e.text() }
            val all = mine.first?.let { here.with(it) } ?: here
            results = Results(all, busy = true, problem = mine.second)
            val (found, problem) = shows.await()
            results = Results(all, found, problem = mine.second ?: problem)
        }
    }
    val r = results
    val slugs = r?.mine?.podcasts.orEmpty().toSet()
    val found = r?.mine?.episodes.orEmpty().filter { it.key.slug !in m.leaving }
    val mine = m.feeds.orEmpty().filter { it.slug in slugs }
    val spoken = r?.mine?.spoken.orEmpty()
    val picks = rememberPicks<EpisodeKey, Pick>()
    val adding = rememberAdding()
    Column(Modifier.imePadding()) {
        Row(Modifier.padding(end = 12.dp, top = 6.dp, bottom = 6.dp), verticalAlignment = Alignment.CenterVertically) {
            Press(Icons.Back, "Back") { m.back() }
            OutlinedTextField(
                text, { text = it }, Modifier.weight(1f).focusRequester(focus), singleLine = true, shape = CircleShape,
                placeholder = { Text("Podcasts, episodes or a feed address", color = colors.text3, maxLines = 1, overflow = TextOverflow.Ellipsis) },
                trailingIcon = { if (text.isNotEmpty()) Press(Icons.Close, "Clear") { text = ""; focus.requestFocus() } },
                keyboardOptions = KeyboardOptions(imeAction = ImeAction.Search), keyboardActions = KeyboardActions(onSearch = { defaultKeyboardAction(ImeAction.Done) }),
            )
        }
        if (words.isEmpty()) return@Column LazyColumn {
            if (before.isEmpty()) item { Problem(if (m.served) "Finds your podcasts and episodes, what is said in them, and new podcasts." else "Finds your podcasts and episodes, and new podcasts.") }
            else item {
                Row(Modifier.padding(start = 16.dp, end = 8.dp), verticalAlignment = Alignment.CenterVertically) {
                    Heading("Recent searches", Modifier.weight(1f))
                    TextButton({ before = emptyList(); m.change { it.clearSearches() } }) { Text("Clear all") }
                }
            }
            items(before) { old ->
                Row(Modifier.fillMaxWidth().clickable { text = old }.heightIn(50.dp).padding(horizontal = 16.dp), Arrangement.spacedBy(16.dp), Alignment.CenterVertically) {
                    Icon(Icons.History, null, tint = colors.text3); Text(old)
                }
            }
        }
        if (m.served) youtubeLink(words)?.let { return@Column LookUp(it) }
        if (isAddress(words)) return@Column LookAt(words)
        Row(Modifier.horizontalScroll(rememberScrollState()).padding(horizontal = 16.dp), Arrangement.spacedBy(8.dp)) {
            for (k in Kind.entries) if (m.served || k != Kind.Spoken) {
                val n = when (k) { Kind.Episodes -> found.size; Kind.Spoken -> spoken.size; else -> 0 }
                Chip(if (n > 0) "${k.title} ($n)" else k.title, kind == k) { kind = k }
            }
        }
        val top = kind == Kind.Top
        Listing(found) {
            LazyColumn(Modifier.weight(1f)) {
                r?.problem?.let { item { Text(it, Modifier.padding(16.dp, 10.dp), color = colors.dangerText, fontSize = 13.sp) } }
                if ((top || kind == Kind.Podcasts) && mine.isNotEmpty()) {
                    item { Heading("Your podcasts", Modifier.padding(16.dp, 12.dp, 16.dp, 4.dp)) }
                    items(if (top) mine.take(3) else mine, { it.slug }) { f ->
                        Row(Modifier.fillMaxWidth().clickable { m.open(Screen.Podcast(f.slug)) }.padding(16.dp, 6.dp), Arrangement.spacedBy(12.dp), Alignment.CenterVertically) {
                            Picture(Cover.OfFeed(f.slug), f.name, Modifier.size(56.dp))
                            Column(Modifier.weight(1f)) {
                                Text(f.name, fontWeight = FontWeight.Medium, maxLines = 2, overflow = TextOverflow.Ellipsis)
                                Text(episodes(f.episodeCount.toInt()), color = colors.text2, fontSize = 13.sp)
                            }
                        }
                    }
                }
                if ((top || kind == Kind.Episodes) && found.isNotEmpty()) {
                    item { Row(Modifier.padding(16.dp, 8.dp, 4.dp, 0.dp), verticalAlignment = Alignment.CenterVertically) { Heading("Episodes", Modifier.weight(1f)); SelectButton(picks) } }
                    items(if (top) found.take(5) else found, { it.key.slug + "/" + it.key.episodeId }) { EpisodeRow(it, picks) }
                }
                if ((top || kind == Kind.Podcasts) && !r?.shows.isNullOrEmpty()) {
                    item { Heading("New podcasts", Modifier.padding(16.dp, 14.dp, 16.dp, 4.dp)) }
                    items(if (top) r.shows.take(5) else r.shows) { ShowRow(it, adding) }
                }
                if ((top || kind == Kind.Spoken) && spoken.isNotEmpty()) {
                    item { Heading("Said in an episode", Modifier.padding(16.dp, 14.dp, 16.dp, 4.dp)) }
                    items(if (top) spoken.take(4) else spoken) { s ->
                        Column(Modifier.fillMaxWidth().clickable { m.open(Screen.Episode(s.episode)) }.padding(16.dp, 8.dp), Arrangement.spacedBy(2.dp)) {
                            Text(s.episode.title, fontWeight = FontWeight.Medium)
                            Text(s.episode.podcast, color = colors.text2, fontSize = 13.sp)
                            Text(s.words, color = colors.text3, fontSize = 13.sp)
                        }
                    }
                }
                val nothing = when (kind) {
                    Kind.Top -> mine.isEmpty() && found.isEmpty() && r?.shows.isNullOrEmpty() && spoken.isEmpty()
                    Kind.Podcasts -> mine.isEmpty() && r?.shows.isNullOrEmpty()
                    Kind.Episodes -> found.isEmpty()
                    Kind.Spoken -> spoken.isEmpty()
                }
                if (r?.busy == true) item { if (nothing) Waiting() else Text(if (m.served) "Asking the server…" else "Searching…", Modifier.padding(16.dp), color = colors.text3, fontSize = 13.sp) }
                else if (nothing && r != null) item { Problem("Nothing found. Check the spelling, or try fewer words.") }
            }
        }
        EpisodesBar(picks, found.map { it.pick() })
    }
}

// Playlists

private val SORTS = listOf(
    ListSort.NEWEST to "Newest first", ListSort.OLDEST to "Oldest first", ListSort.SHORTEST to "Shortest first",
    ListSort.LONGEST to "Longest first", ListSort.BY_HAND to "My order",
)
private val RELEASED = listOf<Pair<Int?, String>>(
    null to "Any time", 24 to "Last 24 hours", 72 to "Last 3 days", 168 to "Last week", 336 to "Last 2 weeks", 744 to "Last month",
)

/** What a playlist lets in, in a few words. */
fun Playlist.about(): String {
    val r = rules ?: return "Filled by hand"
    val states = listOfNotNull("unplayed".takeIf { r.unplayed }, "in progress".takeIf { r.inProgress }, "played".takeIf { r.played })
    val all = listOfNotNull(
        podcasts(r.podcasts.size).takeIf { r.podcasts.isNotEmpty() },
        states.joinToString(" or ").takeIf { states.size in 1..2 },
        r.releasedWithinHours?.let { h -> RELEASED.find { it.first == h.toInt() }?.second?.lowercase() },
        r.longerThanMinutes?.let { "over $it min" }, r.shorterThanMinutes?.let { "under $it min" },
        "starred".takeIf { r.starred }, "ready to play".takeIf { r.ready },
        r.downloaded?.let { if (it) "on this phone" else "not on this phone" },
    )
    return all.joinToString(", ").replaceFirstChar(Char::uppercase).ifEmpty { "All episodes" }
}

@Composable
fun PlaylistRow(p: Playlist, count: Int, first: Boolean, last: Boolean) {
    val m = model
    var menu by remember { mutableStateOf(false) }
    Row(Modifier.fillMaxWidth().clickable { m.open(Screen.Playlist(p.id)) }.heightIn(64.dp).padding(start = 16.dp, end = 4.dp), Arrangement.spacedBy(16.dp), Alignment.CenterVertically) {
        Icon(if (p.rules != null) Icons.New else Icons.Playlist, null, tint = colors.place.playlists)
        Column(Modifier.weight(1f)) {
            Text(p.name, fontWeight = FontWeight.Medium, maxLines = 1, overflow = TextOverflow.Ellipsis)
            Text(p.about(), color = colors.text2, fontSize = 13.sp, maxLines = 2, overflow = TextOverflow.Ellipsis)
        }
        Text("$count", color = colors.text2)
        Box {
            Press(Icons.More, "More for ${p.name}", tint = colors.text3) { menu = true }
            DropdownMenu(menu, { menu = false }, containerColor = colors.raised) {
                @Composable fun entry(name: String, icon: androidx.compose.ui.graphics.vector.ImageVector, what: () -> Unit) =
                    DropdownMenuItem({ Text(name) }, { menu = false; what() }, leadingIcon = { Icon(icon, null) })
                entry("Edit", Icons.Settings) { m.open(Screen.EditPlaylist(p)) }
                if (!first) entry("Move up", Icons.Up) { m.movePlaylist(p.id, -1) }
                if (!last) entry("Move down", Icons.Down) { m.movePlaylist(p.id, 1) }
                entry("Delete", Icons.Trash) { m.deletePlaylist(p) }
            }
        }
    }
}

@Composable
fun PlaylistScreen(id: Long) {
    val m = model
    val p = m.playlists.find { it.playlist.id == id }?.playlist
    val all = load(id, m.lists, m.playlists, m.changes, m.removals) { m.read { it.playlistEpisodes(id) } }
    LaunchedEffect(Unit) { m.refreshIndex() }
    val shown = all.value.orEmpty().filter { it.key.slug !in m.leaving }
    val picks = rememberPicks<EpisodeKey, Pick>()
    var sorts by remember { mutableStateOf(false) }
    Column {
        Top(p?.name ?: "Playlist") {
            if (shown.isNotEmpty()) SelectButton(picks)
            if (p != null) {
                Press(Icons.Settings, "Edit the playlist") { m.open(Screen.EditPlaylist(p)) }
                Press(Icons.Trash, "Delete the playlist", tint = colors.dangerText) { m.deletePlaylist(p) }
            }
        }
        if (p == null) return@Column Problem("This playlist is gone.")
        val playable = shown.playable(m.lists.downloads.map { it.key }.toSet())
        Row(Modifier.fillMaxWidth().padding(horizontal = 16.dp), Arrangement.spacedBy(8.dp), Alignment.CenterVertically) {
            Main("Play all", icon = Icons.Play, enabled = playable.isNotEmpty()) { m.playAll(playable) }
            Box {
                Quiet(SORTS.first { it.first == p.sort }.second, icon = Icons.Down) { sorts = true }
                DropdownMenu(sorts, { sorts = false }, containerColor = colors.raised) {
                    for ((s, name) in SORTS) if (s != ListSort.BY_HAND || p.rules == null) DropdownMenuItem({ Text(name) }, { sorts = false; m.sortPlaylist(p, s) },
                        trailingIcon = { if (s == p.sort) Icon(Icons.Tick, null, Modifier.size(18.dp), tint = colors.accentText) })
                }
            }
        }
        val time = shown.sumOf { it.duration ?: 0.0 }
        Text(listOfNotNull(episodes(shown.size), long(time).takeIf { time > 0 }, p.about()).joinToString("  ·  "), Modifier.padding(16.dp, 8.dp), color = colors.text3, fontSize = 13.sp)
        CompositionLocalProvider(LocalPlaylist provides p.takeIf { it.rules == null }?.let { OpenPlaylist(it, shown.map { e -> e.key }) }) {
            Listing(shown) {
                LazyColumn(Modifier.weight(1f)) {
                    all.problem?.let { item { Problem(it, again = all.again) } }
                    if (all.value == null && all.problem == null) item { Waiting() }
                    else if (shown.isEmpty()) item {
                        Problem(when {
                            p.rules == null -> "Hold an episode, or select several, and choose “Add to playlist”."
                            m.indexing -> "The list of all episodes is still being read${if (m.served) " from your server" else ""}."
                            else -> "No episode fits its rules right now."
                        })
                    }
                    items(shown, { it.key.slug + "/" + it.key.episodeId }) { EpisodeRow(it, picks) }
                }
            }
            EpisodesBar(picks, shown.map { it.pick() })
        }
    }
}

@Composable
fun EditPlaylistScreen(screen: Screen.EditPlaylist) {
    val m = model
    val from = screen.playlist
    var p by screen::draft
    val r = p.rules
    fun rule(new: Rules) { p = p.copy(rules = new) }
    Column(Modifier.imePadding()) {
        Top(if (from.id != 0L) "Edit playlist" else if (r != null) "New smart playlist" else "New playlist") {
            Main("Save", Modifier.padding(end = 8.dp)) { m.savePlaylist(p) }
        }
        Column(Modifier.weight(1f).verticalScroll(rememberScrollState()).padding(16.dp, 4.dp, 16.dp, 24.dp), Arrangement.spacedBy(18.dp)) {
            OutlinedTextField(p.name, { p = p.copy(name = it) }, Modifier.fillMaxWidth(), label = { Text("Name") }, singleLine = true)
            if (r != null) {
                Group("Status", "None chosen means any.") {
                    Chip("Unplayed", r.unplayed) { rule(r.copy(unplayed = !r.unplayed)) }
                    Chip("In progress", r.inProgress) { rule(r.copy(inProgress = !r.inProgress)) }
                    Chip("Played", r.played) { rule(r.copy(played = !r.played)) }
                }
                Group("Released") { for ((h, title) in RELEASED) Chip(title, r.releasedWithinHours?.toInt() == h) { rule(r.copy(releasedWithinHours = h?.toUInt())) } }
                val minutes = listOf(null, 10, 20, 30, 45, 60, 90)
                Group("Longer than") { for (n in minutes) Chip(n?.let { "$it min" } ?: "Any", r.longerThanMinutes?.toInt() == n) { rule(r.copy(longerThanMinutes = n?.toUInt())) } }
                Group("Shorter than") { for (n in minutes) Chip(n?.let { "$it min" } ?: "Any", r.shorterThanMinutes?.toInt() == n) { rule(r.copy(shorterThanMinutes = n?.toUInt())) } }
                Group("Downloaded") {
                    for ((d, title) in listOf(null to "All", true to "On this phone", false to "Not on this phone")) Chip(title, r.downloaded == d) { rule(r.copy(downloaded = d)) }
                }
                Toggle("Only starred", null, r.starred) { rule(r.copy(starred = it)) }
                if (m.served) Toggle("Only ready to play", "The ads are removed already", r.ready) { rule(r.copy(ready = it)) }
                Group("Podcasts") {
                    Chip("All podcasts", r.podcasts.isEmpty()) { rule(r.copy(podcasts = emptyList())) }
                    for (f in m.feeds.orEmpty()) Chip(f.name, f.slug in r.podcasts) { rule(r.copy(podcasts = if (f.slug in r.podcasts) r.podcasts - f.slug else r.podcasts + f.slug)) }
                }
            }
            Group("Download by itself", "Only episodes whose ads are removed already.".takeIf { m.served }) {
                for (n in listOf(0, 3, 5, 10, 25)) Chip(if (n == 0) "Off" else "First $n", p.autoDownload.toInt() == n) { p = p.copy(autoDownload = n.toUInt()) }
            }
            Toggle("Show archived episodes", null, p.showArchived) { p = p.copy(showArchived = it) }
        }
    }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
fun Group(title: String, about: String? = null, chips: @Composable () -> Unit) = Column {
    Text(title, fontWeight = FontWeight.Medium)
    if (about != null) Text(about, color = colors.text2, fontSize = 13.sp)
    FlowRow(Modifier.padding(top = 8.dp), Arrangement.spacedBy(8.dp), Arrangement.spacedBy(8.dp)) { chips() }
}

/** Chooses the playlist that episodes go into. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun AddToPlaylist(all: List<Listed>, close: () -> Unit) = ModalBottomSheet(close, sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true), containerColor = colors.surface) {
    val m = model
    Column(Modifier.verticalScroll(rememberScrollState()).padding(bottom = 24.dp)) {
        Heading("Add to playlist", Modifier.padding(16.dp, 8.dp))
        @Composable fun entry(icon: androidx.compose.ui.graphics.vector.ImageVector, name: String, what: () -> Unit) = Row(
            Modifier.fillMaxWidth().clickable { close(); what() }.heightIn(52.dp).padding(horizontal = 16.dp), Arrangement.spacedBy(16.dp), Alignment.CenterVertically,
        ) { Icon(icon, null, tint = colors.place.playlists); Text(name) }
        entry(Icons.Add, "New playlist") { m.playlistOf(all, "New playlist") }
        for (p in m.playlists) if (p.playlist.rules == null) entry(Icons.Playlist, p.playlist.name) { m.putIn(p.playlist, all, true) }
    }
}

// History, statistics

@Composable
fun HistoryScreen() {
    val m = model
    var cleared by remember { mutableStateOf(0) }
    val all = load(m.lists, cleared) { m.read { it.history() } }
    Column {
        Top("History") { if (!all.value.isNullOrEmpty()) TextButton({ m.scope.launch { m.changeNow { it.clearHistory() }; cleared++ } }) { Text("Clear") } }
        all.problem?.let { Problem(it, again = all.again) }
        val days = remember(all.value) { all.value.orEmpty().groupBy { it.day } }
        LazyColumn {
            if (all.value?.isEmpty() == true) item { Problem("Every episode you listen to is listed here.") }
            for ((d, heard) in days) {
                item(d) { Heading(day(d), Modifier.padding(16.dp, 14.dp, 16.dp, 4.dp)) }
                items(heard, { it.episode.key.slug + "/" + it.episode.key.episodeId }) { ListedRow(it.episode) }
            }
        }
    }
}

@Composable
fun StatsScreen() {
    val m = model
    val all = load(m.lists, m.exchanged) { m.read { it.stats() } }
    Column {
        Top("Statistics")
        all.problem?.let { Problem(it, again = all.again) }
        val s = all.value ?: return@Column
        if (s.days.isEmpty()) return@Column Problem("Counting starts with the next episode you play on this phone.")
        Column(Modifier.verticalScroll(rememberScrollState()).padding(16.dp, 4.dp, 16.dp, 24.dp), Arrangement.spacedBy(28.dp)) {
            Column {
                val since = day(s.days.first().day)
                Text("Listened since ${if (since == "Today" || since == "Yesterday") since.lowercase() else since}", color = colors.text2)
                Text(long(s.listened), fontSize = 38.sp, fontWeight = FontWeight.Bold)
                Text("${episodes(s.finished.toInt())} finished", color = colors.text2)
            }
            Activity(s)
            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                Heading("Time saved")
                @Composable fun line(name: String, time: Double, bold: Boolean = false) = Row {
                    val weight = if (bold) FontWeight.SemiBold else FontWeight.Normal
                    Text(name, Modifier.weight(1f), fontWeight = weight); Text(long(time), color = if (bold) colors.text else colors.text2, fontWeight = weight)
                }
                if (m.served || s.ads > 0) line("Ads removed by your server", s.ads)
                line("Playing faster", s.faster)
                line("Trimming silence", s.trimmed)
                line("Skipping", s.skipped)
                line("Total", s.ads + s.faster + s.trimmed + s.skipped, bold = true)
            }
            if (s.podcasts.isNotEmpty()) Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
                Heading("Most heard")
                val most = s.podcasts.first().listened.coerceAtLeast(1.0)
                for (p in s.podcasts) Row(horizontalArrangement = Arrangement.spacedBy(12.dp), verticalAlignment = Alignment.CenterVertically) {
                    Picture(Cover.OfFeed(p.slug), p.podcast, Modifier.size(44.dp), 6.dp)
                    Column(Modifier.weight(1f), Arrangement.spacedBy(6.dp)) {
                        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                            Text(p.podcast, Modifier.weight(1f), fontSize = 14.sp, maxLines = 1, overflow = TextOverflow.Ellipsis)
                            Text(long(p.listened), color = colors.text2, fontSize = 13.sp)
                        }
                        LinearProgressIndicator({ (p.listened / most).toFloat() }, Modifier.fillMaxWidth(), color = colors.accentText, trackColor = colors.raised, drawStopIndicator = {})
                    }
                }
            }
            Text(if (s.devices > 1u) "Counted on ${s.devices} devices." else "Counted on one device so far. With sync on, all your devices count together.", color = colors.text3, fontSize = 13.sp)
        }
    }
}

/** A year of days, week by week, stronger the more was heard. */
@Composable
private fun Activity(s: Stats) = Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
    val heard = remember(s) { s.days.associate { it.day to it.listened } }
    val year = remember { weeks(LocalDate.now()) }
    var chosen by remember { mutableStateOf(year.last().last()) }
    fun time(d: LocalDate) = heard[d.toString()] ?: 0.0
    @Composable fun ink(step: Int) = lerp(colors.raised, colors.accentText, listOf(0f, .3f, .5f, .75f, 1f)[step])
    val inks = (0..4).map { ink(it) }
    Heading("Listening activity")
    // The newest weeks are in sight first.
    val scroll = rememberScrollState(Int.MAX_VALUE)
    Row(Modifier.horizontalScroll(scroll), Arrangement.spacedBy(3.dp)) {
        for (week in year) Column(verticalArrangement = Arrangement.spacedBy(3.dp)) {
            for (d in week) Box(
                Modifier.size(15.dp).clip(RoundedCornerShape(3.dp)).background(inks[shade(time(d))])
                    .then(if (d == chosen) Modifier.border(1.5.dp, colors.text, RoundedCornerShape(3.dp)) else Modifier)
                    .clickable { chosen = d }.semantics { contentDescription = "$d, ${if (time(d) > 0) long(time(d)) else "nothing"}" },
            )
        }
    }
    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(4.dp)) {
        Text("${day(chosen.toString())}: ${if (time(chosen) > 0) long(time(chosen)) else "nothing"}", Modifier.weight(1f), color = colors.text2, fontSize = 13.sp)
        Text("Less", color = colors.text3, fontSize = 12.sp)
        for (ink in inks) Box(Modifier.size(12.dp).clip(RoundedCornerShape(3.dp)).background(ink))
        Text("More", color = colors.text3, fontSize = 12.sp)
    }
}
