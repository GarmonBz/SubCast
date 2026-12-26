package app.subcast.ui

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.horizontalDrag
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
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
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import app.subcast.Cover
import app.subcast.Listening
import app.subcast.Screen
import app.subcast.around
import app.subcast.clock
import app.subcast.core.Cut
import app.subcast.core.CutKind
import app.subcast.core.Recuts
import app.subcast.core.Said
import app.subcast.episodes
import app.subcast.id
import app.subcast.length
import kotlin.math.abs

private val CutKind.title get() = when (this) { CutKind.HELD -> "Needs review"; CutKind.REMOVED -> "Cut"; CutKind.LEFT_IN -> "Left in" }

@Composable
fun CutsScreen() = Column {
    val m = model
    val r = m.review
    LaunchedEffect(Unit) { if (r.cuts == null) r.load() }
    Top("Cut review") { Press(Icons.Sync, "Reload") { r.load() } }
    LazyColumn(Modifier.weight(1f), contentPadding = PaddingValues(bottom = 16.dp)) {
        item {
            Column(Modifier.padding(16.dp, 4.dp, 16.dp, 8.dp), Arrangement.spacedBy(10.dp)) {
                Text(when (r.kind) {
                    CutKind.HELD -> "The server was not sure about these, so it left them in the audio."
                    CutKind.REMOVED -> "The server cut these. Say so if one was no ad."
                    CutKind.LEFT_IN -> "The server took these for ads at first, but left them in."
                }, color = colors.text2)
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) { for (k in CutKind.entries) Chip(k.title, r.kind == k) { r.show(k) } }
            }
        }
        val all = r.cuts
        items(all.orEmpty(), { it.id }) { c ->
            Row(Modifier.fillMaxWidth().clickable { m.open(Screen.Review(c)) }.padding(16.dp, 10.dp), Arrangement.spacedBy(12.dp), Alignment.CenterVertically) {
                Picture(Cover.OfEpisode(c.key), c.podcast, Modifier.size(56.dp))
                Column(Modifier.weight(1f), Arrangement.spacedBy(2.dp)) {
                    Text(c.title.ifEmpty { "Untitled episode" }, fontWeight = FontWeight.Medium, maxLines = 1, overflow = TextOverflow.Ellipsis)
                    Text("${clock(c.start)} to ${clock(c.end)}, ${length(c.end - c.start)}", color = colors.cut, fontSize = 13.sp)
                    val why = listOf(c.sponsor, c.held).filter { it.isNotEmpty() }.joinToString(". ").ifEmpty { c.reason }
                    if (why.isNotEmpty()) Text(why, color = colors.text2, fontSize = 13.sp, maxLines = 2, overflow = TextOverflow.Ellipsis)
                    c.decided?.let { Text(if (it) "You said: an ad" else "You said: not an ad", color = colors.ok, fontSize = 13.sp) }
                }
            }
            HorizontalDivider(Modifier.padding(horizontal = 16.dp), color = colors.raised)
        }
        item {
            val problem = r.problem
            when {
                problem != null -> Problem(problem) { r.load(next = !r.cuts.isNullOrEmpty()) }
                all == null -> Waiting()
                all.isEmpty() -> Problem(if (r.kind == CutKind.HELD) "Nothing waits for you." else "There are none.")
                r.more -> { Waiting(); LaunchedEffect(all.size) { r.load(next = true) } }
            }
        }
    }
    r.recuts?.takeIf { it.episodes > 0uL }?.let { Apply(it) }
}

@Composable
private fun Apply(left: Recuts) = Column(Modifier.fillMaxWidth().background(colors.surface).padding(16.dp, 12.dp), Arrangement.spacedBy(8.dp)) {
    val m = model
    val ready = left.ready.toInt()
    Text(if (ready == 0) "The server has no original audio for the ${episodes(left.episodes.toInt())} you decided on, so it cannot cut them again."
        else "Your decisions for ${episodes(left.episodes.toInt())} are not in the audio yet. Download an episode again to have the new version on this phone.", color = colors.text2, fontSize = 13.sp)
    if (ready > 0) Main("Cut ${episodes(ready)} again", Modifier.fillMaxWidth(), Icons.Scissors) { m.review.apply() }
}

@Composable
fun ReviewScreen(cut: Cut) {
    val m = model
    val r = m.review
    val server = m.server ?: return
    var start by remember(cut) { mutableStateOf(cut.start) }
    var end by remember(cut) { mutableStateOf(cut.end) }
    val window = remember(cut) { around(cut.start, cut.end, cut.duration) }
    val sound = remember(cut) { if (cut.original) Listening(m, cut) { m.tell(it) } else null }
    DisposableEffect(sound) { onDispose { sound?.close() } }
    val loud = load(cut) { if (cut.original) cut to server.loudness(cut.key, window.start, window.endInclusive) else null }
    val words = load(cut.key) { cut.key to server.originalWords(cut.key) }
    val at = r.cuts.orEmpty().indexOfFirst { it.id == cut.id }
    val next = if (at >= 0) r.cuts?.getOrNull(at + 1) else null
    /** A second is the least that can be cut. */
    fun from(to: Double) { start = to.coerceIn(window.start, end - 1) }
    fun until(to: Double) { end = to.coerceIn(start + 1, window.endInclusive) }
    Column {
        Top(if (at >= 0) "${at + 1} of ${r.cuts?.size}${if (r.more) "+" else ""}" else "Review") {
            if (next != null) Quiet("Skip", Modifier.padding(end = 8.dp)) { m.stack.removeAt(m.stack.lastIndex); m.open(Screen.Review(next)) }
        }
        Column(Modifier.weight(1f).verticalScroll(rememberScrollState()).padding(16.dp, 0.dp, 16.dp, 16.dp), Arrangement.spacedBy(14.dp)) {
            Text("Is this an ad?", fontSize = 26.sp, fontWeight = FontWeight.Bold)
            Row(horizontalArrangement = Arrangement.spacedBy(12.dp), verticalAlignment = Alignment.CenterVertically) {
                Picture(Cover.OfEpisode(cut.key), cut.podcast, Modifier.size(48.dp))
                Column {
                    Text(cut.title, fontWeight = FontWeight.Medium, maxLines = 2, overflow = TextOverflow.Ellipsis)
                    Text(cut.podcast, color = colors.text2, fontSize = 13.sp, maxLines = 1, overflow = TextOverflow.Ellipsis)
                }
            }
            val facts = listOfNotNull(
                cut.held.takeIf { it.isNotEmpty() }?.let { "Held: $it" }, cut.sponsor.takeIf { it.isNotEmpty() }?.let { "Sponsor: $it" },
                cut.reason.takeIf { it.isNotEmpty() }, cut.confidence?.let { "The server is ${(it * 100).toInt().coerceIn(0, 100)}% sure." },
            )
            if (facts.isNotEmpty()) Text(facts.joinToString("\n"), color = colors.text2, fontSize = 14.sp)
            if (sound == null) Text("The server no longer has the original audio of this episode, so there is nothing to listen to and it cannot be cut again. Your decision still helps it with other episodes.", color = colors.dangerText, fontSize = 14.sp)
            else {
                Sound(sound, loud.value?.takeIf { it.first == cut }?.second, loud.problem, window, start, end, ::from, ::until)
            }
            if (!cut.settled) {
                fun value(now: Double, before: Double) = (now - before).let { if (abs(it) < .05) "0 s" else "%+.1f s".format(it) }
                Stepper("Begins", clock(start), value(start, cut.start), if (start > window.start) ({ from(start - .5) }) else null, if (start + 1 < end) ({ from(start + .5) }) else null)
                Stepper("Ends", clock(end), value(end, cut.end), if (end - 1 > start) ({ until(end - .5) }) else null, if (end < window.endInclusive) ({ until(end + .5) }) else null)
            }
            words.value?.takeIf { it.first == cut.key }?.second?.let { Words(it, window, start, end) }
        }
        Column(Modifier.fillMaxWidth().background(colors.surface).padding(16.dp, 12.dp), Arrangement.spacedBy(8.dp)) {
            if (cut.settled) Text("This podcast's settings on the server leave this kind of segment in, so there is nothing to decide.", color = colors.text2, fontSize = 14.sp)
            else Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                Quiet("Not an ad", Modifier.weight(1f), Icons.Close, !r.busy) { r.decide(cut, null) }
                Main("Yes, cut it", Modifier.weight(1f), Icons.Scissors, !r.busy) { r.decide(cut, start..end) }
            }
        }
    }
}

/** The waveform, and what can be heard of it. */
@Composable
private fun Sound(
    sound: Listening, loud: List<Float>?, problem: String?, window: ClosedFloatingPointRange<Double>, start: Double, end: Double,
    from: (Double) -> Unit, until: (Double) -> Unit,
) = Column(verticalArrangement = Arrangement.spacedBy(14.dp)) {
    Waveform(loud, window, start, end, sound.at, from, until)
    Row(Modifier.fillMaxWidth(), Arrangement.SpaceBetween) {
        Text(clock(window.start), color = colors.text3, fontSize = 13.sp)
        Text("${clock(start)} to ${clock(end)}, ${length(end - start)}", fontWeight = FontWeight.SemiBold, fontSize = 13.sp)
        Text(clock(window.endInclusive), color = colors.text3, fontSize = 13.sp)
    }
    problem?.let { Text("No waveform: $it", color = colors.text3, fontSize = 13.sp) }
    Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        if (sound.playing) Quiet(if (sound.waiting) "Loading" else "Stop", Modifier.weight(1f), Icons.Pause) { sound.pause() }
        else Quiet("Play", Modifier.weight(1f), Icons.Play) { sound.play(start, end) }
        // To hear whether the cut is in the right place.
        Quiet("Start", Modifier.weight(1f).semantics { contentDescription = "Listen to where it begins" }) { sound.play(start - 5, start + 4) }
        Quiet("End", Modifier.weight(1f).semantics { contentDescription = "Listen to where it ends" }) { sound.play(end - 4, end + 5) }
    }
}

/** To mark an ad that the server missed. */
@Composable
fun MissedScreen(missed: Screen.Missed) {
    val m = model
    val r = m.review
    val server = m.server ?: return
    val key = missed.episode.key
    val found = load(key, missed.position) { server.missed(key, missed.position) }
    Column(Modifier.imePadding()) {
        Top("Mark a missed ad")
        val cut = found.value
        if (cut == null) {
            found.problem?.let { Problem(it, again = found.again) } ?: Waiting()
            return@Column
        }
        var start by rememberSaveable { mutableStateOf(cut.start) }
        var end by rememberSaveable { mutableStateOf(cut.end) }
        val first = remember(cut) { around(cut.start, cut.end, cut.duration) }
        var earliest by rememberSaveable { mutableStateOf(first.start) }
        var latest by rememberSaveable { mutableStateOf(first.endInclusive) }
        var sponsor by rememberSaveable { mutableStateOf("") }
        val window = remember(earliest, latest) { earliest..latest }
        val last = cut.duration ?: Double.MAX_VALUE
        val sound = remember(cut) { if (cut.original) Listening(m, cut) { m.tell(it) } else null }
        DisposableEffect(sound) { onDispose { sound?.close() } }
        val loud = load(cut, window) { if (cut.original) window to server.loudness(key, window.start, window.endInclusive) else null }
        val words = load(key) { server.originalWords(key) }
        fun from(to: Double) { start = to.coerceIn(window.start, end - 1) }
        fun until(to: Double) { end = to.coerceIn(start + 1, window.endInclusive) }
        Column(Modifier.weight(1f).verticalScroll(rememberScrollState()).padding(16.dp, 0.dp, 16.dp, 16.dp), Arrangement.spacedBy(14.dp)) {
            Text(missed.episode.title, fontWeight = FontWeight.Medium, maxLines = 2, overflow = TextOverflow.Ellipsis)
            Text("Drag both ends until only the ad is marked. The first guess is where you were listening.", color = colors.text2, fontSize = 14.sp)
            if (sound == null) Text("The server no longer has the original audio, so there is nothing to listen to and it cannot be cut again. It can still learn from the ad.", color = colors.dangerText, fontSize = 14.sp)
            else Sound(sound, loud.value?.takeIf { it.first == window }?.second, loud.problem, window, start, end, ::from, ::until)
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                Quiet("Show earlier", Modifier.weight(1f), enabled = earliest > 0) { earliest = (earliest - 60).coerceAtLeast(0.0) }
                Quiet("Show later", Modifier.weight(1f), enabled = latest < last) { latest = (latest + 60).coerceAtMost(last) }
            }
            Stepper("Begins", clock(start), "", if (start > window.start) ({ from(start - .5) }) else null, if (start + 1 < end) ({ from(start + .5) }) else null)
            Stepper("Ends", clock(end), "", if (end - 1 > start) ({ until(end - .5) }) else null, if (end < window.endInclusive) ({ until(end + .5) }) else null)
            OutlinedTextField(sponsor, { sponsor = it }, Modifier.fillMaxWidth(), label = { Text("Sponsor") }, singleLine = true,
                supportingText = { Text("The server wants to know it, to find its ads next time.") })
            words.value?.let { Words(it, window, start, end) }
        }
        Column(Modifier.fillMaxWidth().background(colors.surface).padding(16.dp, 12.dp), Arrangement.spacedBy(8.dp)) {
            val long = end - start > 900
            if (long) Text("The server takes ads of up to 15 minutes.", color = colors.dangerText, fontSize = 13.sp)
            val ready = !r.busy && !long && sponsor.isNotBlank()
            Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                Quiet("Only mark it", Modifier.weight(1f), enabled = ready) { r.mark(missed, start, end, sponsor, false) }
                if (cut.original) Main("Cut it now", Modifier.weight(1f), Icons.Scissors, ready) { r.mark(missed, start, end, sponsor, true) }
            }
        }
    }
}

/** How loud it is around the cut. The ends of the cut can be dragged. */
@Composable
private fun Waveform(loud: List<Float>?, window: ClosedFloatingPointRange<Double>, start: Double, end: Double, at: Double, from: (Double) -> Unit, until: (Double) -> Unit) {
    val (bar, mark, now) = Triple(colors.text3, colors.cut, colors.text)
    val span = window.endInclusive - window.start
    val ends by rememberUpdatedState(start to end)
    val move by rememberUpdatedState(from to until)
    Canvas(
        Modifier.fillMaxWidth().height(120.dp).clip(RoundedCornerShape(8.dp)).background(colors.surface)
            .semantics { contentDescription = "Waveform, the cut is from ${clock(start)} to ${clock(end)}" }
            .pointerInput(window) {
                awaitEachGesture {
                    val down = awaitFirstDown()
                    fun time(x: Float) = window.start + (x / size.width).coerceIn(0f, 1f) * span
                    // Takes the nearer end.
                    val first = abs(time(down.position.x) - ends.first) < abs(time(down.position.x) - ends.second)
                    fun to(x: Float) = (if (first) move.first else move.second)(time(x))
                    down.consume()
                    to(down.position.x)
                    horizontalDrag(down.id) { it.consume(); to(it.position.x) }
                }
            },
    ) {
        fun x(time: Double) = ((time - window.start) / span * size.width).toFloat()
        drawRect(mark.copy(alpha = .22f), Offset(x(start), 0f), Size(x(end) - x(start), size.height))
        val all = loud.orEmpty()
        // One bar for about 4 dp, each as high as the loudest part of it.
        val count = minOf(all.size, (size.width / 4.dp.toPx()).toInt())
        for (i in 0 until count) {
            val high = all.subList(i * all.size / count, maxOf((i + 1) * all.size / count, i * all.size / count + 1)).max().coerceIn(.02f, 1f) * size.height * .85f
            val wide = size.width / count
            drawRoundRect(bar, Offset(i * wide, center.y - high / 2), Size(wide * .6f, high), CornerRadius(wide * .3f))
        }
        for (t in listOf(start, end)) {
            drawRect(mark, Offset(x(t) - 1.dp.toPx(), 0f), Size(2.dp.toPx(), size.height))
            drawRoundRect(mark, Offset(x(t) - 6.dp.toPx(), center.y - 15.dp.toPx()), Size(12.dp.toPx(), 30.dp.toPx()), CornerRadius(6.dp.toPx()))
        }
        if (at in window) drawRect(now, Offset(x(at) - 1.dp.toPx(), 0f), Size(2.dp.toPx(), size.height))
    }
}

/** What is said there. What would be cut stands out. */
@Composable
private fun Words(all: List<Said>, window: ClosedFloatingPointRange<Double>, start: Double, end: Double) {
    val here = remember(all, window) { all.filter { it.end > window.start && it.start < window.endInclusive } }
    if (here.isEmpty()) return
    val (inside, outside) = SpanStyle(color = colors.text) to SpanStyle(color = colors.text3)
    Text(buildAnnotatedString {
        for (s in here) withStyle(if ((s.start + s.end) / 2 in start..end) inside else outside) { append(s.text); append(' ') }
    }, Modifier.fillMaxWidth().clip(RoundedCornerShape(12.dp)).background(colors.surface).padding(14.dp), lineHeight = 24.sp)
}
