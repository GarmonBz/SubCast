package app.subcast.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.border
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
import androidx.compose.foundation.layout.widthIn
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
import androidx.compose.material3.Checkbox
import androidx.compose.material3.CheckboxDefaults
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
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
import androidx.compose.ui.semantics.stateDescription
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
import app.subcast.core.EpisodeKey
import app.subcast.core.EpisodeState
import app.subcast.core.Listed
import app.subcast.core.ServerJob
import app.subcast.core.Show
import app.subcast.core.chaptersLength
import app.subcast.core.genres
import app.subcast.core.sameChapter
import app.subcast.day
import app.subcast.download
import app.subcast.episodes
import app.subcast.expectNoMore
import app.subcast.fetch
import app.subcast.isFile
import app.subcast.length
import app.subcast.listed
import app.subcast.megabytes
import java.util.Locale
import kotlinx.coroutines.launch

/** Where a server is connected, and the way back in when the server refuses the saved token. */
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
        Title(if (m.server == null || !m.served) "Connect your MinusPod" else "Sign in again")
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
fun Facts(d: Details, more: List<Pair<String, String>> = emptyList(), title: String? = null) {
    val facts = (more + buildList {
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
    }).filter { it.second.isNotBlank() }
    if (facts.isEmpty()) return
    if (title != null) return Section(title) { Facts(d, more) }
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
    val found = load(e.key, m.changes, m.removals, m.feeds != null) { server.episodeDetails(e.key).also { m.moveBookmarks(e.key) } }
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
    DisposableEffect(e.key, busy) {
        if (busy) { m.following = e.key; m.statusWanted.trySend(Unit) }
        onDispose { if (m.following == e.key) m.following = null }
    }
    val early = file == null && episode != null && m.playsEarly(episode)
    val here = early && m.early?.key == e.key
    val work = rememberWork(server, e.key)
    val log = work.log()
    val original = work.words()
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
                        Do(Icons.Playlist, "Playlist", colors.place.playlists, "Add to playlist") { choosing = true }
                        Spacer(Modifier.width(92.dp))
                        if (heard?.finished == true) Do(Icons.Progress, "Not played", colors.accentText) { m.setPlayed(now, false) }
                        else Do(Icons.Check, "Played", colors.accentText, "Mark as played") { m.setPlayed(now, true) }
                        if (e.key in m.lists.archived) Do(Icons.Unarchive, "Unarchive", colors.accentText) { m.putAway(now, false) }
                        else Do(Icons.Archive, "Archive", colors.text2) { m.putAway(now, true) }
                    }
                    Row(Modifier.fillMaxWidth().padding(4.dp, 8.dp)) {
                        Do(Icons.Last, "Play last", colors.place.upNext) { m.queue(now, false) }
                        Do(Icons.Next, "Play next", colors.place.upNext) { m.queue(now, true) }
                        if (here && busy) Do(Icons.Close, "Stop", colors.cut, "Stop processing") { m.cancel(e.key) }
                        else if (early && !busy) Do(Icons.Scissors, "Process", colors.cut, "Remove ads on the server") { m.process(episode) }
                        if (ready && !busy && m.served) Do(Icons.Sync, "Redo cuts", colors.cut) { redoing = true }
                        if (file != null) Do(Icons.Trash, "Off phone", colors.dangerText, "Delete from phone") { m.delete(listOf(e.key), fromServer = false) }
                        if (ready && m.served) Do(Icons.TrashServer, if (file != null) "Off server" else "Delete", colors.dangerText, "Delete from server") { m.delete(listOf(e.key), fromServer = true) }
                    }
                    HorizontalDivider(color = colors.line)
                }
                when {
                    file != null || ready || here || early && !busy -> Round(if (playing) Icons.Pause else Icons.Play, if (playing) "Pause" else "Play", colors.accent, colors.onAccent) { if (playing) m.player.toggle() else m.player.play(now) }
                    busy -> {
                        Round(Icons.Close, "Stop processing", colors.raised, colors.cut) { m.cancel(e.key) }
                        if (job != null) CircularProgressIndicator({ job.progress / 100 }, Modifier.size(76.dp).clearAndSetSemantics {}, color = colors.cut, trackColor = colors.line)
                    }
                    episode != null -> Round(Icons.Scissors, if (state is EpisodeState.Failed) "Try again to remove ads" else "Remove ads on the server", colors.cut, colors.bg) { m.process(episode) }
                }
            }
        }
        item {
            Column(Modifier.padding(16.dp, 12.dp), Arrangement.spacedBy(12.dp)) {
                Row(Modifier.fillMaxWidth(), Arrangement.spacedBy(8.dp), Alignment.CenterVertically) {
                    Text(day(episode?.published), Modifier.weight(1f), color = colors.text3, fontSize = 14.sp)
                    val left = heard?.takeIf { it.position > 0 && !it.finished }?.let { "${length(it.duration - it.position)} left" }
                    if (left != null && heard.duration > 0) HeardBar(e.key, Cover.OfEpisode(e.key), (heard.position / heard.duration).toFloat())
                    Text(left ?: now.duration?.let(::length).orEmpty(), color = if (left != null) colors.accentText else colors.text3, fontSize = 14.sp)
                }
                if (busy && !here) Work(e.key, job)
                if (file == null && !ready && !(busy && !here)) when {
                    e.key in m.expected -> Text("It downloads when its ads are removed.", color = colors.text2)
                    here -> Text("You hear a preview while the server removes the ads. An ad can slip through.", color = colors.text2)
                    episode != null -> {
                        if (episode.audioRemoved) Text("The ad-free audio was deleted from the server.", color = colors.text2)
                        if (state is EpisodeState.Failed) Text("Processing failed. ${state.reason}", color = colors.dangerText)
                        Text(if (early) "Play it now while the server removes the ads, or let it process the episode first." else if (state is EpisodeState.Failed) "Tap the scissors to try again." else "Tap the scissors to remove the ads on the server.", color = colors.text2)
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
                Section("Chapters") { Chapters(now.key, now.podcast, details.chapters, null) { m.player.play(now, it) } }
            }
            item { Facts(details, listOf("Size" to (details.fileSize?.let { megabytes(it.toLong()) }.orEmpty()), "Ads removed" to day(details.processedAt)), "Details") }
            work(work, details, log)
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
            if (details.hasOriginalWords) originalWords(work, original)
        }
    }
}

/** What the server does to remove the ads, or how long the episode still has to wait for that. */
@Composable
private fun Work(key: EpisodeKey, job: ServerJob?) = Column(
    Modifier.fillMaxWidth().clip(RoundedCornerShape(12.dp)).background(colors.surface).padding(16.dp), Arrangement.spacedBy(10.dp),
) {
    val m = model
    if (job != null) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Text("Removing ads", Modifier.weight(1f), fontWeight = FontWeight.SemiBold)
            job.took?.let { Text(it, color = colors.text2, fontSize = 13.sp) }
        }
        for (s in job.steps) Row(
            Modifier.fillMaxWidth().semantics(mergeDescendants = true) { stateDescription = if (s.done) "Done" else if (s.now) "At work" else "Still to do" },
            Arrangement.spacedBy(12.dp), Alignment.CenterVertically,
        ) {
            if (s.done || s.now) androidx.compose.material3.Icon(if (s.done) Icons.Check else Icons.Scissors, null, Modifier.size(20.dp), tint = if (s.done) colors.ok else colors.cut)
            else Box(Modifier.size(20.dp).padding(3.dp).border(1.5.dp, colors.text3, CircleShape))
            Column(Modifier.weight(1f), Arrangement.spacedBy(6.dp)) {
                Text(s.name, color = if (s.now) colors.cut else if (s.done) colors.text else colors.text3, fontSize = 15.sp, fontWeight = if (s.now) FontWeight.SemiBold else FontWeight.Normal)
                s.part?.let { part -> LinearProgressIndicator({ part }, Modifier.fillMaxWidth(), color = colors.cut, trackColor = colors.line, drawStopIndicator = {}) }
            }
            if (s.text.isNotEmpty()) Text(s.text, color = colors.cut, fontSize = 13.sp)
        }
    } else {
        val waits = m.status?.waiting?.find { it.key == key }
        Row(horizontalArrangement = Arrangement.spacedBy(12.dp), verticalAlignment = Alignment.CenterVertically) {
            androidx.compose.material3.Icon(Icons.Progress, null, Modifier.size(24.dp), tint = colors.cut)
            Column(Modifier.weight(1f)) {
                Text(waits?.place ?: "In the server's queue", fontWeight = FontWeight.SemiBold)
                waits?.waited?.let { Text(it, color = colors.text2, fontSize = 13.sp) }
                waits?.held?.let { Text(it, color = colors.cut, fontSize = 13.sp) }
            }
            if (waits?.priority != null && m.status?.waiting?.firstOrNull()?.key != key) Quiet("Do it next") { m.moveInLine(key, true) }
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
fun Section(title: String, content: @Composable () -> Unit) = Column(Modifier.padding(16.dp, 10.dp)) {
    Heading(title, Modifier.padding(bottom = 6.dp)); content()
}

@Composable
fun Chapters(key: app.subcast.core.EpisodeKey, podcast: String, all: List<app.subcast.core.Chapter>, at: Double?, plays: List<Boolean> = emptyList(), choice: ChapterChoice? = null, open: (Double) -> Unit) = Column {
    val current = at?.let { now -> all.indexOfLast { it.start <= now } }
    // Without any, the list needs no room for them.
    val pictured = all.any { it.image.isNotEmpty() }
    val paint = paint(Cover.OfEpisode(key))
    all.forEachIndexed { i, c ->
        val on = i == current
        Row(Modifier.fillMaxWidth().clip(RoundedCornerShape(8.dp)).background(if (on) colors.accent.copy(alpha = .16f) else androidx.compose.ui.graphics.Color.Transparent)
            .clickable { if (choice != null) choice.play(i, !sounds(plays, i)) else open(c.start) }.heightIn(48.dp).padding(horizontal = 10.dp, vertical = 6.dp), Arrangement.spacedBy(if (choice != null) 10.dp else 12.dp), Alignment.CenterVertically) {
            if (choice != null) Checkbox(sounds(plays, i), null, colors = CheckboxDefaults.colors(checkedColor = colors.accent, checkmarkColor = colors.onAccent))
            // The same as below the waveform.
            sounds(plays, i).let { on -> Text("${i + 1}", Modifier.widthIn(26.dp).clip(RoundedCornerShape(4.dp)).background(if (on) paint.mark else colors.line).padding(horizontal = 4.dp, vertical = 1.dp), color = if (on) paint.onMark else colors.text2, fontSize = 13.sp, lineHeight = 18.sp, fontWeight = FontWeight.Bold, textAlign = TextAlign.Center) }
            if (pictured) ChapterPicture(key, c, podcast, Modifier.size(44.dp), 6.dp)
            Text(clock(c.start), color = colors.accentText, fontSize = 14.sp)
            Text(c.title.ifEmpty { "Chapter ${i + 1}" }, Modifier.weight(1f), color = if (!sounds(plays, i)) colors.text3 else if (on) colors.text else colors.text2, fontWeight = if (on) FontWeight.Bold else FontWeight.Normal)
            if (!sounds(plays, i)) Text(if (choice?.always(i) ?: skippedAlways(key, c)) "Always skipped" else "Skipped", color = colors.text3, fontSize = 13.sp)
            if (choice != null && c.title.isNotBlank()) choice.More(i, c.title)
        }
    }
}

private fun sounds(plays: List<Boolean>, chapter: Int) = plays.getOrElse(chapter) { true }

@Composable
private fun skippedAlways(key: EpisodeKey, c: app.subcast.core.Chapter) = model.lists.skippedChapters[key.slug].orEmpty().any { sameChapter(it, c.title) }

/** Which of these chapters play. All, until that is known. */
@Composable
fun chapterPlays(key: EpisodeKey, all: List<app.subcast.core.Chapter>): List<Boolean> {
    val m = model
    val titles = remember(all) { all.map { it.title } }
    val found = load(key, titles, m.lists) { titles to m.chaptersPlaying(key, titles) }.value
    return found?.takeIf { it.first === titles }?.second.orEmpty()
}

/** What the listener can do while the ticks show. */
class ChapterChoice(private val m: app.subcast.Model, private val key: EpisodeKey, private val titles: List<String>) {
    fun play(chapter: Int, on: Boolean) = m.chooseChapter(key, titles, chapter, on)
    fun always(chapter: Int) = m.lists.skippedChapters[key.slug].orEmpty().any { sameChapter(it, titles[chapter]) }

    @Composable
    fun More(chapter: Int, title: String) = Box {
        var open by remember { mutableStateOf(false) }
        val always = always(chapter)
        Press(Icons.More, "More for $title", tint = colors.text3) { open = true }
        DropdownMenu(open, { open = false }, containerColor = colors.raised) {
            DropdownMenuItem({ Text(if (always) "Stop skipping it in this podcast" else "Always skip in this podcast") }, { open = false; m.skipChapterAlways(key, titles, chapter, !always) },
                leadingIcon = { androidx.compose.material3.Icon(if (always) Icons.Play else Icons.ChapterNext, null, tint = if (always) colors.ok else colors.place.upNext) })
        }
    }
}

/** The chapters of what is playing, with the button for choosing which of them play. */
@Composable
fun ChooseChapters(key: EpisodeKey, podcast: String, all: List<app.subcast.core.Chapter>, plays: List<Boolean>, at: Double, length: Double, open: (Double) -> Unit) = Column {
    val m = model
    var choosing by remember(key) { mutableStateOf(false) }
    val out = plays.count { !it }
    Row(Modifier.fillMaxWidth().padding(start = 10.dp, bottom = 4.dp), Arrangement.spacedBy(10.dp), Alignment.CenterVertically) {
        val text = if (out == 0 && !choosing) "" else "${all.size - out} of ${all.size} play, ${clock(chaptersLength(all.map { it.start }, plays, length))}"
        Text(text, Modifier.weight(1f), color = colors.text2, fontSize = 13.sp)
        if (choosing) Main("Done") { choosing = false } else Quiet("Choose") { choosing = true }
    }
    val choice = remember(key, all) { ChapterChoice(m, key, all.map { it.title }) }
    Chapters(key, podcast, all, at, plays, choice.takeIf { choosing }, open)
}

/** The country whose charts are shown. */
fun country() = Locale.getDefault().country.lowercase().ifEmpty { "us" }

/** For a feed address that was typed or pasted. */
@Composable
fun LookAt(address: String) {
    val m = model
    Main("Look at this podcast", Modifier.fillMaxWidth().padding(16.dp)) { m.open(Screen.Preview(Show("", "", address, "", "", ""))) }
}

fun String.same(url: String) = address() == url.address()

/** Publishers use the same feed with and without https or a slash. */
private fun String.address() = substringAfter("://").trimEnd('/').lowercase()

/** Has the server follow new podcasts. */
class Adding(private val m: app.subcast.Model) {
    val now = androidx.compose.runtime.mutableStateListOf<String>()

    /** The podcast on the server with this feed. */
    fun slug(url: String) = m.feeds.orEmpty().find { it.sourceUrl.same(url) }?.slug

    fun add(url: String, title: String) {
        now.add(url)
        m.ask {
            try { it.addFeed(url); m.syncSoon(); m.loadFeeds(); m.tell(if (m.served) "$title is now on your MinusPod server" else "You follow $title now") } finally { now.remove(url) }
        }
    }
}

@Composable
fun rememberAdding(): Adding { val m = model; return remember { Adding(m) } }

@Composable
fun ShowRow(s: Show, adding: Adding) {
  val m = model
  val there = adding.slug(s.feedUrl)
  Row(
    Modifier.fillMaxWidth().clickable(onClickLabel = "More about it", enabled = s.feedUrl.isNotEmpty()) { m.open(if (there != null) Screen.Podcast(there) else Screen.Preview(s)) }.padding(16.dp, 8.dp),
    Arrangement.spacedBy(12.dp), Alignment.CenterVertically,
  ) {
    Picture(Cover.OfShow(s.artworkUrl), s.title, Modifier.size(60.dp))
    Column(Modifier.weight(1f)) {
        Text(s.title, fontWeight = FontWeight.Medium, maxLines = 2, overflow = TextOverflow.Ellipsis)
        Text(listOf(s.author, s.category).filter { it.isNotEmpty() }.joinToString(", "), color = colors.text2, fontSize = 13.sp, maxLines = 1, overflow = TextOverflow.Ellipsis)
    }
    when {
        there != null -> Text("Added", color = colors.ok, fontWeight = FontWeight.SemiBold)
        else -> (s.feedUrl in adding.now).let { busy -> Main(if (busy) "Adding…" else "Add", enabled = !busy && s.feedUrl.isNotEmpty()) { adding.add(s.feedUrl, s.title) } }
    }
  }
}

@Composable
fun ProfileScreen() = Column(Modifier.verticalScroll(rememberScrollState())) {
    val m = model
    val c = colors.place
    Top("Profile", back = false) { Press(Icons.Search, "Search") { m.open(Screen.Search) } }
    val saved = m.lists.downloads.filter { !it.key.isFile }
    val files = m.lists.downloads.size - saved.size
    Way(Icons.Stats, c.stats, "Statistics", if (m.served) "Listening time and time saved" else "Listening time") { m.open(Screen.Stats) }
    Way(Icons.History, c.history, "History", "What you have listened to") { m.open(Screen.History) }
    Way(Icons.Phone, colors.ok, "Downloads", "${episodes(saved.size)}, ${megabytes(saved.sumOf { it.bytes.toLong() })}") { m.open(Screen.Downloads) }
    Way(Icons.File, c.files, "My files", if (files == 0) "Audio files of your own" else if (files == 1) "1 file" else "$files files") { m.open(Screen.Files) }
    if (m.served) {
        val jobs = m.status
        Way(Icons.Server, c.server, "MinusPod server", if (m.statusProblem != null) "Cannot say what it does right now" else jobs?.let { "${it.running.size} processing, ${it.waiting.size} waiting" }) { m.open(Screen.ServerJobs) }
        LaunchedEffect(m.server) { m.review.look() }
        Way(Icons.Scissors, colors.cut, "Cut review", when (val n = m.review.waiting) {
            null -> "What the server took for ads"
            0 -> "Nothing waits for you"
            1 -> "1 passage waits for your decision"
            else -> "$n passages wait for your decision"
        }) { m.open(Screen.Cuts) }
    }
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
        val old = m.statusProblem
        if (old != null) item { Problem(if (s == null) old else "This may be out of date. $old") }
        if (s == null) { if (old == null) item { Waiting() } }
        else {
            if (old == null && s.running.isEmpty() && s.waiting.isEmpty()) item { Problem("The server has nothing to do.") }
            items(s.running) { j ->
                Column(Modifier.padding(16.dp, 8.dp).clip(RoundedCornerShape(12.dp)).background(colors.surface).padding(14.dp), Arrangement.spacedBy(10.dp)) {
                    Row(horizontalArrangement = Arrangement.spacedBy(12.dp), verticalAlignment = Alignment.CenterVertically) {
                        Picture(Cover.OfFeed(j.key.slug), j.podcast, Modifier.size(48.dp))
                        Column(Modifier.weight(1f)) {
                            Text(j.title, fontWeight = FontWeight.Medium)
                            Text(j.podcast, color = colors.text2, fontSize = 13.sp)
                        }
                        Press(Icons.Close, "Stop ${j.title}", tint = colors.text2) { m.cancel(j.key) }
                    }
                    LinearProgressIndicator({ j.progress / 100 }, Modifier.fillMaxWidth(), color = colors.cut, trackColor = colors.raised)
                    Row(Modifier.fillMaxWidth(), Arrangement.spacedBy(12.dp)) {
                        Text(j.stageText, Modifier.weight(1f), color = colors.cut, fontSize = 14.sp)
                        Text("${j.progress.toInt()}%", color = colors.cut, fontSize = 14.sp, fontWeight = FontWeight.Medium)
                    }
                    j.stageProgress?.let { Text(it, color = colors.text2, fontSize = 13.sp) }
                    j.times?.let { Text(it, color = colors.text2, fontSize = 13.sp) }
                }
            }
            if (s.waiting.isNotEmpty()) item { Heading("Waiting", Modifier.padding(16.dp, 12.dp)) }
            items(s.waiting) { j ->
                Row(Modifier.padding(start = 16.dp, end = 4.dp, top = 6.dp, bottom = 6.dp), Arrangement.spacedBy(12.dp), Alignment.CenterVertically) {
                    Picture(Cover.OfFeed(j.key.slug), j.podcast, Modifier.size(44.dp))
                    Column(Modifier.weight(1f)) {
                        Text(j.title)
                        Text(j.podcast, color = colors.text2, fontSize = 13.sp)
                        j.times?.let { Text(it, color = colors.text2, fontSize = 13.sp) }
                        j.held?.let { Text(it, color = colors.cut, fontSize = 13.sp) }
                    }
                    if (j.priority != null) {
                        Press(Icons.Up, "Do ${j.title} next", tint = colors.text2) { m.moveInLine(j.key, true) }
                        Press(Icons.Down, "Do ${j.title} last", tint = colors.text2) { m.moveInLine(j.key, false) }
                    }
                    Press(Icons.Close, "Take ${j.title} out of the queue", tint = colors.text2) { m.cancel(j.key) }
                }
            }
            item { Heading("The queue", Modifier.padding(16.dp, 12.dp)) }
            items(s.facts) { f ->
                Row(Modifier.fillMaxWidth().padding(16.dp, 5.dp), Arrangement.spacedBy(12.dp)) {
                    Text(f.name, Modifier.width(120.dp), color = colors.text2, fontSize = 14.sp)
                    Text(f.text, Modifier.weight(1f), color = if (f.warns) colors.cut else colors.text, fontSize = 14.sp)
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
    var service by remember { mutableStateOf(m.settings.syncService) }
    var resting by remember { mutableStateOf(m.settings.syncResting) }
    Column(Modifier.imePadding().verticalScroll(rememberScrollState())) {
        Top("Sync") { Quiet("Sync now", Modifier.padding(end = 8.dp)) { m.syncNow() } }
        Column(Modifier.padding(16.dp), Arrangement.spacedBy(12.dp)) {
            when (val s = m.sync) {
                SyncState.Done -> {
                    Text("In sync", color = colors.ok, fontWeight = FontWeight.SemiBold)
                    Text(if (service.isEmpty() || resting) "Your MinusPod server keeps it." else "Through $service", color = colors.text2)
                }
                SyncState.Unavailable -> Text("Only on this phone", fontWeight = FontWeight.SemiBold)
                is SyncState.Failed -> { Text("Not in sync", color = colors.dangerText, fontWeight = FontWeight.SemiBold); Text(s.why, color = colors.text2) }
                SyncState.Unknown -> Text("Checking…", color = colors.text2)
            }
            Text("Positions, played marks, Up next, statistics, stars, bookmarks, playlists, history, folders and the playback settings of podcasts follow you to every device that runs SubCast. So do archived and deleted episodes. Downloads stay on this phone. Everything keeps working offline.", color = colors.text3)
            if (!m.served && service.isNotEmpty()) Text(if (m.heldBack > 0) "The other podcasts you follow are the same on all devices." else "The podcasts you follow are the same on all devices.", color = colors.text3)
            if (service.isNotEmpty() && !resting && !m.served) {
                if (m.heldBack > 0) {
                    Text(if (m.heldBack == 1) "1 podcast only on this phone" else "${m.heldBack} podcasts only on this phone", Modifier.padding(top = 12.dp), fontWeight = FontWeight.SemiBold)
                    Text("The address seems to be for you alone, as with podcasts you pay for. Shared, it is kept in your sync service, where its key can be read.", color = colors.text2)
                    Quiet("Share too") { m.shareHeldBack() }
                }
                Quiet("Stop using this service") { m.stopSyncService(); service = "" }
            }
            else if (service.isNotEmpty() && !resting) {
                Text("Sync without this service", Modifier.padding(top = 12.dp), fontWeight = FontWeight.SemiBold)
                Text("MinusPod 2.107.1 and newer can sync by itself, with the sign-in you already have. The first time, this phone sends it everything it knows. Switch all your devices: until then they do not see each other's changes. The service is kept, so that you can go back.", color = colors.text2)
                problem?.let { Text(it, color = colors.dangerText) }
                Main(if (busy) "Checking…" else "Switch to MinusPod", enabled = !busy) {
                    scope.launch { busy = true; problem = m.switchToMinusPod(); resting = m.settings.syncResting; busy = false }
                }
                if (!busy) Quiet("Stop using this service") { m.stopSyncService(); service = "" }
            } else if (service.isNotEmpty() && m.served) {
                Text("Your sync service", Modifier.padding(top = 12.dp), fontWeight = FontWeight.SemiBold)
                Text("$service is no longer used on this phone. Let it run until all your devices have switched.", color = colors.text2)
                Row(horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                    Quiet("Go back") { m.backToSyncService(); resting = false }
                    Quiet("Forget it") { m.stopSyncService(); service = ""; resting = false }
                }
            }
            else if (m.sync != SyncState.Done) {
                Text(if (m.served) "Your MinusPod does not keep progress itself. Update it to version 2.107.1 or newer, or run the SubCast sync service next to it and enter its address and token."
                    else "To sync without a MinusPod server, run the SubCast sync service somewhere and enter its address and token.", color = colors.text2)
                fun use() {
                    if (busy || address.isBlank()) return
                    scope.launch { busy = true; problem = m.useSyncService(address, token); service = m.settings.syncService; resting = false; busy = false }
                }
                AddressAndSecret(address, token, "Token", "192.168.1.20:8090", { address = it }, { token = it }, ::use)
                problem?.let { Text(it, color = colors.dangerText) }
                Main(if (busy) "Checking…" else "Turn on sync", enabled = !busy && address.isNotBlank(), onClick = ::use)
            }
        }
    }
}
