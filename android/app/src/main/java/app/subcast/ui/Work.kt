package app.subcast.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Checkbox
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import app.subcast.clock
import app.subcast.core.Details
import app.subcast.core.EpisodeKey
import app.subcast.core.Fact
import app.subcast.core.Passage
import app.subcast.core.RunLog
import app.subcast.core.Server
import app.subcast.megabytes

// What the server did with an episode, and how it follows a podcast.

/** Lines with their name on the left. What is wrong stands out. */
@Composable
fun ServerFacts(all: List<Fact>) = Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
    for (f in all) Row(horizontalArrangement = Arrangement.spacedBy(12.dp)) {
        Text(f.name, Modifier.weight(1f), color = colors.text3, fontSize = 13.sp)
        Text(f.text, Modifier.weight(2.2f), color = if (f.warns) colors.cut else colors.text2, fontSize = 13.sp)
    }
}

/** The number of a run, which another one can have too, and its id if the server gives one. */
data class RunId(val number: UInt, val id: ULong?)

/** What is unfolded on the page of an episode. */
class Work(private val server: Server, private val key: EpisodeKey) {
    var open by mutableStateOf(false)
    /** The run whose log is wanted. */
    var run by mutableStateOf<RunId?>(null)
    var problemsOnly by mutableStateOf(false)
    var original by mutableStateOf(false)

    @Composable
    fun log(): Loaded<Pair<RunId, RunLog>?> = load(key, run) { run?.let { it to server.runLog(key, it.number, it.id) } }

    @Composable
    fun words(): Loaded<List<Passage>?> = load(key, original) { if (original) server.originalPassages(key) else null }
}

@Composable
fun rememberWork(server: Server, key: EpisodeKey) = remember(server, key) { Work(server, key) }

/** A line of words that unfolds or folds something. */
@Composable
private fun Fold(text: String, what: () -> Unit) =
    Text(text, Modifier.clickable(role = Role.Button, onClick = what).heightIn(48.dp).padding(16.dp, 12.dp), color = colors.accentText)

fun LazyListScope.work(w: Work, d: Details, log: Loaded<Pair<RunId, RunLog>?>) {
    if (d.server.isNotEmpty()) item { Section("On the server") { ServerFacts(d.server) } }
    if (d.found.isEmpty() && d.runs.isEmpty()) return
    item { Fold(if (w.open) "Hide ads and processing history" else "Show ads and processing history") { w.open = !w.open } }
    if (!w.open) return
    if (d.found.isNotEmpty()) item {
        Section("What it took for ads") {
            Text("Times are those of the original, with its ads.", color = colors.text3, fontSize = 13.sp)
            for (a in d.found) Column(Modifier.padding(top = 10.dp), Arrangement.spacedBy(2.dp)) {
                Row(horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                    Text("${clock(a.start)} to ${clock(a.end)}", Modifier.weight(1f), fontSize = 14.sp)
                    Text(a.fate, color = if (a.cut) colors.cut else colors.text2, fontSize = 14.sp, fontWeight = FontWeight.Medium)
                }
                if (a.text.isNotEmpty()) Text(a.text, color = colors.text2, fontSize = 13.sp)
            }
        }
    }
    if (d.runs.isNotEmpty()) item { Heading("Processing history", Modifier.padding(16.dp, 10.dp, 16.dp, 0.dp)) }
    for (r in d.runs) {
        val id = RunId(r.number, r.id)
        item {
            Column(Modifier.padding(16.dp, 10.dp, 16.dp, 0.dp), Arrangement.spacedBy(8.dp)) {
                Text(r.title, color = if (r.failed) colors.dangerText else colors.text, fontSize = 15.sp, fontWeight = FontWeight.Medium)
                ServerFacts(r.facts)
            }
            if (r.hasLog) Fold(if (w.run == id) "Hide log" else "Show log") { w.run = if (w.run == id) null else id }
        }
        if (w.run == id) lines(w, log)
    }
}

private fun LazyListScope.lines(w: Work, log: Loaded<Pair<RunId, RunLog>?>) {
    // Until the new one is here, there may still be that of another run.
    val got = log.value?.takeIf { it.first == w.run }?.second
    if (got == null) return item { log.problem?.let { Problem(it, again = log.again) } ?: Waiting() }
    item {
        Row(Modifier.fillMaxWidth().clickable(role = Role.Checkbox) { w.problemsOnly = !w.problemsOnly }.padding(horizontal = 16.dp).heightIn(48.dp), Arrangement.spacedBy(12.dp), Alignment.CenterVertically) {
            Checkbox(w.problemsOnly, null)
            Text("Only warnings and errors", fontSize = 14.sp)
        }
    }
    val shown = got.lines.filter { !w.problemsOnly || it.problem }
    if (got.truncated) item { Text("The server left out a part of this log.", Modifier.padding(16.dp, 4.dp), color = colors.text3, fontSize = 13.sp) }
    if (shown.isEmpty()) item { Text("No lines to show.", Modifier.padding(16.dp, 4.dp), color = colors.text2, fontSize = 13.sp) }
    items(shown) { l ->
        Column(Modifier.padding(16.dp, 4.dp)) {
            Text(l.time, color = colors.text3, fontSize = 11.sp)
            Text(l.text, color = if (l.problem) colors.cut else colors.text2, fontSize = 13.sp)
        }
    }
}

/** The words from before the cuts, for the end of an episode's page. */
fun LazyListScope.originalWords(w: Work, words: Loaded<List<Passage>?>) {
    item { Fold(if (w.original) "Hide original transcript" else "Show original transcript") { w.original = !w.original } }
    if (!w.original) return
    val all = words.value ?: return item { words.problem?.let { Problem(it, again = words.again) } ?: Waiting() }
    items(all) { p ->
        Row(Modifier.padding(16.dp, 6.dp), Arrangement.spacedBy(12.dp)) {
            Text(clock(p.words.firstOrNull()?.start ?: 0.0), color = colors.text3, fontSize = 13.sp)
            Text(p.words.joinToString(" ") { it.text }, Modifier.weight(1f), color = colors.text2, lineHeight = 22.sp)
        }
    }
}

/** How many ads began in each part of an episode. */
@Composable
fun AdPlaces(all: List<UInt>) {
    val most = all.maxOrNull()?.takeIf { it > 0u } ?: return
    Column(Modifier.padding(top = 16.dp).semantics(mergeDescendants = true) {
        val top = all.indexOf(most)
        contentDescription = "Most ads start at ${top * 100 / all.size}% of the episode: $most"
    }) {
        Heading("Where its ads start")
        Text(if (most == 1u) "At most 1 ad in one part" else "At most $most ads in one part", Modifier.padding(bottom = 10.dp), color = colors.text3, fontSize = 13.sp)
        Row(Modifier.fillMaxWidth().height(80.dp), Arrangement.spacedBy(2.dp), Alignment.Bottom) {
            for (n in all) Box(Modifier.weight(1f).fillMaxHeight(if (n == 0u) .001f else (n.toFloat() / most.toFloat()).coerceAtLeast(.03f)).clip(RoundedCornerShape(3.dp, 3.dp)).background(colors.accent))
        }
        Row(Modifier.fillMaxWidth().padding(top = 6.dp), Arrangement.SpaceBetween) {
            for (name in listOf("Start", "Middle", "End")) Text(name, color = colors.text3, fontSize = 12.sp)
        }
    }
}

/** The line at the top of the main screen when there is a newer SubCast. */
@Composable
fun UpdateBar() {
    val u = model.updater
    val new = u.new ?: return
    val progress = u.progress
    Column(Modifier.fillMaxWidth().padding(12.dp, 8.dp).clip(RoundedCornerShape(12.dp)).background(colors.raised).padding(14.dp, 10.dp), Arrangement.spacedBy(8.dp)) {
        Row(horizontalArrangement = Arrangement.spacedBy(12.dp), verticalAlignment = Alignment.CenterVertically) {
            Column(Modifier.weight(1f)) {
                Text("SubCast ${new.name()} is here", fontWeight = FontWeight.SemiBold)
                Text(when { progress == null -> megabytes(new.bytes().toLong()); progress < 1f -> "Downloading"; else -> "Android installs it. Open SubCast again afterwards." }, color = colors.text2, fontSize = 13.sp)
            }
            if (progress == null) Main("Update") { u.install() }
        }
        if (progress != null && progress < 1f) LinearProgressIndicator({ progress }, Modifier.fillMaxWidth(), color = colors.accent, trackColor = colors.line)
    }
}
