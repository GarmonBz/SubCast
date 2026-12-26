package app.subcast.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicText
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.text.TextAutoSize
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.LinkAnnotation
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.TextLinkStyles
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.fromHtml
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import app.subcast.Cover
import app.subcast.Screen
import app.subcast.SyncState
import app.subcast.cancelDownload
import app.subcast.clock
import app.subcast.core.Details
import app.subcast.core.EpisodeState
import app.subcast.core.Listed
import app.subcast.core.Show
import app.subcast.core.genres
import app.subcast.day
import app.subcast.download
import app.subcast.episodes
import app.subcast.expectNoMore
import app.subcast.fetch
import app.subcast.isFile
import app.subcast.length
import app.subcast.listed
import app.subcast.megabytes
import app.subcast.stage
import java.util.Locale
import kotlinx.coroutines.launch

/** The first page, and the way back in when the server refuses the saved token. */
@Composable
fun ConnectScreen() {
    val m = model
    val scope = rememberCoroutineScope()
    var address by rememberSaveable { mutableStateOf(m.settings.server) }
    // Not saveable: that would write the secret to disk in the clear.
    var secret by remember { mutableStateOf("") }
    var byToken by rememberSaveable { mutableStateOf(false) }
    var problem by remember { mutableStateOf<String?>(null) }
    var busy by remember { mutableStateOf(false) }
    fun connect() {
        if (busy || address.isBlank()) return
        scope.launch {
            busy = true
            problem = m.connect(address, secret, !byToken)
            // It is not needed any more.
            if (problem == null) secret = ""
            busy = false
        }
    }
    Column(Modifier.fillMaxSize().imePadding().verticalScroll(rememberScrollState()).padding(24.dp), Arrangement.spacedBy(16.dp, Alignment.CenterVertically)) {
        Title(if (m.server == null) "Connect your MinusPod" else "Sign in again")
        Text("Podcasts, episodes and ad cuts come straight from your own server.", color = colors.text2)
        AddressAndSecret(address, secret, if (byToken) "API token" else "Password", "192.168.1.20:8000", { address = it }, { secret = it }, ::connect)
        Text(
            if (byToken) "Create a token in MinusPod under Settings, Data and security, Security."
            else "The password you use for MinusPod. It is used once to get a token for this phone and is not kept. Leave it empty if your server has none.",
            color = colors.text3, fontSize = 13.sp,
        )
        problem?.let { Text(it, color = colors.dangerText) }
        Main(if (busy) "Connecting…" else "Connect", Modifier.fillMaxWidth(), enabled = !busy && address.isNotBlank(), onClick = ::connect)
        androidx.compose.material3.TextButton({ byToken = !byToken; secret = ""; problem = null }, Modifier.align(Alignment.CenterHorizontally), enabled = !busy) {
            Text(if (byToken) "Use the password instead" else "Use an API token instead")
        }
    }
}

@Composable
private fun AddressAndSecret(address: String, secret: String, name: String, hint: String, setAddress: (String) -> Unit, setSecret: (String) -> Unit, done: () -> Unit) {
    OutlinedTextField(address, setAddress, Modifier.fillMaxWidth(), label = { Text("Server address") }, placeholder = { Text(hint) }, singleLine = true,
        keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Uri, imeAction = ImeAction.Next, autoCorrectEnabled = false))
    OutlinedTextField(secret, setSecret, Modifier.fillMaxWidth(), label = { Text(name) }, singleLine = true, visualTransformation = PasswordVisualTransformation(),
        keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Password, imeAction = ImeAction.Go), keyboardActions = KeyboardActions(onGo = { done() }))
}

/** Show notes as the publisher wrote them, with working links. */
@Composable
fun Notes(html: String) {
    val link = TextLinkStyles(SpanStyle(color = colors.accentText))
    val text = remember(html, link) {
        val looksHtml = Regex("<[a-zA-Z/][^>]*>").containsMatchIn(html)
        val rich = AnnotatedString.fromHtml(if (looksHtml) html else html.replace("\n", "<br>"), link)
        // Many publishers write addresses without making them links.
        buildAnnotatedString {
            append(rich)
            for (found in Regex("https?://[^\\s<>\"]*[^\\s<>\".,;:!?)']").findAll(rich.text)) {
                val end = found.range.last + 1
                if (rich.getLinkAnnotations(found.range.first, end).isEmpty()) {
                    addLink(LinkAnnotation.Url(found.value, link), found.range.first, end)
                }
            }
        }
    }
    SelectionContainer { Text(text, color = colors.text2, lineHeight = 22.sp) }
}

@Composable
fun plain(html: String): String = remember(html) { AnnotatedString.fromHtml(html).text.replace(Regex("\\s+"), " ").trim() }

/** Everything else that is known. */
@Composable
fun Facts(d: Details, more: List<Pair<String, String>> = emptyList()) {
    val facts = more + buildList {
        if (d.season != null || d.number != null) add("Episode" to listOfNotNull(d.season?.let { "Season $it" }, d.number?.let { "number $it" }).joinToString(", "))
        for ((role, people) in d.people.groupBy { it.role }) add(role.replaceFirstChar(Char::uppercase).ifEmpty { "People" } to people.joinToString { it.name })
        add("Categories" to d.categories.joinToString())
        add("Type" to d.kind)
        add("Language" to d.language)
        d.explicit?.let { add("Explicit" to if (it) "Yes" else "No") }
        for (f in d.funding) add("Support" to f.title.ifEmpty { f.url })
        add("Website" to d.link)
        add("Copyright" to d.copyright)
        for (o in d.other) add(o.title to o.url)
    }.filter { it.second.isNotBlank() }
    Column(Modifier.padding(top = 12.dp), Arrangement.spacedBy(6.dp)) {
        for ((name, value) in facts) Row(horizontalArrangement = Arrangement.spacedBy(12.dp)) {
            Text(name, Modifier.weight(1f), color = colors.text3, fontSize = 13.sp)
            Text(value, Modifier.weight(2.2f), color = colors.text2, fontSize = 13.sp)
        }
    }
}

@Composable
fun EpisodeScreen(e: Listed) {
    val m = model
    val server = m.server ?: return
    val found = load(e.key, m.changes, m.feeds != null) { server.episodeDetails(e.key) }
    val episode = found.value?.episode
    val details = found.value?.details
    val now = episode?.listed() ?: e
    val file = m.lists.downloads.find { it.key == e.key }
    val heard = m.lists.listened[e.key]
    val job = m.status?.running?.find { it.key == e.key }
    val state = episode?.state
    val progress = m.downloading[e.key]
    val busy = job != null || state is EpisodeState.Queued || state is EpisodeState.Processing
    val playing = m.player.now?.key == e.key && m.player.playing
    var transcript by rememberSaveable { mutableStateOf(false) }
    var choosing by remember { mutableStateOf(false) }
    if (choosing) AddToPlaylist(listOf(now)) { choosing = false }
    var redoing by remember { mutableStateOf(false) }
    if (redoing) RedoSheet(now) { redoing = false }
    val starred = m.lists.starred.any { it.key == e.key }
    val ready = state is EpisodeState.Ready
    LazyColumn(contentPadding = androidx.compose.foundation.layout.PaddingValues(bottom = 24.dp)) {
        item {
            Top("") {
                Press(if (starred) Icons.StarFull else Icons.Star, if (starred) "Remove star" else "Star", tint = colors.star) { m.star(listOf(now), !starred) }
                Press(Icons.Share, "Share link") { m.shareLink(e.key) }
            }
        }
        item {
            Column(Modifier.fillMaxWidth().padding(horizontal = 16.dp), Arrangement.spacedBy(4.dp), Alignment.CenterHorizontally) {
                Picture(Cover.OfEpisode(e.key), now.podcast, Modifier.size(172.dp))
                Text(now.title.ifEmpty { "Untitled episode" }, Modifier.padding(top = 8.dp), fontSize = 22.sp, lineHeight = 27.sp, fontWeight = FontWeight.Bold, textAlign = TextAlign.Center)
                Text(now.podcast, Modifier.clip(RoundedCornerShape(8.dp)).clickable { m.open(Screen.Podcast(e.key.slug)) }.padding(8.dp, 4.dp), color = colors.accentText, textAlign = TextAlign.Center)
            }
        }
        item {
            // The round button sits on the line above the first row of actions.
            Box(Modifier.fillMaxWidth().padding(top = 8.dp), contentAlignment = Alignment.TopCenter) {
                Column(Modifier.padding(top = 38.dp)) {
                    HorizontalDivider(color = colors.line)
                    Row(Modifier.fillMaxWidth().padding(start = 4.dp, end = 4.dp, top = 12.dp)) {
                        when {
                            progress != null -> Do(Icons.Close, "Stop ${(progress * 100).toInt()}%", colors.ok) { m.cancelDownload(e.key) }
                            file != null -> Do(Icons.Phone, megabytes(file.bytes.toLong()), colors.ok, "On this phone, ${megabytes(file.bytes.toLong())}")
                            e.key in m.expected -> Do(Icons.Close, "Waiting", colors.ok, "Do not download") { m.expectNoMore(e.key) }
                            episode != null -> Do(Icons.Download, "Download", colors.ok) { m.fetch(now, ready, busy) }
                            else -> Do(Icons.Download, "Download", colors.text3)
                        }
                        Do(Icons.Next, "Play next", colors.place.upNext) { m.queue(now, true) }
                        Spacer(Modifier.width(92.dp))
                        if (heard?.finished == true) Do(Icons.Progress, "Not played", colors.accentText) { m.setPlayed(now, false) }
                        else Do(Icons.Check, "Played", colors.accentText, "Mark as played") { m.setPlayed(now, true) }
                        if (e.key in m.lists.archived) Do(Icons.Archive, "Unarchive", colors.accentText) { m.archive(listOf(now), false) }
                        else Do(Icons.Archive, "Archive", colors.text2) { m.archive(listOf(now), true) }
                    }
                    Row(Modifier.fillMaxWidth().padding(4.dp, 8.dp)) {
                        Do(Icons.Last, "Play last", colors.place.upNext) { m.queue(now, false) }
                        Do(Icons.Playlist, "Playlist", colors.place.playlists, "Add to playlist") { choosing = true }
                        if (ready && !busy) Do(Icons.Sync, "Redo cuts", colors.cut) { redoing = true }
                        if (file != null) Do(Icons.Trash, "Off phone", colors.dangerText, "Delete from phone") { m.delete(listOf(e.key), fromServer = false) }
                        if (ready) Do(Icons.TrashServer, if (file != null) "Off server" else "Delete", colors.dangerText, "Delete from server") { m.delete(listOf(e.key), fromServer = true) }
                    }
                    HorizontalDivider(color = colors.line)
                }
                when {
                    file != null || ready -> Round(if (playing) Icons.Pause else Icons.Play, if (playing) "Pause" else "Play", colors.accent, colors.onAccent) { if (playing) m.player.toggle() else m.player.play(now) }
                    busy -> {
                        Round(Icons.Close, "Stop processing", colors.raised, colors.cut) { m.cancel(e.key) }
                        if (job != null) CircularProgressIndicator({ job.progress / 100 }, Modifier.size(76.dp), color = colors.cut, trackColor = colors.line)
                    }
                    episode != null -> Round(Icons.Scissors, if (state is EpisodeState.Failed) "Try again to remove ads" else "Remove ads on the server", colors.cut, colors.bg) { m.process(episode) }
                }
            }
        }
        item {
            Column(Modifier.padding(16.dp, 12.dp), Arrangement.spacedBy(12.dp)) {
                Row(Modifier.fillMaxWidth(), Arrangement.SpaceBetween) {
                    Text(day(episode?.published), color = colors.text3, fontSize = 14.sp)
                    val left = heard?.takeIf { it.position > 0 && !it.finished }?.let { "${length(it.duration - it.position)} left" }
                    Text(left ?: now.duration?.let(::length).orEmpty(), color = if (left != null) colors.accentText else colors.text3, fontSize = 14.sp)
                }
                if (file == null && !ready) when {
                    busy -> Text(if (job != null) "${stage(job.stage)} ${job.progress.toInt()}%" else "In the server's queue", color = colors.cut)
                    e.key in m.expected -> Text("It downloads when its ads are removed.", color = colors.text2)
                    episode != null -> {
                        if (episode.audioRemoved) Text("The ad-free audio was deleted from the server.", color = colors.text2)
                        if (state is EpisodeState.Failed) Text("Processing failed. ${state.reason}", color = colors.dangerText)
                        Text(if (state is EpisodeState.Failed) "Tap the scissors to try again." else "Tap the scissors to remove the ads on the server.", color = colors.text2)
                    }
                }
                if (episode != null && episode.timeSaved > 0) Row(
                    Modifier.fillMaxWidth().clip(RoundedCornerShape(12.dp)).background(colors.cut.copy(alpha = .16f)).padding(14.dp),
                    Arrangement.spacedBy(10.dp), Alignment.CenterVertically,
                ) {
                    androidx.compose.material3.Icon(Icons.Scissors, null, tint = colors.cut)
                    Text("${episode.adsRemoved} ads cut, ${clock(episode.timeSaved)} saved", color = colors.cut, fontWeight = FontWeight.Medium)
                }
            }
        }
        if (details == null) item { found.problem?.let { Problem(it, again = found.again) } ?: Waiting() }
        else {
            if (details.description.isNotBlank()) item { Section("Show notes") { Notes(details.description) } }
            if (details.chapters.isNotEmpty()) item {
                Section("Chapters") { Chapters(details.chapters, null) { m.player.play(now, it) } }
            }
            item { Section("Details") { Facts(details, listOf("Size" to (details.fileSize?.let { megabytes(it.toLong()) }.orEmpty()), "Ads removed" to day(details.processedAt))) } }
            if (details.transcript.isNotBlank()) item {
                Section("Transcript") {
                    if (transcript) {
                        if (details.passages.isEmpty()) SelectionContainer { Text(details.transcript, color = colors.text2, lineHeight = 22.sp) }
                        else {
                            Text("Tap a passage to hear it.", color = colors.text3, fontSize = 13.sp)
                            for (p in details.passages) PassageText(p, null) { m.player.play(now, p.start()) }
                        }
                    }
                    Text(if (transcript) "Hide" else "Show", Modifier.clickable { transcript = !transcript }.padding(vertical = 8.dp), color = colors.accentText)
                }
            }
        }
    }
}

/** An action as an icon with its name below. All in a row are equally wide. */
@Composable
fun RowScope.Do(icon: ImageVector, name: String, tint: Color, about: String = name, what: (() -> Unit)? = null) = Column(
    Modifier.weight(1f).clip(RoundedCornerShape(10.dp))
        .then(if (what != null) Modifier.clickable(role = Role.Button, onClick = what) else Modifier)
        .semantics(mergeDescendants = true) { contentDescription = about }
        .heightIn(60.dp).padding(vertical = 8.dp),
    Arrangement.spacedBy(5.dp), Alignment.CenterHorizontally,
) {
    androidx.compose.material3.Icon(icon, null, Modifier.size(26.dp), tint = tint)
    Under(name)
}

/** The word below an icon. It shrinks before it would be cut off. */
@Composable
fun Under(name: String) = BasicText(name, Modifier.clearAndSetSemantics {}, TextStyle(colors.text2, textAlign = TextAlign.Center), overflow = TextOverflow.Ellipsis, maxLines = 1,
    autoSize = TextAutoSize.StepBased(8.sp, 12.sp, .5.sp))

/** The large round button. */
@Composable
fun Round(icon: ImageVector, name: String, fill: Color, ink: Color, what: () -> Unit) =
    Box(Modifier.size(76.dp).clip(CircleShape).background(fill).clickable(role = Role.Button, onClick = what), Alignment.Center) {
        androidx.compose.material3.Icon(icon, name, Modifier.size(38.dp), tint = ink)
    }

@Composable
private fun Section(title: String, content: @Composable () -> Unit) = Column(Modifier.padding(16.dp, 10.dp)) {
    Heading(title, Modifier.padding(bottom = 6.dp)); content()
}

@Composable
fun Chapters(all: List<app.subcast.core.Chapter>, at: Double?, open: (Double) -> Unit) = Column {
    val current = at?.let { now -> all.indexOfLast { it.start <= now } }
    all.forEachIndexed { i, c ->
        val on = i == current
        Row(Modifier.fillMaxWidth().clip(RoundedCornerShape(8.dp)).background(if (on) colors.accent.copy(alpha = .16f) else androidx.compose.ui.graphics.Color.Transparent)
            .clickable { open(c.start) }.heightIn(48.dp).padding(horizontal = 10.dp, vertical = 6.dp), Arrangement.spacedBy(16.dp), Alignment.CenterVertically) {
            Text(clock(c.start), color = colors.accentText, fontSize = 14.sp)
            Text(c.title.ifEmpty { "Chapter ${i + 1}" }, color = if (on) colors.text else colors.text2, fontWeight = if (on) FontWeight.Bold else FontWeight.Normal)
        }
    }
}

@Composable
fun DiscoverScreen() {
    val m = model
    val server = m.server ?: return
    var typed by rememberSaveable { mutableStateOf("") }
    var searched by rememberSaveable { mutableStateOf("") }
    var genre by rememberSaveable { mutableStateOf<Int?>(null) }
    val country = remember { Locale.getDefault().country.lowercase().ifEmpty { "us" } }
    val shows = load(searched, genre) {
        if (searched.isNotEmpty()) server.search(searched) else server.charts(country, genre?.toUInt())
    }
    val adding = rememberAdding()
    Column {
        Top("Discover", back = false) { Press(Icons.Search, "Search everywhere") { m.open(Screen.Search) } }
        OutlinedTextField(
            typed, { typed = it; if (it.isEmpty()) searched = "" }, Modifier.fillMaxWidth().padding(horizontal = 16.dp),
            placeholder = { Text("Search podcasts or paste a feed address", color = colors.text3, maxLines = 1, overflow = TextOverflow.Ellipsis) }, singleLine = true, shape = androidx.compose.foundation.shape.CircleShape,
            leadingIcon = { androidx.compose.material3.Icon(Icons.Search, null, Modifier.size(20.dp), tint = colors.text2) },
            trailingIcon = { if (typed.isNotEmpty()) Press(Icons.Close, "Clear") { typed = ""; searched = "" } },
            keyboardOptions = KeyboardOptions(imeAction = ImeAction.Search), keyboardActions = KeyboardActions(onSearch = { defaultKeyboardAction(ImeAction.Done); searched = typed.trim() }),
        )
        if (searched.isEmpty()) Row(Modifier.horizontalScroll(rememberScrollState()).padding(16.dp, 10.dp), Arrangement.spacedBy(8.dp)) {
            Chip("Top podcasts", genre == null) { genre = null }
            for (g in remember { genres() }) Chip(g.name, genre == g.id.toInt()) { genre = g.id.toInt() }
        }
        LazyColumn {
            if (searched.startsWith("http://") || searched.startsWith("https://")) item {
                Main("Add this feed to the server", Modifier.fillMaxWidth().padding(16.dp), Icons.Add, enabled = searched !in adding.now) { adding.add(searched, "The podcast") }
            }
            shows.problem?.let { item { Problem(it, again = shows.again) } }
            if (shows.value == null && shows.problem == null) item { Waiting() }
            if (shows.value?.isEmpty() == true) item { Problem("No podcasts found.") }
            items(shows.value.orEmpty()) { ShowRow(it, adding) }
            item { Text(if (searched.isEmpty()) "Charts come from Apple's public podcast directory. Adding a podcast makes your MinusPod server follow it." else "Your MinusPod server did this search.", Modifier.padding(16.dp), color = colors.text3, fontSize = 13.sp) }
        }
    }
}

/** Publishers use the same feed with and without https or a slash. */
private fun String.address() = substringAfter("://").trimEnd('/').lowercase()

/** Has the server follow new podcasts. */
class Adding(private val m: app.subcast.Model) {
    val now = androidx.compose.runtime.mutableStateListOf<String>()

    fun follows(url: String) = m.feeds.orEmpty().any { it.sourceUrl.address() == url.address() }

    fun add(url: String, title: String) {
        now.add(url)
        m.ask {
            try { it.addFeed(url); m.loadFeeds(); m.tell("$title is now on your MinusPod server") } finally { now.remove(url) }
        }
    }
}

@Composable
fun rememberAdding(): Adding { val m = model; return remember { Adding(m) } }

@Composable
fun ShowRow(s: Show, adding: Adding) = Row(
    Modifier.fillMaxWidth().padding(16.dp, 8.dp), Arrangement.spacedBy(12.dp), Alignment.CenterVertically,
) {
    Picture(Cover.OfShow(s.artworkUrl), s.title, Modifier.size(60.dp))
    Column(Modifier.weight(1f)) {
        Text(s.title, fontWeight = FontWeight.Medium, maxLines = 2, overflow = TextOverflow.Ellipsis)
        Text(listOf(s.author, s.category).filter { it.isNotEmpty() }.joinToString(", "), color = colors.text2, fontSize = 13.sp, maxLines = 1, overflow = TextOverflow.Ellipsis)
    }
    when {
        adding.follows(s.feedUrl) -> Text("Added", color = colors.ok, fontWeight = FontWeight.SemiBold)
        else -> (s.feedUrl in adding.now).let { busy -> Main(if (busy) "Adding…" else "Add", enabled = !busy && s.feedUrl.isNotEmpty()) { adding.add(s.feedUrl, s.title) } }
    }
}

@Composable
fun ProfileScreen() = Column(Modifier.verticalScroll(rememberScrollState())) {
    val m = model
    val c = colors.place
    Top("Profile", back = false) { Press(Icons.Search, "Search") { m.open(Screen.Search) } }
    val saved = m.lists.downloads.filter { !it.key.isFile }
    val files = m.lists.downloads.size - saved.size
    Way(Icons.Stats, c.stats, "Statistics", "Listening time and time saved") { m.open(Screen.Stats) }
    Way(Icons.History, c.history, "History", "What you have listened to") { m.open(Screen.History) }
    Way(Icons.Phone, colors.ok, "Downloads", "${episodes(saved.size)}, ${megabytes(saved.sumOf { it.bytes.toLong() })}") { m.open(Screen.Downloads) }
    Way(Icons.File, c.files, "My files", if (files == 0) "Audio files of your own" else if (files == 1) "1 file" else "$files files") { m.open(Screen.Files) }
    val jobs = m.status
    Way(Icons.Server, c.server, "MinusPod server", jobs?.let { "${it.running.size} processing, ${it.waiting.size} waiting" }) { m.open(Screen.ServerJobs) }
    LaunchedEffect(m.server) { m.review.look() }
    Way(Icons.Scissors, colors.cut, "Cut review", when (val n = m.review.waiting) {
        null -> "What the server took for ads"
        0 -> "Nothing waits for you"
        1 -> "1 passage waits for your decision"
        else -> "$n passages wait for your decision"
    }) { m.open(Screen.Cuts) }
    Way(Icons.Sync, c.sync, "Sync", when (m.sync) {
        SyncState.Done -> "In sync with your other devices"
        SyncState.Unavailable -> "Off"
        is SyncState.Failed -> "Not working right now"
        SyncState.Unknown -> null
    }) { m.open(Screen.Sync) }
    Way(Icons.Settings, colors.text2, "Settings", "Theme, playback, archive, import and export") { m.open(Screen.Preferences) }
}

@Composable
fun ServerScreen() {
    val m = model
    val server = m.server ?: return
    DisposableEffect(Unit) {
        m.watchingServer = true
        m.statusWanted.trySend(Unit)
        onDispose { m.watchingServer = false }
    }
    val paused = load(m.changes) { server.paused() }
    var now by remember(paused.value) { mutableStateOf(paused.value) }
    LazyColumn {
        item { Top("MinusPod server") }
        item {
            Row(Modifier.fillMaxWidth().padding(16.dp, 4.dp), Arrangement.spacedBy(12.dp), Alignment.CenterVertically) {
                Text(when (now) { true -> "New jobs are paused"; false -> "New jobs start on their own"; null -> paused.problem.orEmpty() }, Modifier.weight(1f), color = colors.text2)
                now?.let { p -> Quiet(if (p) "Resume" else "Pause new", icon = if (p) Icons.Play else Icons.Pause) { m.ask { now = it.setPaused(!p) } } }
            }
        }
        val s = m.status
        if (s == null) item { Waiting() }
        else {
            if (s.running.isEmpty() && s.waiting.isEmpty()) item { Problem("The server has nothing to do.") }
            items(s.running) { j ->
                Column(Modifier.padding(16.dp, 8.dp).clip(RoundedCornerShape(12.dp)).background(colors.surface).padding(14.dp), Arrangement.spacedBy(10.dp)) {
                    Row(horizontalArrangement = Arrangement.spacedBy(12.dp), verticalAlignment = Alignment.CenterVertically) {
                        Picture(Cover.OfFeed(j.key.slug), j.podcast, Modifier.size(48.dp))
                        Column(Modifier.weight(1f)) {
                            Text(j.title, fontWeight = FontWeight.Medium)
                            Text("${stage(j.stage)} ${j.progress.toInt()}%", color = colors.cut, fontSize = 13.sp)
                        }
                        Press(Icons.Close, "Stop ${j.title}", tint = colors.text2) { m.cancel(j.key) }
                    }
                    LinearProgressIndicator({ j.progress / 100 }, Modifier.fillMaxWidth(), color = colors.cut, trackColor = colors.raised)
                }
            }
            if (s.waiting.isNotEmpty()) item { Heading("Waiting", Modifier.padding(16.dp, 12.dp)) }
            items(s.waiting) { j ->
                Row(Modifier.padding(start = 16.dp, end = 4.dp, top = 6.dp, bottom = 6.dp), Arrangement.spacedBy(12.dp), Alignment.CenterVertically) {
                    Picture(Cover.OfFeed(j.key.slug), j.podcast, Modifier.size(44.dp))
                    Column(Modifier.weight(1f)) { Text(j.title); Text(j.podcast, color = colors.text2, fontSize = 13.sp) }
                    if (j.priority != null) {
                        Press(Icons.Up, "Do ${j.title} next", tint = colors.text2) { m.moveInLine(j.key, true) }
                        Press(Icons.Down, "Do ${j.title} last", tint = colors.text2) { m.moveInLine(j.key, false) }
                    }
                    Press(Icons.Close, "Take ${j.title} out of the queue", tint = colors.text2) { m.cancel(j.key) }
                }
            }
        }
    }
}

@Composable
fun SyncScreen() {
    val m = model
    val scope = rememberCoroutineScope()
    var address by rememberSaveable { mutableStateOf("") }
    var token by remember { mutableStateOf("") }
    var problem by remember { mutableStateOf<String?>(null) }
    var busy by remember { mutableStateOf(false) }
    val service = m.settings.syncService
    Column(Modifier.imePadding().verticalScroll(rememberScrollState())) {
        Top("Sync") { Quiet("Sync now", Modifier.padding(end = 8.dp)) { m.syncNow() } }
        Column(Modifier.padding(16.dp), Arrangement.spacedBy(12.dp)) {
            when (val s = m.sync) {
                SyncState.Done -> {
                    Text("In sync", color = colors.ok, fontWeight = FontWeight.SemiBold)
                    Text(if (service.isEmpty()) "Your MinusPod server keeps it." else "Through $service", color = colors.text2)
                }
                SyncState.Unavailable -> Text("Only on this phone", fontWeight = FontWeight.SemiBold)
                is SyncState.Failed -> { Text("Not in sync", color = colors.dangerText, fontWeight = FontWeight.SemiBold); Text(s.why, color = colors.text2) }
                SyncState.Unknown -> Text("Checking…", color = colors.text2)
            }
            Text((if (service.isEmpty()) "Positions, played marks and Up next follow you to every device that runs SubCast. With the SubCast sync service, so do statistics, stars, bookmarks, playlists, history, folders and the playback settings of podcasts."
                else "Positions, played marks, Up next, statistics, stars, bookmarks, playlists, history, folders and the playback settings of podcasts follow you to every device that runs SubCast.") + " The archive and downloads stay on this phone. Everything keeps working offline.", color = colors.text3)
            if (service.isNotEmpty()) Quiet("Stop using this service") { m.stopSyncService() }
            else if (m.sync != SyncState.Done) {
                Text("Your MinusPod does not keep progress itself. Run the SubCast sync service next to it and enter its address and token.", color = colors.text2)
                fun use() {
                    if (busy || address.isBlank()) return
                    scope.launch { busy = true; problem = m.useSyncService(address, token); busy = false }
                }
                AddressAndSecret(address, token, "Token", "192.168.1.20:8090", { address = it }, { token = it }, ::use)
                problem?.let { Text(it, color = colors.dangerText) }
                Main(if (busy) "Checking…" else "Turn on sync", enabled = !busy && address.isNotBlank(), onClick = ::use)
            }
        }
    }
}
