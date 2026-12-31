package app.subcast.ui

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.LocalContentColor
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Text
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import app.subcast.Art
import app.subcast.Cover
import app.subcast.Model
import app.subcast.Screen
import app.subcast.core.Chapter
import app.subcast.core.Episode
import app.subcast.core.EpisodeKey
import app.subcast.core.EpisodeState
import app.subcast.core.ListSort
import app.subcast.core.Listed
import app.subcast.core.Redo
import app.subcast.core.SubCastException
import app.subcast.download
import app.subcast.fetch
import app.subcast.isFile
import app.subcast.moved
import app.subcast.text

val LocalModel = staticCompositionLocalOf<Model> { error("no model") }
val model: Model @Composable get() = LocalModel.current

/** What a screen asked the server for. */
class Loaded<T>(val value: T?, val problem: String?, val again: () -> Unit)

/** Loads when the screen opens, when `keys` change and on "Try again". Old content stays until the new is there. */
@Composable
fun <T> load(vararg keys: Any?, what: suspend () -> T): Loaded<T> {
    var tries by remember { mutableStateOf(0) }
    var value by remember { mutableStateOf<T?>(null) }
    var problem by remember { mutableStateOf<String?>(null) }
    LaunchedEffect(*keys, tries) {
        problem = null
        try { value = what() } catch (e: SubCastException) { problem = e.text() }
    }
    return Loaded(value, problem) { tries++ }
}

@Composable
fun Waiting(modifier: Modifier = Modifier) =
    Box(modifier.fillMaxWidth().padding(48.dp), Alignment.Center) { CircularProgressIndicator(color = colors.accentText) }

@Composable
fun Problem(text: String, action: String = "Try again", again: (() -> Unit)? = null) = Column(
    Modifier.fillMaxWidth().padding(32.dp), Arrangement.spacedBy(16.dp), Alignment.CenterHorizontally,
) {
    Text(text, color = colors.text2, textAlign = TextAlign.Center)
    if (again != null) Quiet(action, onClick = again)
}

@Composable
fun cover(cover: Cover): Art.Picture? {
    val m = model
    return produceState(m.art.ready(cover), cover) { value = m.art.load(cover) }.value
}

/** The picture of a chapter, or null while there is none. */
@Composable
fun chapterPicture(key: EpisodeKey, chapter: Chapter?): Art.Picture? =
    chapter?.image?.takeIf { it.isNotEmpty() }?.let { cover(Cover.OfChapter(key, it)) }

/** All of a chapter's picture, as it may have writing up to its edges. The usual cover if it has none. */
@Composable
fun ChapterPicture(key: EpisodeKey, chapter: Chapter?, podcast: String, modifier: Modifier, corner: Dp) {
    val own = chapterPicture(key, chapter)
    if (own == null) Picture(Cover.OfEpisode(key), podcast, modifier, corner)
    else Box(modifier.clip(RoundedCornerShape(corner)).background(colors.raised)) { Image(own.image, null, Modifier.fillMaxSize(), contentScale = ContentScale.Fit) }
}

@Composable
fun Picture(cover: Cover, name: String, modifier: Modifier = Modifier, corner: Dp = 8.dp) {
    val picture = cover(cover)
    Box(modifier.clip(RoundedCornerShape(corner)).background(colors.raised), Alignment.Center) {
        if (picture != null) Image(picture.image, null, Modifier.fillMaxSize(), contentScale = ContentScale.Crop)
        else Text(name.take(1).uppercase(), color = colors.text2, fontSize = 20.sp, fontWeight = FontWeight.SemiBold)
    }
}

@Composable
fun Title(text: String, modifier: Modifier = Modifier) =
    Text(text, modifier.semantics { heading() }, fontSize = 24.sp, fontWeight = FontWeight.Bold, maxLines = 1, overflow = TextOverflow.Ellipsis)

@Composable
fun Heading(text: String, modifier: Modifier = Modifier) =
    Text(text, modifier.semantics { heading() }, fontSize = 17.sp, fontWeight = FontWeight.SemiBold)

/** The line at the top: back, title and buttons. */
@Composable
fun Top(title: String, back: Boolean = true, buttons: @Composable RowScope.() -> Unit = {}) {
    val m = model
    Row(Modifier.fillMaxWidth().heightIn(56.dp).padding(start = if (back) 4.dp else 16.dp, end = 4.dp), verticalAlignment = Alignment.CenterVertically) {
        if (back) Press(Icons.Back, "Back") { m.back() }
        Title(title, Modifier.weight(1f))
        buttons()
    }
}

@Composable
fun Press(icon: ImageVector, name: String, modifier: Modifier = Modifier, tint: Color = colors.text, enabled: Boolean = true, onClick: () -> Unit) =
    IconButton(onClick, modifier.size(48.dp), enabled) { Icon(icon, name, tint = if (enabled) tint else colors.text3) }

@Composable
fun Main(text: String, modifier: Modifier = Modifier, icon: ImageVector? = null, enabled: Boolean = true, danger: Boolean = false, onClick: () -> Unit) =
    Button(
        onClick, modifier.heightIn(48.dp), enabled,
        colors = if (danger) ButtonDefaults.buttonColors(colors.danger, Color.White) else ButtonDefaults.buttonColors(colors.accent, colors.onAccent),
    ) { Inside(text, icon) }

@Composable
fun Quiet(text: String, modifier: Modifier = Modifier, icon: ImageVector? = null, enabled: Boolean = true, tint: Color? = null, onClick: () -> Unit) =
    OutlinedButton(
        onClick, modifier.heightIn(48.dp), enabled,
        colors = ButtonDefaults.outlinedButtonColors(contentColor = colors.text), border = BorderStroke(1.dp, colors.line),
        contentPadding = PaddingValues(horizontal = 16.dp),
    ) { Inside(text, icon, tint) }

@Composable
private fun Inside(text: String, icon: ImageVector?, tint: Color? = null) {
    if (icon != null) { Icon(icon, null, Modifier.size(20.dp), tint = tint ?: LocalContentColor.current); Spacer(Modifier.width(8.dp)) }
    Text(text, fontWeight = FontWeight.SemiBold, maxLines = 1, overflow = TextOverflow.Ellipsis)
}

/** One of several choices. */
@Composable
fun Chip(text: String, on: Boolean, dot: Color? = null, onClick: () -> Unit) = Row(
    Modifier.heightIn(36.dp).clip(CircleShape)
        .background(if (on) colors.text else Color.Transparent)
        .border(1.dp, if (on) colors.text else colors.line, CircleShape)
        .clickable(role = Role.Tab, onClick = onClick).semantics { selected = on }
        .padding(horizontal = 14.dp, vertical = 8.dp),
    Arrangement.spacedBy(8.dp, Alignment.CenterHorizontally), Alignment.CenterVertically,
) {
    if (dot != null) Box(Modifier.size(14.dp).clip(CircleShape).background(dot))
    Text(text, color = if (on) colors.bg else colors.text2, fontSize = 14.sp, fontWeight = FontWeight.Medium)
}

/** A row that leads somewhere. */
@Composable
fun Way(icon: ImageVector, tint: Color, title: String, about: String? = null, count: Int? = null, onClick: () -> Unit) = Row(
    Modifier.fillMaxWidth().clickable(onClick = onClick).heightIn(64.dp).padding(horizontal = 16.dp, vertical = 10.dp),
    Arrangement.spacedBy(16.dp), Alignment.CenterVertically,
) {
    Icon(icon, null, tint = tint)
    Column(Modifier.weight(1f)) {
        Text(title, fontWeight = FontWeight.Medium)
        if (about != null) Text(about, color = colors.text2, fontSize = 13.sp)
    }
    if (count != null) Text("$count", color = colors.text2)
    Icon(Icons.Right, null, Modifier.size(18.dp), tint = colors.text3)
}

/** A smaller button for the line under a title. */
@Composable
fun Tool(icon: ImageVector, name: String, tint: Color = colors.text2, onClick: () -> Unit) =
    Box(Modifier.size(40.dp).clip(CircleShape).clickable(role = Role.Button, onClickLabel = name, onClick = onClick), Alignment.Center) {
        Icon(icon, name, Modifier.size(21.dp), tint = tint)
    }

@Composable
fun StarTool(e: Listed) {
    val m = model
    val on = m.lists.starred.any { it.key == e.key }
    Tool(if (on) Icons.StarFull else Icons.Star, if (on) "Remove the star from ${e.title}" else "Star ${e.title}", colors.star) { m.star(listOf(e), !on) }
}

/** Beside every episode. The picture tells whether it goes into the archive or comes out. */
@Composable
fun ArchiveTool(e: Listed) {
    val m = model
    if (e.key.isFile) return
    val away = e.key in m.lists.archived
    Tool(if (away) Icons.Unarchive else Icons.Archive, if (away) "Take ${e.title} out of the archive" else "Archive ${e.title}", if (away) colors.accentText else colors.text2) { m.putAway(e, !away) }
}

/** Everything that can be done with an episode. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun EpisodeMenu(e: Listed, episode: Episode? = null, picks: EpisodePicks? = null, close: () -> Unit) {
    val m = model
    val own = e.key.isFile
    val ready = !own && (episode == null || episode.state is EpisodeState.Ready)
    val busy = episode?.state is EpisodeState.Queued || episode?.state is EpisodeState.Processing
    // What only a server can do.
    val cuts = ready && m.served
    val file = m.lists.downloads.any { it.key == e.key }
    val playing = m.player.now?.key == e.key
    val play = player(e)
    val open = LocalPlaylist.current
    var adding by remember { mutableStateOf(false) }
    if (adding) return AddToPlaylist(listOf(e), close)
    var redoing by remember { mutableStateOf(false) }
    if (redoing) return RedoSheet(e, close)
    ModalBottomSheet(close, sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true), containerColor = colors.surface) {
        Column(Modifier.verticalScroll(rememberScrollState()).padding(bottom = 24.dp)) {
            Heading(e.title.ifEmpty { "Untitled episode" }, Modifier.padding(horizontal = 16.dp, vertical = 8.dp))
            @Composable fun item(icon: ImageVector, text: String, tint: Color = colors.text, what: () -> Unit) = Row(
                Modifier.fillMaxWidth().clickable { close(); what() }.heightIn(50.dp).padding(horizontal = 16.dp),
                Arrangement.spacedBy(16.dp), Alignment.CenterVertically,
            ) { Icon(icon, null, tint = tint); Text(text, color = if (tint == colors.dangerText) tint else colors.text) }
            val early = !file && episode != null && m.playsEarly(episode)
            if (!playing && (file || ready || early)) item(Icons.Play, if (early) "Play now" else "Play", colors.accentText) { play() }
            if (!playing) {
                item(Icons.Next, "Play next") { m.queue(e, true) }
                item(Icons.Last, "Play last") { m.queue(e, false) }
            }
            Row(Modifier.fillMaxWidth().clickable { adding = true }.heightIn(50.dp).padding(horizontal = 16.dp), Arrangement.spacedBy(16.dp), Alignment.CenterVertically) {
                Icon(Icons.Playlist, null, tint = colors.place.playlists); Text("Add to playlist")
            }
            if (open != null) {
                if (open.playlist.sort == ListSort.BY_HAND) {
                    open.keys.moved(e.key, -1)?.let { item(Icons.Up, "Move up") { m.orderPlaylist(open.playlist.id, it) } }
                    open.keys.moved(e.key, 1)?.let { item(Icons.Down, "Move down") { m.orderPlaylist(open.playlist.id, it) } }
                }
                item(Icons.Close, "Take out of ${open.playlist.name}") { m.putIn(open.playlist, listOf(e), false) }
            }
            if (m.lists.starred.any { it.key == e.key }) item(Icons.StarFull, "Remove star", colors.star) { m.star(listOf(e), false) }
            else item(Icons.Star, "Star", colors.star) { m.star(listOf(e), true) }
            if (m.lists.listened[e.key]?.finished == true) item(Icons.Progress, "Mark as not played") { m.setPlayed(e, false) }
            else item(Icons.Check, "Mark as played") { m.setPlayed(e, true) }
            if (e.key in m.lists.archived) item(Icons.Unarchive, "Take out of the archive") { m.putAway(e, false) }
            else item(Icons.Archive, "Archive") { m.putAway(e, true) }
            if (!file && !own && e.key !in m.downloading && e.key !in m.expected) item(Icons.Download, "Download to this phone") { m.fetch(e, ready, busy) }
            if (episode != null && !ready && !busy) item(Icons.Scissors, "Remove ads on the server", colors.cut) { m.process(episode) }
            if (cuts && !busy) item(Icons.Volume, "Even out loudness", colors.cut) { m.evenOut(e.key) }
            // Only the player knows a place that was just heard.
            if (cuts && playing) item(Icons.Scissors, "Mark a missed ad", colors.cut) { m.open(Screen.Missed(e, m.player.position)) }
            if (cuts && !busy) Row(Modifier.fillMaxWidth().clickable { redoing = true }.heightIn(50.dp).padding(horizontal = 16.dp), Arrangement.spacedBy(16.dp), Alignment.CenterVertically) {
                Icon(Icons.Sync, null, tint = colors.cut); Text("Redo the cuts")
            }
            if (!own) item(Icons.Link, "Share link") { m.shareLink(e.key) }
            if (picks != null) item(Icons.Select, "Select several") { picks.toggle(e.key, Pick(e, ready)) }
            if (file) item(Icons.Trash, "Delete from this phone", colors.dangerText) { m.delete(listOf(e.key), fromServer = false) }
            if (cuts) item(Icons.TrashServer, "Delete from the server", colors.dangerText) { m.delete(listOf(e.key), fromServer = true) }
        }
    }
}

/** The ways to go over an episode again, from the quickest to the most thorough. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun RedoSheet(e: Listed, close: () -> Unit) = ModalBottomSheet(close, sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true), containerColor = colors.surface) {
    val m = model
    Column(Modifier.verticalScroll(rememberScrollState()).padding(bottom = 24.dp)) {
        Heading("Redo the cuts", Modifier.padding(horizontal = 16.dp, vertical = 8.dp))
        @Composable fun way(name: String, about: String, go: () -> Unit) = Column(Modifier.fillMaxWidth().clickable { close(); go() }.padding(16.dp, 10.dp)) {
            Text(name)
            Text(about, color = colors.text2, fontSize = 13.sp)
        }
        way("Even out loudness", "For quiet or uneven sound. Cuts it again, with the ads that are known") { m.evenOut(e.key) }
        for (how in Redo.entries) {
            val (name, about) = when (how) {
                Redo.RECUT -> "Cut again" to "Uses the ads that are known, and your decisions"
                Redo.DETECT -> "Look for ads again" to "Keeps the transcript that is there"
                Redo.AGAIN -> "Start over" to "New transcript, new search for ads"
                Redo.FRESH -> "Start over without its memory" to "Ignores what it learned from earlier ads"
            }
            way(name, about) { m.redo(e.key, how) }
        }
    }
}
