package app.subcast.ui

import android.text.format.DateFormat
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TimeInput
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.material3.rememberTimePickerState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import app.subcast.Action
import app.subcast.Sleep
import app.subcast.actions
import app.subcast.clock
import app.subcast.core.Listed
import app.subcast.moved
import app.subcast.next
import app.subcast.speedName
import java.time.LocalTime
import java.util.Date

private val Action.icon: ImageVector get() = when (this) {
    Action.Speed -> Icons.Settings
    Action.Sleep -> Icons.Sleep
    Action.Star -> Icons.Star
    Action.Bookmark -> Icons.Bookmark
    Action.Played -> Icons.Check
    Action.Share -> Icons.Share
    Action.Playlist -> Icons.Playlist
    Action.Download -> Icons.Download
    Action.Archive -> Icons.Archive
    Action.Podcast -> Icons.Podcasts
    Action.Episode -> Icons.File
    Action.Missed -> Icons.Scissors
}

/** An action as it stands for this episode: its picture, its name and its colour if it is on. */
@Composable
private fun Action.state(e: Listed): Triple<ImageVector, String, Color?> {
    val m = model
    return when (this) {
        Action.Sleep -> m.sleep.let { Triple(icon, if (it != null) "Sleep timer, ${it.about()}" else title, if (it != null) colors.accentText else null) }
        Action.Star -> if (m.lists.starred.any { it.key == e.key }) Triple(Icons.StarFull, "Remove star", colors.star) else Triple(icon, title, null)
        Action.Bookmark -> Triple(icon, "Add a bookmark here", null)
        Action.Download -> if (m.lists.downloads.any { it.key == e.key }) Triple(Icons.Phone, "On this phone", colors.ok) else Triple(icon, if (e.key in m.downloading) "Downloading" else title, if (e.key in m.downloading) colors.accentText else null)
        Action.Archive -> if (e.key in m.lists.archived) Triple(Icons.Unarchive, "Take out of the archive", colors.accentText) else Triple(icon, title, null)
        Action.Speed -> Triple(icon, "Speed ${speedName(m.player.speed)}", null)
        else -> Triple(icon, title, null)
    }
}

/** A word that fits below the picture. */
private val Action.short: String get() = when (this) {
    Action.Speed -> "Speed"
    Action.Sleep -> "Sleep"
    Action.Star -> "Star"
    Action.Bookmark -> "Bookmark"
    Action.Played -> "Played"
    Action.Share -> "Share"
    Action.Playlist -> "Playlist"
    Action.Download -> "Download"
    Action.Archive -> "Archive"
    Action.Podcast -> "Podcast"
    Action.Episode -> "Episode"
    Action.Missed -> "Missed ads"
}

private val Action.ink: Color @Composable get() = when (this) {
    Action.Star -> colors.star
    Action.Bookmark, Action.Podcast -> colors.place.progress
    Action.Speed -> colors.place.podcasts
    Action.Sleep -> colors.place.new
    Action.Played -> colors.ok
    Action.Playlist -> colors.place.playlists
    Action.Download -> colors.ok
    Action.Missed -> colors.cut
    Action.Share, Action.Archive, Action.Episode -> colors.text2
}

@Composable
fun RowScope.PlayerButton(a: Action, e: Listed, act: () -> Unit) {
    val (icon, name, tint) = a.state(e)
    if (a != Action.Speed) return Do(icon, a.short, tint ?: a.ink, name, act)
    Column(Modifier.weight(1f).clip(RoundedCornerShape(12.dp)).clickable(onClick = act).semantics(mergeDescendants = true) { contentDescription = name }.heightIn(60.dp).padding(vertical = 8.dp),
        Arrangement.spacedBy(5.dp), Alignment.CenterHorizontally) {
        Box(Modifier.height(26.dp), Alignment.Center) { Text(speedName(model.player.speed), color = a.ink, fontSize = 18.sp, lineHeight = 22.sp, fontWeight = FontWeight.Bold) }
        Under(a.short)
    }
}

@Composable
private fun Line(icon: ImageVector, text: String, tint: Color = colors.text, act: () -> Unit) = Row(
    Modifier.fillMaxWidth().clickable(onClick = act).heightIn(50.dp).padding(horizontal = 16.dp), Arrangement.spacedBy(16.dp), Alignment.CenterVertically,
) { Icon(icon, null, tint = tint); Text(text) }

/** The actions that have no place on the player. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun MoreSheet(e: Listed, act: (Action) -> Unit, arrange: () -> Unit, all: () -> Unit, close: () -> Unit) =
    ModalBottomSheet(close, sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true), containerColor = colors.surface) {
        Column(Modifier.verticalScroll(rememberScrollState()).padding(bottom = 24.dp)) {
            for (a in model.actions.drop(Action.SHOWN)) {
                val (icon, name, tint) = a.state(e)
                Line(icon, name, tint ?: colors.text) { act(a) }
            }
            Line(Icons.More, "Delete, play next and more", act = all)
            HorizontalDivider(Modifier.padding(vertical = 6.dp), color = colors.line)
            Line(Icons.Order, "Rearrange these buttons", colors.accentText, arrange)
        }
    }

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun ActionsSheet(close: () -> Unit) = ModalBottomSheet(close, sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true), containerColor = colors.surface) {
    val m = model
    Column(Modifier.verticalScroll(rememberScrollState()).padding(bottom = 24.dp)) {
        Row(Modifier.padding(start = 16.dp, end = 8.dp), verticalAlignment = Alignment.CenterVertically) {
            Heading("On the player", Modifier.weight(1f))
            TextButton({ m.arrange(actions("")) }) { Text("Reset") }
        }
        m.actions.forEachIndexed { i, a ->
            if (i == Action.SHOWN) Heading("Behind More", Modifier.padding(16.dp, 14.dp, 16.dp, 6.dp))
            Row(Modifier.fillMaxWidth().padding(start = 16.dp, end = 4.dp), Arrangement.spacedBy(4.dp), Alignment.CenterVertically) {
                Icon(a.icon, null, tint = if (i < Action.SHOWN) colors.accentText else colors.text2)
                Text(a.title, Modifier.weight(1f).padding(start = 12.dp))
                Press(Icons.Up, "${a.title}: up", enabled = i > 0) { m.actions.moved(a, -1)?.let(m::arrange) }
                Press(Icons.Down, "${a.title}: down", enabled = i < m.actions.lastIndex) { m.actions.moved(a, 1)?.let(m::arrange) }
            }
        }
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun ShareSheet(e: Listed, at: Double, close: () -> Unit) = ModalBottomSheet(close, containerColor = colors.surface) {
    val m = model
    // The sound may go on while the listener decides.
    val here = remember { at }
    Column(Modifier.padding(bottom = 24.dp)) {
        Heading("Share", Modifier.padding(16.dp, 8.dp))
        Line(Icons.Link, "This episode") { close(); m.shareLink(e.key) }
        Line(Icons.Bookmark, "This episode at ${clock(here)}") { close(); m.shareLink(e.key, here) }
        Text(if (m.served) "Sends the publisher's own page, so it works for people without your server. The time is that of the version without ads." else "Sends the publisher's own page.", Modifier.padding(16.dp, 8.dp), color = colors.text2, fontSize = 13.sp)
    }
}

@Composable
private fun Sleep.about() = when (this) {
    is Sleep.After -> "${clock(left)} left"
    is Sleep.Chapter -> if (left == 1) "after this chapter" else "after $left chapters"
    is Sleep.Episode -> if (left == 1) "after this episode" else "after $left episodes"
    is Sleep.At -> "at ${DateFormat.getTimeFormat(LocalContext.current).format(Date(time))}"
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun SleepSheet(chapters: Boolean, close: () -> Unit) = ModalBottomSheet(close, sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true), containerColor = colors.surface) {
    val m = model
    val now = m.sleep
    var picking by remember { mutableStateOf(false) }
    var minutes by remember { mutableIntStateOf(m.settings.sleepMinutes) }
    fun choose(new: Sleep?) { m.sleep = new; close() }
    fun set(n: Int) { minutes = n; m.settings.sleepMinutes = n }
    Column(Modifier.verticalScroll(rememberScrollState()).padding(horizontal = 16.dp).padding(bottom = 24.dp), Arrangement.spacedBy(16.dp)) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Heading("Sleep timer", Modifier.weight(1f))
            Text(now?.about() ?: "Off", color = colors.accentText, fontWeight = FontWeight.Bold)
        }
        if (now != null) Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            if (now is Sleep.After) Main("5 min more") { choose(Sleep.After(now.left + 300)) }
            Quiet("Turn off") { choose(null) }
        }
        Group("Stop after") { for (n in listOf(5, 10, 15, 20, 30, 45, 60, 90)) Chip("$n min", false) { choose(Sleep.After(n * 60.0)) } }
        Stepper("Your own time", null, "$minutes min", if (minutes > 1) ({ set(if (minutes <= 5) minutes - 1 else minutes - 5) }) else null, if (minutes < 600) ({ set(if (minutes < 5) minutes + 1 else minutes + 5) }) else null)
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            Quiet("Start $minutes min", icon = Icons.Sleep) { choose(Sleep.After(minutes * 60.0)) }
            Quiet("At a time of day") { picking = true }
        }
        Group("Stop at the end of") {
            Chip("This episode", now == Sleep.Episode()) { choose(Sleep.Episode()) }
            for (n in 2..4) Chip("$n episodes", now == Sleep.Episode(n)) { choose(Sleep.Episode(n)) }
            if (chapters) {
                Chip("This chapter", now == Sleep.Chapter()) { choose(Sleep.Chapter()) }
                for (n in 2..4) Chip("$n chapters", now == Sleep.Chapter(n)) { choose(Sleep.Chapter(n)) }
            }
        }
        Text("Several episodes need something in Up next.", color = colors.text3, fontSize = 13.sp)
    }
    if (picking) {
        val start = remember { LocalTime.now().plusMinutes(30) }
        val time = rememberTimePickerState(start.hour, start.minute, DateFormat.is24HourFormat(LocalContext.current))
        AlertDialog({ picking = false }, { TextButton({ choose(Sleep.At(next(time.hour, time.minute))) }) { Text("Stop then") } },
            dismissButton = { TextButton({ picking = false }) { Text("Cancel") } }, title = { Text("Stop at") }, text = { TimeInput(time) })
    }
}
