package app.subcast.ui

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.detectVerticalDragGestures
import androidx.compose.foundation.gestures.horizontalDrag
import androidx.compose.foundation.interaction.collectIsDraggedAsState
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.asPaddingValues
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.ime
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.pager.HorizontalPager
import androidx.compose.foundation.pager.rememberPagerState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicText
import androidx.compose.foundation.text.TextAutoSize
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.BottomSheetScaffold
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.SheetValue
import androidx.compose.material3.Slider
import androidx.compose.material3.SliderDefaults
import androidx.compose.material3.Text
import androidx.compose.material3.rememberBottomSheetScaffoldState
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.BlendMode
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.CompositingStrategy
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.PathEffect
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.drawscope.clipRect
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.graphics.lerp
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.input.pointer.AwaitPointerEventScope
import androidx.compose.ui.input.pointer.PointerInputChange
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.Layout
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.ProgressBarRangeInfo
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.progressBarRangeInfo
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.setProgress
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.drawText
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.rememberTextMeasurer
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import app.subcast.Action
import app.subcast.Cover
import app.subcast.Marking
import app.subcast.Preview
import app.subcast.Screen
import app.subcast.chapterAfter
import app.subcast.chapterBefore
import app.subcast.clock
import app.subcast.core.Chapter
import app.subcast.core.EpisodeKey
import app.subcast.core.Listed
import app.subcast.core.Passage
import app.subcast.core.Span
import app.subcast.core.chapterMarks
import app.subcast.core.closeTimes
import app.subcast.core.spectrumEnds
import app.subcast.download
import app.subcast.isFile
import app.subcast.playing
import app.subcast.speedName
import kotlin.math.abs
import kotlin.math.roundToInt
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.drop
import kotlinx.coroutines.launch

/** Keeps the position moving while a screen shows it. */
@Composable
fun Ticking() {
    val p = model.player
    LaunchedEffect(p.playing) { while (p.playing) { p.tick(); delay(500) } }
}

@Composable
fun MiniPlayer() {
    val m = model
    val now = m.player.now ?: return
    val p = m.player
    var menu by remember { mutableStateOf(false) }
    val art = Cover.OfEpisode(now.key)
    // A touch of the cover's colour, as in the player.
    val back = lerp(colors.surface, paint(art).back, .5f)
    Box(Modifier.padding(horizontal = 8.dp).padding(bottom = 6.dp)) {
        Column(
            Modifier.clip(RoundedCornerShape(14.dp)).background(back)
                .pointerInput(Unit) { var up = 0f; detectVerticalDragGestures({ up = 0f }, { if (up < -24.dp.toPx()) m.open(Screen.Player) }) { _, by -> up += by } }
                .combinedClickable(onLongClickLabel = "More", onLongClick = { menu = true }, onClickLabel = "Open player") { m.open(Screen.Player) }
                .semantics { contentDescription = "${now.title}, ${now.podcast}" },
        ) {
            Box(Modifier.fillMaxWidth().height(66.dp).padding(horizontal = 10.dp)) {
                Picture(art, now.podcast, Modifier.align(Alignment.CenterStart).size(46.dp), 6.dp)
                Row(Modifier.align(Alignment.Center), Arrangement.spacedBy(10.dp), Alignment.CenterVertically) {
                    Skip(Icons.Back10, "${m.prefs.skipBack}", "Back ${m.prefs.skipBack} seconds", 34.dp) { p.skip(-1) }
                    Box(Modifier.size(48.dp).clip(CircleShape).background(colors.accent).clickable { p.toggle() }.semantics { contentDescription = if (p.playing) "Pause" else "Play" }, Alignment.Center) {
                        if (p.loading && p.playing) CircularProgressIndicator(Modifier.size(24.dp), colors.onAccent)
                        else Icon(if (p.playing) Icons.Pause else Icons.Play, null, Modifier.size(24.dp), tint = colors.onAccent)
                    }
                    Skip(Icons.Forward30, "${m.prefs.skipForward}", "Forward ${m.prefs.skipForward} seconds", 34.dp) { p.skip(1) }
                }
                Press(Icons.Queue, "Up next", Modifier.align(Alignment.CenterEnd), tint = colors.place.upNext) { m.open(Screen.UpNext) }
            }
            val part = if (p.duration > 0) (p.position / p.duration).toFloat() else 0f
            LinearProgressIndicator({ part.coerceIn(0f, 1f) }, Modifier.fillMaxWidth().height(3.dp), color = colors.accentText, trackColor = Color.Transparent, gapSize = 0.dp, drawStopIndicator = {})
        }
        DropdownMenu(menu, { menu = false }, containerColor = colors.raised) {
            DropdownMenuItem({ Text("Mark as played") }, { menu = false; m.setPlayed(now, true) }, leadingIcon = { Icon(Icons.Check, null) })
            DropdownMenuItem({ Text("Close and clear Up next") }, { menu = false; p.stop(); m.clearQueue() }, leadingIcon = { Icon(Icons.Close, null) })
        }
    }
}

private enum class Tab(val title: String) { Notes("Notes"), Chapters("Chapters"), Transcript("Transcript"), Bookmarks("Bookmarks") }

private val SPEEDS = listOf(.8f, 1f, 1.2f, 1.4f, 1.6f, 1.8f, 2f, 2.5f)

/** The panel at the bottom of the player shows this much of itself until it is pulled up. */
private val PEEK = 112.dp

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun PlayerScreen() {
    val m = model
    val p = m.player
    val now = p.now
    if (now == null) { LaunchedEffect(Unit) { m.back() }; return }
    val server = m.server ?: return
    val found = load(now.key, m.changes, m.feeds != null) { if (now.key.isFile) null else now.key to server.episodeDetails(now.key).also { m.moveBookmarks(now.key) } }.value?.takeIf { it.first == now.key }?.second
    val details = found?.details
    val early = p.early
    // Those times are for the finished version.
    val chapters = if (early != null) emptyList() else remember(details) { details?.chapters.orEmpty().sortedBy { it.start } }
    val starts = remember(chapters) { chapters.map { it.start } }
    val plays = chapterPlays(now.key, chapters)
    val current = chapters.lastOrNull { it.start <= p.position }
    var chosen by rememberSaveable { mutableStateOf(Tab.Chapters) }
    val tabs = Tab.entries.filter {
        when (it) {
            Tab.Notes -> !now.key.isFile
            Tab.Chapters -> chapters.isNotEmpty()
            Tab.Transcript -> early == null && !details?.transcript.isNullOrBlank()
            else -> true
        }
    }
    val tab = chosen.takeIf { it in tabs } ?: tabs.first()
    // The tabs of another episode, or of one that has just loaded, begin at the chosen one.
    val pager = key(tabs) { rememberPagerState(tabs.indexOf(tab)) { tabs.size } }
    LaunchedEffect(pager) { snapshotFlow { pager.settledPage }.drop(1).collect { chosen = tabs[it] } }
    val sheet = rememberBottomSheetScaffoldState()
    val up = sheet.bottomSheetState.targetValue == SheetValue.Expanded
    val scope = rememberCoroutineScope()
    val marking = m.marking?.takeIf { it.key == now.key && early == null }
    fun leave() { marking?.stop(); m.marking = null }
    BackHandler(marking != null && !up) { leave() }
    BackHandler(up) { scope.launch { sheet.bottomSheetState.partialExpand() } }
    var speeds by remember { mutableStateOf(false) }
    var sleeps by remember { mutableStateOf(false) }
    var menu by remember { mutableStateOf(false) }
    var sharing by remember { mutableStateOf(false) }
    var adding by remember { mutableStateOf(false) }
    var order by remember { mutableStateOf(false) }
    var all by remember { mutableStateOf(false) }
    fun act(a: Action) {
        when (a) {
            Action.Speed -> speeds = true
            Action.Sleep -> sleeps = true
            Action.Star -> m.star(listOf(now), m.lists.starred.none { it.key == now.key })
            Action.Bookmark -> m.bookmark(now, p.position, details?.passages?.said(p.position) ?: current?.title ?: now.title)
            Action.Played -> m.setPlayed(now, true)
            Action.Share -> if (now.key.isFile) m.tell("Your own files have no link to share.") else sharing = true
            Action.Playlist -> adding = true
            Action.Download -> if (m.downloadOf(now.key) != null) m.tell("Already on this phone") else if (now.key !in m.downloading) m.download(now)
            Action.Archive -> m.putAway(now, now.key !in m.lists.archived)
            Action.Podcast -> { m.back(); m.open(if (now.key.isFile) Screen.Files else Screen.Podcast(now.key.slug)) }
            Action.Episode -> if (now.key.isFile) m.tell("Nothing more is known about your own files.") else { m.back(); m.open(Screen.Episode(now)) }
            Action.Missed -> when {
                now.key.isFile -> m.tell("The server knows nothing of your own files.")
                early != null -> m.tell("The server is still at work on this episode. Mark missed ads once it is done.")
                else -> m.marking = Marking(m, now.key)
            }
        }
    }
    val art = Cover.OfEpisode(now.key)
    val pictured = chapters.any { it.image.isNotEmpty() }
    // On the phone before a finger gets to them.
    LaunchedEffect(now.key, chapters) {
        for (c in chapters) if (c.image.isNotEmpty()) m.art.file(Cover.OfChapter(now.key, c.image))
    }
    // The panel begins above the system's own bar.
    val below = WindowInsets.safeDrawing.asPaddingValues().calculateBottomPadding()
    BottomSheetScaffold(
        sheetContent = {
            Panel(tabs, tabs[pager.targetPage.coerceIn(tabs.indices)], up, {
                scope.launch { pager.animateScrollToPage(tabs.indexOf(it)) }
                scope.launch { sheet.bottomSheetState.expand() }
            }) {
                // With other tabs it is another pager. The old one may still ask for a tab that is gone.
                key(tabs) { HorizontalPager(pager, Modifier.fillMaxSize(), key = { tabs.getOrNull(it) ?: it }, verticalAlignment = Alignment.Top) { at -> Box(Modifier.fillMaxSize().padding(horizontal = 16.dp)) { when (tabs.getOrNull(at)) {
                    null -> {}
                    Tab.Notes -> Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState())) { if (details == null) Waiting() else { Notes(details.description); Facts(details) } }
                    Tab.Chapters -> Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState())) {
                        ChooseChapters(now.key, now.podcast, chapters, plays, p.position, p.duration) { p.seekTo(it) }
                    }
                    Tab.Transcript -> if (details != null) {
                        if (details.passages.isNotEmpty()) ReadAlong(details.passages, p.position) { p.seekTo(it) }
                        else SelectionContainer(Modifier.fillMaxSize().verticalScroll(rememberScrollState())) { Text(details.transcript, color = colors.text2, lineHeight = 24.sp) }
                    }
                    Tab.Bookmarks -> Marks(now)
                } } } }
            }
        },
        modifier = Modifier.background(fade(art)),
        scaffoldState = sheet,
        sheetPeekHeight = PEEK + below,
        sheetShape = RoundedCornerShape(topStart = 20.dp, topEnd = 20.dp),
        sheetContainerColor = colors.raised,
        sheetContentColor = colors.text,
        sheetDragHandle = { Box(Modifier.padding(top = 8.dp, bottom = 2.dp).size(36.dp, 4.dp).clip(CircleShape).background(colors.text3)) },
        containerColor = Color.Transparent,
        contentColor = colors.text,
    ) { Column(Modifier.fillMaxSize().padding(bottom = PEEK).windowInsetsPadding(WindowInsets.safeDrawing)) {
        Row(Modifier.fillMaxWidth().padding(horizontal = 4.dp), verticalAlignment = Alignment.CenterVertically) {
            Press(Icons.Down, "Close player") { m.back() }
            Spacer(Modifier.weight(1f))
            // Always in sight, also if its button is behind "More".
            if (Action.Archive !in m.actions.take(Action.SHOWN)) ArchiveTool(now)
            CastButton()
            Press(Icons.Queue, "Up next", tint = colors.place.upNext) { m.open(Screen.UpNext) }
        }
        // With the keyboard open there is no room left for either.
        val typing = WindowInsets.ime.getBottom(LocalDensity.current) > 0
        val near = marking?.view?.takeIf { !typing }
        if (near != null) Spacer(Modifier.weight(1f))
        else Box(Modifier.weight(1f).fillMaxWidth().clipToBounds().padding(horizontal = 24.dp), Alignment.Center) {
            Box(Modifier.padding(vertical = 8.dp).fillMaxHeight().aspectRatio(1f, matchHeightConstraintsFirst = false)) {
                ChapterPicture(now.key, current, now.podcast, Modifier.fillMaxSize(), 16.dp)
                if (chapterPicture(now.key, current) != null)
                    Picture(Cover.OfFeed(now.key.slug), now.podcast, Modifier.align(Alignment.BottomEnd).padding(10.dp).fillMaxSize(.22f).border(3.dp, colors.surface, RoundedCornerShape(10.dp)), 10.dp)
            }
        }
        Column(Modifier.padding(horizontal = 24.dp).padding(top = 4.dp, bottom = 12.dp), horizontalAlignment = Alignment.CenterHorizontally) {
            p.away?.let { Text("Playing on $it", color = colors.ok, fontSize = 13.sp, maxLines = 1, overflow = TextOverflow.Ellipsis) }
            if (early != null) EarlyLine(early, paint(art))
            if (current != null) Text(current.title, color = colors.accentText, fontSize = 13.sp, maxLines = 1, overflow = TextOverflow.Ellipsis)
            Text(now.title, fontSize = 19.sp, fontWeight = FontWeight.Bold, textAlign = TextAlign.Center, maxLines = 2, overflow = TextOverflow.Ellipsis)
            Text(now.podcast, Modifier.clickable { m.back(); m.open(if (now.key.isFile) Screen.Files else Screen.Podcast(now.key.slug)) }.padding(vertical = 2.dp), color = colors.text2, maxLines = 1, overflow = TextOverflow.Ellipsis)
            // Only moves the audio when the finger lets go.
            var drag by remember(now.key) { mutableStateOf<Double?>(null) }
            val at = drag ?: p.position
            val pointed = drag?.let { d -> chapters.lastOrNull { it.start <= d } }
            if (near != null) CloseUp(marking, near, art, at, p.duration, { drag = it }) { marking.stop(); p.seekTo(it) }
            Box {
                SeekBar(now.key, art, at, p.duration, early?.state?.takeIf { !it.complete }?.ready, starts, plays, { drag = it }, marking) { marking?.stop(); p.seekTo(it) }
                if (pictured && pointed != null) Bubble(now, pointed, at, (at / p.duration).toFloat(), Modifier.matchParentSize())
            }
            Row(Modifier.fillMaxWidth().height(26.dp), verticalAlignment = Alignment.CenterVertically) {
                Text(clock(at), color = colors.text2, fontSize = 13.sp)
                val under = pointed?.title?.takeIf { !pictured }.orEmpty()
                if (under.isEmpty() && early == null) Box(Modifier.weight(1f), Alignment.Center) { SpectrumSwitch() }
                else Text(under, Modifier.weight(1f).padding(horizontal = 8.dp), color = colors.accentText, fontSize = 13.sp, textAlign = TextAlign.Center, maxLines = 1, overflow = TextOverflow.Ellipsis)
                Text(left(at), color = colors.text2, fontSize = 13.sp)
            }
            Row(Modifier.fillMaxWidth().padding(top = 4.dp), Arrangement.SpaceEvenly, Alignment.CenterVertically) {
                if (chapters.isNotEmpty()) Press(Icons.ChapterBack, "Previous chapter") { p.seekTo(chapterBefore(starts, plays, p.position)) }
                Skip(Icons.Back10, "${m.prefs.skipBack}", "Back ${m.prefs.skipBack} seconds") { p.skip(-1) }
                Box(Modifier.size(72.dp).clip(CircleShape).background(colors.accent).clickable { p.toggle() }.semantics { contentDescription = if (p.playing) "Pause" else "Play" }, Alignment.Center) {
                    if (p.loading && p.playing) CircularProgressIndicator(Modifier.size(32.dp), colors.onAccent)
                    else Icon(if (p.playing) Icons.Pause else Icons.Play, null, Modifier.size(34.dp), tint = colors.onAccent)
                }
                Skip(Icons.Forward30, "${m.prefs.skipForward}", "Forward ${m.prefs.skipForward} seconds") { p.skip(1) }
                if (chapters.isNotEmpty()) {
                    val next = chapterAfter(starts.playing(plays), p.position)
                    Press(Icons.ChapterNext, "Next chapter", enabled = next != null) { next?.let(p::seekTo) }
                }
            }
        }
        if (marking != null) MarkingControls(marking, ::leave)
        else Row(Modifier.fillMaxWidth().padding(horizontal = 8.dp).padding(bottom = 12.dp)) {
            for (a in m.actions.take(Action.SHOWN)) PlayerButton(a, now) { act(a) }
            Do(Icons.More, "More", colors.text2) { menu = true }
        }
    } }
    if (speeds) SpeedSheet { speeds = false }
    if (sleeps) SleepSheet(chapters.isNotEmpty()) { sleeps = false }
    if (sharing) ShareSheet(now, p.position) { sharing = false }
    if (adding) AddToPlaylist(listOf(now)) { adding = false }
    if (menu) MoreSheet(now, { menu = false; act(it) }, { menu = false; order = true }, { menu = false; all = true }) { menu = false }
    if (order) ActionsSheet { order = false }
    if (all) EpisodeMenu(now, found?.episode) { all = false }
}

/** The chapter under the finger, above the sound so that the finger does not cover it. */
@Composable
private fun Bubble(now: Listed, chapter: Chapter, at: Double, part: Float, modifier: Modifier) = Layout({
    Column(Modifier.width(168.dp).clip(RoundedCornerShape(12.dp)).background(colors.raised).border(1.dp, colors.line, RoundedCornerShape(12.dp)).padding(8.dp), horizontalAlignment = Alignment.CenterHorizontally) {
        ChapterPicture(now.key, chapter, now.podcast, Modifier.size(152.dp), 8.dp)
        Text(chapter.title, Modifier.padding(top = 6.dp), color = colors.text, fontSize = 13.sp, fontWeight = FontWeight.SemiBold, textAlign = TextAlign.Center, maxLines = 2, overflow = TextOverflow.Ellipsis)
        Text(clock(at), color = colors.text2, fontSize = 13.sp)
    }
}, modifier) { inside, room ->
    val card = inside.first().measure(Constraints())
    layout(room.maxWidth, room.maxHeight) {
        val left = (part * room.maxWidth - card.width / 2).roundToInt()
        card.place(left.coerceIn(0, (room.maxWidth - card.width).coerceAtLeast(0)), -card.height - 6.dp.roundToPx())
    }
}

/** How much is left. Nobody knows that yet of a preview, only about how long it will be. */
@Composable
private fun left(at: Double): String {
    val p = model.player
    val early = p.early?.takeIf { !it.state.complete } ?: return "-" + clock(p.duration - at)
    if (!early.sure(p.now?.duration)) return if (early.state.ready > 0) "length unknown" else ""
    return if (p.duration < 60) "" else "about ${(p.duration / 60).roundToInt()} min"
}

/** What takes the place of the actions while missed ads are marked. */
@Composable
private fun MarkingControls(k: Marking, leave: () -> Unit) = Column(Modifier.fillMaxWidth().padding(horizontal = 16.dp).padding(bottom = 10.dp), Arrangement.spacedBy(8.dp)) {
    val spot = k.marks.spot
    if (spot == null) {
        Text(when {
            k.spots == null -> "Looking for stretches that sound like ads"
            k.offers.isEmpty() -> "Nothing stands out. Play the ad, then tap Mark here."
            else -> "The outlined parts sound like ads. Tap those that are, or play the ad and tap Mark here."
        }, Modifier.fillMaxWidth().padding(vertical = 6.dp), color = colors.text2, fontSize = 14.sp, textAlign = TextAlign.Center)
    } else {
        Row(Modifier.fillMaxWidth(), Arrangement.spacedBy(8.dp), Alignment.CenterVertically) {
            End("Begins", spot.start, Modifier.weight(1f)) { k.nudge(true, it) }
            End("Ends", spot.end, Modifier.weight(1f)) { k.nudge(false, it) }
        }
        Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
            OutlinedTextField(spot.sponsor, k::name, Modifier.weight(1f), label = { Text("Sponsor of ad ${(k.marks.chosen ?: 0) + 1} of ${k.marks.all.size}") }, singleLine = true)
            Press(Icons.Trash, "No ad after all") { k.remove() }
        }
    }
    Row(Modifier.fillMaxWidth(), Arrangement.spacedBy(8.dp)) {
        Quiet("Mark here", Modifier.weight(1f), enabled = !k.busy) { k.here() }
        if (spot != null) Quiet(if (k.hearing) "Stop" else "Hear edges", Modifier.weight(1f), enabled = !k.busy) { k.hear() }
        else Quiet("Cancel", Modifier.weight(1f), enabled = !k.busy, onClick = leave)
    }
    if (spot != null) Row(Modifier.fillMaxWidth(), Arrangement.spacedBy(8.dp)) {
        Quiet("Cancel", Modifier.weight(1f), enabled = !k.busy, onClick = leave)
        val n = k.marks.all.size
        Main(if (k.busy) "Telling server" else if (n == 1) "Cut 1 ad" else "Cut $n ads", Modifier.weight(1f), Icons.Scissors, !k.busy) { k.cut() }
    }
}

/** Moves the start or the end of a mark by half a second. */
@Composable
private fun End(name: String, at: Double, modifier: Modifier, by: (Double) -> Unit) = Row(modifier, Arrangement.SpaceBetween, Alignment.CenterVertically) {
    Press(Icons.Minus, "$name earlier") { by(-.5) }
    Column(horizontalAlignment = Alignment.CenterHorizontally) {
        Text(name, color = colors.text2, fontSize = 11.sp, lineHeight = 13.sp)
        Text("${clock(at)}.${(at * 10).toInt() % 10}", fontSize = 14.sp, fontWeight = FontWeight.SemiBold)
    }
    Press(Icons.Add, "$name later") { by(.5) }
}

/** That it is a preview, and how far the server is with it. */
@Composable
private fun EarlyLine(e: Preview, paint: CoverColors) {
    val s = e.state
    val waits = model.player.loading && model.player.playing
    val text = when {
        s.problem != null && !model.player.playing -> "Stopped. Press play to try again."
        s.ready <= 0 && s.problem == null -> "The server prepares the start"
        waits && s.problem == null -> "Waiting for the next part"
        s.ads == 0u -> if (s.complete) "No ads cut" else "No ads cut yet"
        else -> (if (s.ads == 1u) "1 ad cut" else "${s.ads} ads cut") + if (s.complete) "" else " so far"
    }
    Row(Modifier.padding(bottom = 4.dp), Arrangement.spacedBy(8.dp), Alignment.CenterVertically) {
        Text("Preview", Modifier.border(1.dp, paint.mark, RoundedCornerShape(5.dp)).padding(horizontal = 6.dp, vertical = 1.dp), color = paint.mark, fontSize = 12.sp, fontWeight = FontWeight.SemiBold)
        Text(text, color = colors.text2, fontSize = 13.sp, maxLines = 1, overflow = TextOverflow.Ellipsis)
    }
}

/** The names of what the panel holds, always all in sight, and the open one below. */
@Composable
private fun Panel(tabs: List<Tab>, tab: Tab, up: Boolean, open: (Tab) -> Unit, content: @Composable () -> Unit) {
    val p = model.player
    Column(Modifier.fillMaxWidth().fillMaxHeight(.88f)) {
        Row(Modifier.fillMaxWidth().padding(horizontal = 8.dp)) {
            for (t in tabs) Box(
                Modifier.weight(1f).heightIn(48.dp).clip(RoundedCornerShape(10.dp)).selectable(t == tab, role = Role.Tab) { open(t) }.padding(horizontal = 2.dp),
                Alignment.Center,
            ) {
                // Shrinks before it would be cut off.
                BasicText(t.title, style = TextStyle(if (t == tab) colors.accentText else colors.text2, fontWeight = if (t == tab) FontWeight.Bold else FontWeight.Normal),
                    maxLines = 1, autoSize = TextAutoSize.StepBased(9.sp, 15.sp, .5.sp))
            }
        }
        Box(Modifier.weight(1f).fillMaxWidth()) { content() }
        // The big button is covered now.
        if (up) Row(Modifier.fillMaxWidth().navigationBarsPadding().padding(horizontal = 16.dp, vertical = 6.dp), Arrangement.Center, Alignment.CenterVertically) {
            Text(clock(p.position), Modifier.weight(1f), color = colors.text2, fontSize = 13.sp)
            Skip(Icons.Back10, "${model.prefs.skipBack}", "Back ${model.prefs.skipBack} seconds", 30.dp) { p.skip(-1) }
            Box(Modifier.padding(horizontal = 8.dp).size(48.dp).clip(CircleShape).background(colors.accent).clickable { p.toggle() }.semantics { contentDescription = if (p.playing) "Pause" else "Play" }, Alignment.Center) {
                Icon(if (p.playing) Icons.Pause else Icons.Play, null, Modifier.size(24.dp), tint = colors.onAccent)
            }
            Skip(Icons.Forward30, "${model.prefs.skipForward}", "Forward ${model.prefs.skipForward} seconds", 30.dp) { p.skip(1) }
            Text(left(p.position), Modifier.weight(1f), color = colors.text2, fontSize = 13.sp, textAlign = TextAlign.End)
        }
    }
}

/** The bookmarks of this episode. */
@Composable
private fun Marks(now: Listed) {
    val m = model
    val all = m.lists.bookmarks.filter { it.episode.key == now.key }.sortedBy { it.position }
    Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState())) {
        if (all.isEmpty()) Text("Tap Bookmark to find a place in this episode again.", Modifier.padding(horizontal = 10.dp, vertical = 8.dp), color = colors.text2)
        for (b in all) Row(Modifier.fillMaxWidth().clip(RoundedCornerShape(8.dp)).clickable(onClickLabel = "Play from here") { m.player.seekTo(b.position) }.padding(start = 10.dp), Arrangement.spacedBy(16.dp), Alignment.CenterVertically) {
            Text(clock(b.position), color = colors.accentText, fontSize = 14.sp)
            Text(b.title, Modifier.weight(1f), maxLines = 2, overflow = TextOverflow.Ellipsis)
            Press(Icons.Close, "Remove the bookmark", tint = colors.text2) { m.change { it.removeBookmark(b.id) } }
        }
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun SpeedSheet(close: () -> Unit) = ModalBottomSheet(close, sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true), containerColor = colors.surface) {
    val m = model
    val p = m.player
    val slug = p.now?.key?.takeIf { !it.isFile }?.slug
    val now = m.effects(slug)
    var drag by remember { mutableStateOf<Float?>(null) }
    val speed = drag ?: p.speed
    Column(Modifier.padding(horizontal = 16.dp).padding(bottom = 24.dp), Arrangement.spacedBy(12.dp)) {
        if (slug != null) Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            val own = m.show(slug).effects != null
            Chip("All podcasts", !own) { m.setShow(slug) { it.copy(effects = null) } }
            Chip("This podcast", own) { m.setShow(slug) { it.copy(effects = now) } }
        }
        Row(verticalAlignment = Alignment.CenterVertically) {
            Heading("Speed", Modifier.weight(1f))
            Text(speedName(speed), color = colors.accentText, fontSize = 24.sp, fontWeight = FontWeight.Bold)
        }
        for (some in SPEEDS.chunked(4)) Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            for (s in some) {
                val on = abs(p.speed - s) < .01f
                Box(Modifier.weight(1f).heightIn(48.dp).clip(CircleShape).background(if (on) colors.accent else colors.raised).clickable { p.setPlaybackSpeed(s) }.semantics { selected = on }, Alignment.Center) {
                    Text(speedName(s), color = if (on) colors.onAccent else colors.text, fontWeight = FontWeight.SemiBold)
                }
            }
        }
        Slider(speed, { drag = (it * 20).roundToInt() / 20f }, Modifier.semantics { contentDescription = "Speed"; stateDescription = speedName(speed) },
            onValueChangeFinished = { drag?.let(p::setPlaybackSpeed); drag = null }, valueRange = .5f..3f,
            colors = SliderDefaults.colors(thumbColor = colors.accent, activeTrackColor = colors.accent, inactiveTrackColor = colors.line))
        Toggle("Trim silence", "Shortens long pauses", now.trim) { m.setEffects(slug) { e -> e.copy(trim = it) } }
        Toggle("Volume boost", "Makes quiet voices louder", now.boost) { m.setEffects(slug) { e -> e.copy(boost = it) } }
        if (p.away != null) Text("Trim silence and volume boost only work on this phone, not while casting.", color = colors.text2, fontSize = 13.sp)
    }
}

/** Changes between the waveform and the spectrum. */
@Composable
private fun SpectrumSwitch() {
    val m = model
    val on = m.prefs.spectrum
    Box(Modifier.size(40.dp, 26.dp).clip(CircleShape).background(if (on) colors.accent.copy(alpha = .22f) else Color.Transparent)
        .toggleable(on, role = Role.Switch) { m.showSpectrum(it) }.semantics { contentDescription = "Spectrum" }, Alignment.Center) {
        Icon(Icons.Spectrum, null, Modifier.size(20.dp), tint = if (on) colors.accentText else colors.text2)
    }
}

/** The lines of the chapters reach a little above the sound. */
private val ABOVE = 3.dp
private val WAVE = 48.dp
private val TAB = 18.dp
private val TIMES = 18.dp

/** How the episode sounds, with a line and a numbered tab where a chapter begins, and the times. A plain bar while the sound is not known. */
@Composable
private fun SeekBar(key: EpisodeKey, cover: Cover, at: Double, duration: Double, ready: Double?, starts: List<Double>, plays: List<Boolean>, drag: (Double?) -> Unit, marking: Marking? = null, seek: (Double) -> Unit) {
    val (paint, knob, faint) = Triple(paint(cover), colors.text, colors.text2)
    val writer = rememberTextMeasurer()
    val now by rememberUpdatedState(at)
    val sound = wave(key, urgent = true)
    val tones = tones(key)
    val cut = colors.cut
    val grey = colors.line
    val dashes = remember { PathEffect.dashPathEffect(floatArrayOf(10f, 8f)) }
    BoxWithConstraints(Modifier.fillMaxWidth()) {
    val picture = picture(sound, maxWidth, WAVE)
    val wide = maxWidth.value
    val marks = remember(starts, duration, wide) { chapterMarks(starts, duration, wide) }
    // The room is there from the start, so nothing moves once the chapters are known.
    Canvas(
        Modifier.fillMaxWidth().padding(vertical = 4.dp).height(ABOVE + WAVE + TAB + TIMES).graphicsLayer { compositingStrategy = CompositingStrategy.Offscreen }
            .semantics {
                contentDescription = "Position"
                stateDescription = "${clock(now)} of ${clock(duration)}"
                progressBarRangeInfo = ProgressBarRangeInfo(now.toFloat(), 0f..duration.toFloat().coerceAtLeast(1f))
                setProgress { seek(it.toDouble()); true }
            }
            .pointerInput(duration, marking) {
                if (duration > 0) awaitEachGesture {
                    fun time(x: Float) = (x / size.width).coerceIn(0f, 1f) * duration
                    val down = awaitFirstDown()
                    down.consume()
                    // The ends are moved in the close-up if there is one.
                    if (marking != null && mark(marking, down, Span(0.0, duration), marking.view == null)) return@awaitEachGesture
                    var to = time(down.position.x)
                    drag(to)
                    val lifted = horizontalDrag(down.id) { it.consume(); to = time(it.position.x); drag(to) }
                    if (lifted) seek(to)
                    drag(null)
                }
            },
    ) {
        val (above, high) = ABOVE.toPx() to WAVE.toPx()
        val middle = above + high / 2
        val here = if (duration > 0) (at / duration).coerceIn(0.0, 1.0).toFloat() * size.width else 0f
        val edge = if (ready != null && duration > 0) (ready / duration).coerceIn(0.0, 1.0).toFloat() * size.width else null
        if (edge != null) {
            if (picture != null) clipRect(right = edge) { sound(picture, here, above, paint) }
            // What is not there yet. Counted from the end, so that the dots stand still.
            val step = 7.dp.toPx()
            var x = size.width - step
            while (x > edge + step / 2) { drawCircle(paint.rest, 1.2.dp.toPx(), Offset(x, middle)); x -= step }
            if (ready!! > 0) drawRect(paint.mark, Offset((edge - .75.dp.toPx()).coerceAtLeast(0f), above), Size(1.5.dp.toPx(), high))
        } else if (tones != null) tones(tones, here, above, high)
        else if (picture != null) sound(picture, here, above, paint) else {
            val thick = 5.dp.toPx()
            fun bar(end: Float, color: Color) = drawRoundRect(color, Offset(0f, middle - thick / 2), Size(end, thick), CornerRadius(thick / 2))
            bar(size.width, paint.rest)
            bar(here, paint.fill)
        }
        // What does not play is grey, heard or not.
        if (duration > 0) starts.forEachIndexed { i, from ->
            if (plays.getOrElse(i) { true }) return@forEachIndexed
            fun x(t: Double) = (t / duration).coerceIn(0.0, 1.0).toFloat() * size.width
            val (left, right) = x(from) to x(starts.getOrElse(i + 1) { duration })
            clipRect(left, above, right, above + high) {
                if (picture != null && tones == null) {
                    drawRect(Color.Black, blendMode = BlendMode.Clear)
                    sound(picture, 0f, above, paint)
                }
                drawRect(Color.Black.copy(alpha = .55f), blendMode = BlendMode.DstOut)
            }
        }
        if (marking != null && duration > 0) {
            fun x(t: Double) = (t / duration).coerceIn(0.0, 1.0).toFloat() * size.width
            ads(marking, above, high, cut, knob, dashes, marking.view == null, false, tones != null, ::x)
            marking.view?.let { v ->
                val (left, right) = framing(v, duration)
                drawRoundRect(knob, Offset(left, 1.dp.toPx()), Size(right - left, above + high), CornerRadius(3.dp.toPx()), Stroke(1.5.dp.toPx()))
            }
        }
        val reach = if (picture != null || tones != null) high else 18.dp.toPx()
        val (row, top) = above + high to middle - reach / 2 - above
        fun line(x: Float, wide: Dp, color: Color, mode: BlendMode = BlendMode.SrcOver) =
            drawRect(color, Offset((x.dp - wide / 2).toPx().coerceIn(0f, size.width - wide.toPx()), top), Size(wide.toPx(), row - top), blendMode = mode)
        // The page shows through beside a line.
        for (x in marks.lines) line(x, 4.dp, Color.Black, BlendMode.Clear)
        for (x in marks.lines) line(x, 1.5.dp, paint.mark)
        // Drawn like the picture, so a larger text size does not push the numbers out of their tabs.
        fun write(text: String, height: Dp, color: Color, bold: Boolean, x: Float, y: Float) {
            val style = TextStyle(color, height.toSp(), if (bold) FontWeight.Bold else FontWeight.Normal)
            val made = writer.measure(text, style, softWrap = false, maxLines = 1)
            drawText(made, topLeft = Offset((x - made.size.width / 2f).coerceIn(0f, (size.width - made.size.width).coerceAtLeast(0f)), y - made.size.height / 2f))
        }
        if (edge != null && ready!! > 0) write("ready to ${clock(ready)}", 12.dp, knob, false, edge, row + TAB.toPx() / 2)
        for (tab in marks.tabs) {
            val silent = (tab.first.toInt()..tab.last.toInt()).all { plays.getOrNull(it - 1) == false }
            val (left, right) = tab.left.dp.toPx() to (tab.left + tab.width).dp.toPx()
            val (end, notch, r) = Triple(row + TAB.toPx(), 3.dp.toPx(), 2.dp.toPx())
            drawPath(Path().apply {
                moveTo(left, row + r)
                quadraticTo(left, row, left + r, row)
                lineTo(right - r, row)
                quadraticTo(right, row, right, row + r)
                lineTo(right, end)
                lineTo((left + right) / 2, end - notch)
                lineTo(left, end)
                close()
            }, if (silent) grey else paint.mark)
            write(tab.text, 12.dp, if (silent) faint else paint.onMark, true, (left + right) / 2, row + (TAB.toPx() - notch) / 2)
        }
        for (time in marks.times) write(time.text, 11.dp, faint, false, time.center.dp.toPx(), size.height - TIMES.toPx() / 2 + 1.dp.toPx())
        if (duration > 0) {
            if (picture != null || tones != null) drawRoundRect(knob, Offset((here - 1.25.dp.toPx()).coerceIn(0f, size.width - 2.5.dp.toPx()), above), Size(2.5.dp.toPx(), high), CornerRadius(1.dp.toPx()))
            else drawCircle(knob, 8.dp.toPx(), Offset(here.coerceIn(8.dp.toPx(), size.width - 8.dp.toPx()), middle))
        }
    }
    }
}

/** Where a part lies in the whole episode. */
private fun DrawScope.framing(v: Span, duration: Double): Pair<Float, Float> {
    fun x(t: Double) = (t / duration).coerceIn(0.0, 1.0).toFloat() * size.width
    val more = ((12.dp.toPx() - (x(v.to) - x(v.from))) / 2).coerceAtLeast(1.dp.toPx())
    // All of it stays in the picture, also at the beginning and at the end.
    val edge = 1.dp.toPx()
    val left = (x(v.from) - more).coerceAtLeast(edge)
    val right = (x(v.to) + more).coerceAtMost(size.width - edge)
    return left.coerceAtMost(right - 6 * edge) to right.coerceAtLeast(left + 6 * edge)
}

/** What may be an ad has a broken line. Marked ones are filled, with handles at both ends. Tones keep their colours, so there a line has to do. */
private fun DrawScope.ads(k: Marking, top: Float, high: Float, cut: Color, knob: Color, dashes: PathEffect, handles: Boolean, near: Boolean, toned: Boolean, x: (Double) -> Float) {
    for (s in k.offers) {
        val (from, to) = x(s.start) to x(s.end)
        if (to < 0 || from > size.width) continue
        val box = Size((to - from).coerceAtLeast(3.dp.toPx()), high)
        if (!toned) drawRect(cut.copy(alpha = .14f), Offset(from, top), box)
        drawRect(cut, Offset(from, top), box, style = Stroke(1.5.dp.toPx(), pathEffect = dashes))
    }
    k.marks.all.forEachIndexed { i, s ->
        val chosen = i == k.marks.chosen
        val (from, to) = x(s.start) to x(s.end)
        val box = Size((to - from).coerceAtLeast(3.dp.toPx()), high)
        if (toned) drawRect(cut, Offset(from, top), box, style = Stroke(2.dp.toPx()))
        else drawRect(cut.copy(alpha = if (near) .2f else if (chosen) .5f else .3f), Offset(from, top), box)
        // Outside of the mark, so that both ends of a short one can be told apart.
        val (wide, tall) = 7.dp.toPx() to 28.dp.toPx()
        if (handles) for (left in listOf(from - wide, to))
            drawRoundRect(if (chosen) knob else cut, Offset(if (near) left.coerceIn(0f, size.width - wide) else left, top + (high - tall) / 2), Size(wide, tall), CornerRadius(wide / 2))
    }
}

/** A finger on an end of a mark, on another mark, or on what may be one. False if it is elsewhere. */
private suspend fun AwaitPointerEventScope.mark(k: Marking, down: PointerInputChange, view: Span, grips: Boolean): Boolean {
    val long = view.to - view.from
    fun time(x: Float) = view.from + (x / size.width).coerceIn(0f, 1f) * long
    fun x(at: Double) = ((at - view.from) / long).toFloat() * size.width
    fun far(at: Double) = if (at in view.from..view.to) abs(down.position.x - x(at)) else Float.MAX_VALUE
    // The ends of the chosen mark go first. A finger needs some room.
    val ends = k.marks.all.flatMapIndexed { i, s -> listOf(Triple(i, true, far(s.start)), Triple(i, false, far(s.end))) }
    val held = ends.filter { grips && it.third <= 22.dp.toPx() }.minWithOrNull(compareBy({ it.first != k.marks.chosen }, { it.third }))
    if (held != null) {
        val (i, first) = held
        // Taken beside the end, it does not jump under the finger.
        val off = down.position.x - x(if (first) k.marks.all[i].start else k.marks.all[i].end)
        horizontalDrag(down.id) { it.consume(); k.drag(i, first, time(it.position.x - off)) }
        k.drop(i, first, 6.dp.toPx() / size.width * long)
        return true
    }
    val at = time(down.position.x)
    val more = 6.dp.toPx() / size.width * long
    val mark = k.marks.all.indexOfFirst { at in it.start - more..it.end + more }
    if (mark >= 0 && mark != k.marks.chosen) { k.choose(mark); return true }
    val offer = k.offers.firstOrNull { at in it.start - more..it.end + more } ?: return false
    k.take(offer)
    return true
}

private val CLOSE = 88.dp
private val FUNNEL = 14.dp

/** The surroundings of the chosen ad, as wide as the whole episode below. */
@Composable
private fun CloseUp(k: Marking, view: Span, cover: Cover, at: Double, duration: Double, drag: (Double?) -> Unit, seek: (Double) -> Unit) {
    val (paint, knob, faint) = Triple(paint(cover), colors.text, colors.text2)
    val cut = colors.cut
    val writer = rememberTextMeasurer()
    val dashes = remember { PathEffect.dashPathEffect(floatArrayOf(10f, 8f)) }
    val shown by rememberUpdatedState(view)
    BoxWithConstraints(Modifier.fillMaxWidth()) {
        val picture = picture(k.near, maxWidth, CLOSE)
        val tones = k.tones?.takeIf { model.prefs.spectrum }
        val ends = remember { spectrumEnds() }
        val times = remember(view, maxWidth) { closeTimes(view, 64.0 * (view.to - view.from) / maxWidth.value) }
        Canvas(Modifier.fillMaxWidth().padding(top = 4.dp).height(CLOSE + TIMES + FUNNEL).semantics { contentDescription = "The ad and what is beside it" }
            .pointerInput(k, duration) {
                awaitEachGesture {
                    val down = awaitFirstDown()
                    down.consume()
                    val v = shown
                    if (mark(k, down, v, true)) return@awaitEachGesture
                    fun time(x: Float) = v.from + (x / size.width).coerceIn(0f, 1f) * (v.to - v.from)
                    var to = time(down.position.x)
                    drag(to)
                    val lifted = horizontalDrag(down.id) { it.consume(); to = time(it.position.x); drag(to) }
                    if (lifted) seek(to)
                    drag(null)
                }
            }) {
            val high = CLOSE.toPx()
            fun x(t: Double) = ((t - view.from) / (view.to - view.from)).toFloat() * size.width
            val here = x(at)
            // The ends of an ad are easier to find in colour, heard or not.
            if (tones != null) tones(tones, 0f, 0f, high)
            else if (picture != null) sound(picture, here.coerceIn(0f, size.width), 0f, paint)
            else drawRect(paint.rest, Offset(0f, high / 2 - 1.dp.toPx()), Size(size.width, 2.dp.toPx()))
            clipRect { ads(k, 0f, high, cut, knob, dashes, true, true, tones != null, ::x) }
            if (at in view.from..view.to) drawRoundRect(knob, Offset((here - 1.25.dp.toPx()).coerceIn(0f, size.width - 2.5.dp.toPx()), 0f), Size(2.5.dp.toPx(), high), CornerRadius(1.dp.toPx()))
            if (tones != null) for ((n, text) in ends.withIndex()) {
                val made = writer.measure(text, TextStyle(Color.White, 10.dp.toSp()), softWrap = false, maxLines = 1)
                val pad = 3.dp.toPx()
                val box = Size(made.size.width + 2 * pad, made.size.height.toFloat())
                val corner = Offset(size.width - box.width, if (n == 0) 0f else high - box.height)
                drawRect(Color.Black.copy(alpha = .55f), corner, box)
                drawText(made, topLeft = corner + Offset(pad, 0f))
            }
            for (t in times) {
                val made = writer.measure(clock(t), TextStyle(faint, 11.dp.toSp()), softWrap = false, maxLines = 1)
                drawText(made, topLeft = Offset((x(t) - made.size.width / 2f).coerceIn(0f, size.width - made.size.width), high + (TIMES.toPx() - made.size.height) / 2))
            }
            // Down to its place in the whole episode.
            val (left, right) = framing(view, duration)
            drawPath(Path().apply {
                moveTo(0f, size.height - FUNNEL.toPx()); lineTo(size.width, size.height - FUNNEL.toPx())
                lineTo(right, size.height); lineTo(left, size.height); close()
            }, knob.copy(alpha = .12f))
        }
    }
}

fun Passage.start() = words.firstOrNull()?.start ?: 0.0
/** The words being said, as an index. */
private fun Passage.spoken(at: Double) = words.indexOfLast { it.start <= at + .05 }
private fun List<Passage>.said(at: Double): String? = lastOrNull { it.start() <= at + .05 }?.let { it.words.getOrNull(it.spoken(at))?.text }

@Composable
fun PassageText(p: Passage, at: Double?, open: () -> Unit) {
    val spoken = at?.let(p::spoken)
    val mark = SpanStyle(color = colors.accentText, fontWeight = FontWeight.SemiBold)
    val text = remember(p, spoken, mark) {
        buildAnnotatedString {
            p.words.forEachIndexed { i, w ->
                if (i > 0) append(' ')
                if (i == spoken) withStyle(mark) { append(w.text) } else append(w.text)
            }
        }
    }
    Row(Modifier.fillMaxWidth().clip(RoundedCornerShape(8.dp)).background(if (at != null) colors.accent.copy(alpha = .1f) else Color.Transparent)
        .clickable(onClickLabel = "Play from here", onClick = open).padding(horizontal = 8.dp, vertical = 8.dp), Arrangement.spacedBy(12.dp)) {
        Text(clock(p.start()), color = colors.text3, fontSize = 12.sp, lineHeight = 24.sp)
        Text(text, color = if (at != null) colors.text else colors.text2, lineHeight = 24.sp)
    }
}

/** The transcript follows the voice until the listener scrolls. */
@Composable
private fun ReadAlong(all: List<Passage>, at: Double, seek: (Double) -> Unit) {
    val current = all.indexOfLast { it.start() <= at + .05 }
    val list = rememberLazyListState(current.coerceAtLeast(0))
    var follow by rememberSaveable { mutableStateOf(true) }
    val dragged by list.interactionSource.collectIsDraggedAsState()
    LaunchedEffect(dragged) { if (dragged) follow = false }
    LaunchedEffect(current, follow) {
        if (follow && current >= 0) list.animateScrollToItem(current, -list.layoutInfo.viewportSize.height / 4)
    }
    Box(Modifier.fillMaxSize()) {
        LazyColumn(Modifier.fillMaxSize(), list) {
            itemsIndexed(all) { i, p -> PassageText(p, at.takeIf { i == current }) { follow = true; seek(p.start()) } }
        }
        if (!follow) Main("Follow the voice", Modifier.align(Alignment.BottomCenter).padding(8.dp)) { follow = true }
    }
}

@Composable
private fun Skip(icon: ImageVector, number: String, name: String, size: Dp = 40.dp, onClick: () -> Unit) =
    Box(Modifier.size(size + 14.dp).clip(CircleShape).clickable(onClick = onClick).semantics { contentDescription = name }, Alignment.Center) {
        Icon(icon, null, Modifier.size(size), tint = colors.text)
        Text(number, color = colors.text, fontSize = if (size < 40.dp) 10.sp else 11.sp, fontWeight = FontWeight.Bold)
    }
