package app.subcast.ui

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.background
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.Text
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import app.subcast.Cover
import app.subcast.Linked
import app.subcast.Screen
import app.subcast.core.EpisodeKey
import app.subcast.core.Listed
import app.subcast.core.Video
import app.subcast.core.VideoKind

/** What a pasted YouTube link leads to, in Discover. */
@Composable
fun VideoCard(link: String) = Column(
    Modifier.fillMaxWidth().padding(16.dp).clip(RoundedCornerShape(12.dp)).background(colors.raised).padding(16.dp),
    Arrangement.spacedBy(12.dp),
) {
    val m = model
    val l = m.linked(link)
    val v = l.video
    Before(l)
    if (v != null) {
        if (v.kind == VideoKind.VIDEO) Picture(Cover.OfShow(v.artworkUrl), v.title, Modifier.fillMaxWidth().aspectRatio(16f / 9))
        About(v, small = false)
        Trouble(l)
        val saved = l.saved
        when {
            v.kind != VideoKind.VIDEO -> Follow(l, v)
            saved != null -> Done("Saved", "Open episode") { m.open(m.screenOf(saved, v)) }
            else -> Main(if (l.busy) "Saving…" else "Save as episode", Modifier.fillMaxWidth(), Icons.Add, enabled = !l.busy) { l.save(false) }
        }
        Text(noteOn(v), color = colors.text3, fontSize = 13.sp)
    }
}

/** The same where the link may still be being typed, so the server is only asked on a tap. */
@Composable
fun LookUp(link: String) {
    var look by rememberSaveable(link) { mutableStateOf(false) }
    if (look) VideoCard(link) else Main("Look at this YouTube link", Modifier.fillMaxWidth().padding(16.dp)) { look = true }
}

/** The same for a link that another app shares. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun ShareSheet(link: String, close: () -> Unit) = ModalBottomSheet(close, sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true), containerColor = colors.surface) {
    val m = model
    val l = m.linked(link)
    val v = l.video
    Column(Modifier.verticalScroll(rememberScrollState()).padding(16.dp, 0.dp, 16.dp, 24.dp), Arrangement.spacedBy(14.dp)) {
        Heading("Save in SubCast")
        Before(l)
        if (v != null) {
            Row(Modifier.fillMaxWidth(), Arrangement.spacedBy(14.dp), Alignment.CenterVertically) {
                val video = v.kind == VideoKind.VIDEO
                Picture(Cover.OfShow(v.artworkUrl), v.title, if (video) Modifier.width(128.dp).aspectRatio(16f / 9) else Modifier.size(72.dp))
                About(v, small = true)
            }
            Trouble(l)
            val saved = l.saved
            when {
                v.kind != VideoKind.VIDEO -> Follow(l, v, close)
                saved != null -> Done("Saved", "Open episode") { close(); m.open(m.screenOf(saved, v)) }
                else -> {
                    Main(if (l.busy) "Saving…" else "Save", Modifier.fillMaxWidth(), Icons.Add, enabled = !l.busy) { l.save(false, close) }
                    Quiet("Save and play next", Modifier.fillMaxWidth(), Icons.Next, enabled = !l.busy, tint = colors.place.upNext) { l.save(true, close) }
                }
            }
            Text(noteOn(v), color = colors.text3, fontSize = 13.sp)
        }
    }
}

private fun app.subcast.Model.screenOf(key: EpisodeKey, v: Video) =
    Screen.Episode(Listed(key, v.title, feeds.orEmpty().find { it.slug == key.slug }?.name.orEmpty(), null))

private fun noteOn(v: Video) =
    if (v.kind == VideoKind.VIDEO) "Your server gets the sound and removes the ads. It goes to the podcast “Single videos”."
    else "Your server follows it like a podcast: each video becomes an episode, sound only."

/** While nothing is known of the link yet. */
@Composable
private fun Before(l: Linked) {
    if (l.video != null) return
    when {
        l.off -> {
            Text("YouTube is off on your server", fontWeight = FontWeight.SemiBold)
            Text("Your MinusPod server can save videos as episodes, but YouTube is turned off in its settings.", color = colors.text2)
            Trouble(l)
            Main(if (l.busy) "Turning on…" else "Turn on YouTube", Modifier.fillMaxWidth(), enabled = !l.busy) { l.allow() }
        }
        l.problem != null -> {
            Trouble(l)
            Quiet("Try again") { l.look() }
        }
        else -> {
            Waiting()
            Text("Your server asks YouTube. This can take a minute.", color = colors.text2)
        }
    }
}

@Composable
private fun Trouble(l: Linked) { l.problem?.let { Text(it, color = colors.dangerText) } }

@Composable
private fun About(v: Video, small: Boolean) = Column(verticalArrangement = Arrangement.spacedBy(2.dp)) {
    val kind = when (v.kind) { VideoKind.VIDEO -> "YouTube video"; VideoKind.CHANNEL -> "YouTube channel"; VideoKind.PLAYLIST -> "YouTube playlist" }
    val count = v.count?.takeIf { v.kind != VideoKind.VIDEO }?.let { if (it == 1uL) " · 1 video" else " · $it videos" }.orEmpty()
    Text(kind + count, color = colors.text3, fontSize = 13.sp)
    Text(v.title, fontSize = if (small) 16.sp else 19.sp, fontWeight = FontWeight.SemiBold, maxLines = 3, overflow = TextOverflow.Ellipsis)
    if (v.author.isNotEmpty() && v.author != v.title) Text(v.author, color = colors.text2, maxLines = 1, overflow = TextOverflow.Ellipsis)
}

@Composable
private fun Follow(l: Linked, v: Video, close: () -> Unit = {}) {
    val m = model
    val there = v.added
    if (there != null) Done("On your server", "Open podcast") { close(); m.open(Screen.Podcast(there)) }
    else Main(if (l.busy) "Adding…" else "Add as podcast", Modifier.fillMaxWidth(), Icons.Add, enabled = !l.busy) { l.follow() }
}

@Composable
private fun Done(what: String, open: String, go: () -> Unit) = Row(Modifier.fillMaxWidth(), Arrangement.spacedBy(8.dp), Alignment.CenterVertically) {
    Icon(Icons.Tick, null, Modifier.size(20.dp), tint = colors.ok)
    Text(what, Modifier.weight(1f), color = colors.ok, fontWeight = FontWeight.SemiBold)
    Quiet(open, onClick = go)
}
