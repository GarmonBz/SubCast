package app.subcast.ui

import android.Manifest
import android.os.Build
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Switch
import androidx.compose.material3.SwitchDefaults
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.core.app.NotificationManagerCompat
import app.subcast.Auto
import app.subcast.Cover
import app.subcast.Show
import app.subcast.speedName
import kotlin.math.roundToInt

/** Asks Android to let notifications through, if it does not yet. */
@Composable
fun askToNotify(): () -> Unit {
    val m = model
    val context = LocalContext.current
    fun refused() = m.tell("Android blocks SubCast's notifications. You can allow them in the phone's settings.")
    val ask = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) { if (!it) refused() }
    return {
        if (!NotificationManagerCompat.from(context).areNotificationsEnabled()) {
            if (Build.VERSION.SDK_INT >= 33) ask.launch(Manifest.permission.POST_NOTIFICATIONS) else refused()
        }
    }
}

/** A value that goes up and down. */
@Composable
fun Stepper(title: String, about: String?, value: String, less: (() -> Unit)?, more: (() -> Unit)?) =
    Row(verticalAlignment = Alignment.CenterVertically) {
        Column(Modifier.weight(1f)) {
            Text(title, fontWeight = FontWeight.Medium)
            if (about != null) Text(about, color = colors.text2, fontSize = 13.sp)
        }
        Press(Icons.Less, "$title: less", enabled = less != null) { less?.invoke() }
        Text(value, Modifier.widthIn(48.dp), textAlign = TextAlign.Center, fontWeight = FontWeight.SemiBold)
        Press(Icons.Add, "$title: more", enabled = more != null) { more?.invoke() }
    }

@Composable
fun ShowSettingsScreen(slug: String) = Column {
    val m = model
    val s = m.show(slug)
    fun set(change: Show.() -> Show) = m.setShow(slug) { it.change() }
    val notify = askToNotify()
    Top("Podcast settings")
    Column(Modifier.verticalScroll(rememberScrollState()).padding(top = 4.dp, bottom = 24.dp), Arrangement.spacedBy(12.dp)) {
        Row(Modifier.padding(horizontal = 16.dp), Arrangement.spacedBy(12.dp), Alignment.CenterVertically) {
            val name = m.feeds?.find { it.slug == slug }?.name ?: slug
            Picture(Cover.OfFeed(slug), name, Modifier.size(48.dp), 6.dp)
            Text(name, fontWeight = FontWeight.SemiBold, maxLines = 2, overflow = TextOverflow.Ellipsis)
        }
        Card("Folder") { FolderChips(listOf(slug)) }
        Card("New episodes") {
            Toggle("Notifications", if (m.served) "When an episode is ready without ads" else "When there is a new episode", s.notify) { if (it) notify(); set { copy(notify = it) } }
            Toggle("Add to Up next", "At the end", s.queue) { set { copy(queue = it) } }
            Group("Download automatically", "Keeps the newest episodes on this phone and clears older ones that came by themselves. Starred and started ones stay.") {
                for ((n, name) in listOf(0 to "Off", 1 to "Newest", 2 to "Newest 2", 3 to "Newest 3", 5 to "Newest 5")) Chip(name, s.download == n) { set { copy(download = n) } }
            }
        }
        Card("Playback") {
            Toggle("Own speed and effects", "Instead of the ones for all podcasts", s.effects != null) { on -> val now = m.effects(slug); set { copy(effects = if (on) now else null) } }
            s.effects?.let { e ->
                fun speed(by: Float) = set { copy(effects = e.copy(speed = ((e.speed + by) * 20).roundToInt() / 20f)) }
                Stepper("Speed", null, speedName(e.speed), if (e.speed > .52f) ({ speed(-.1f.coerceAtMost(e.speed - .5f)) }) else null, if (e.speed < 2.98f) ({ speed(.1f.coerceAtMost(3f - e.speed)) }) else null)
                Toggle("Trim silence", "Shortens long pauses", e.trim) { set { copy(effects = e.copy(trim = it)) } }
                Toggle("Volume boost", "Makes quiet voices louder", e.boost) { set { copy(effects = e.copy(boost = it)) } }
            }
            Stepper("Skip at the start", "For an intro", "${s.skipFirst} s", if (s.skipFirst > 0) ({ set { copy(skipFirst = skipFirst - 5) } }) else null, if (s.skipFirst < 600) ({ set { copy(skipFirst = skipFirst + 5) } }) else null)
            Stepper("Skip at the end", "For an outro", "${s.skipLast} s", if (s.skipLast > 0) ({ set { copy(skipLast = skipLast - 5) } }) else null, if (s.skipLast < 600) ({ set { copy(skipLast = skipLast + 5) } }) else null)
            val skipped = m.lists.skippedChapters[slug].orEmpty()
            if (skipped.isNotEmpty()) Column {
                Text("Chapters always skipped", fontWeight = FontWeight.Medium)
                Text("By their name", color = colors.text2, fontSize = 13.sp)
                for (name in skipped) Row(verticalAlignment = Alignment.CenterVertically) {
                    Text(name, Modifier.weight(1f), color = colors.text2)
                    Press(Icons.Close, "Play “$name” again", tint = colors.text2) { m.playChaptersNamed(slug, name) }
                }
            }
        }
        Card("Archive") {
            Group("Archive played episodes") {
                for ((h, name) in listOf(null to "As in the settings", Show.NEVER to "Never", 0 to "At once", 24 to "After 1 day", 48 to "After 2 days", 168 to "After 1 week")) Chip(name, s.archive == h) { set { copy(archive = h) } }
            }
        }
        Quiet(if (m.served) "Remove from server" else "Unfollow", Modifier.fillMaxWidth().padding(horizontal = 16.dp), if (m.served) Icons.TrashServer else Icons.Trash, tint = colors.dangerText) { m.removeFeeds(setOf(slug)) }
    }
}

/** One setting for every podcast. */
@Composable
fun EachScreen(what: Auto) = Column {
    val m = model
    val feeds = m.feeds.orEmpty().sortedBy { it.name.lowercase() }
    val notify = askToNotify()
    fun set(slugs: List<String>, on: Boolean) {
        if (on && what == Auto.Notify) notify()
        m.setShows(slugs) { what.set(it, on) }
    }
    val all = feeds.isNotEmpty() && feeds.all { what.of(m.show(it.slug)) }
    Top(what.title) { if (feeds.isNotEmpty()) TextButton({ set(feeds.map { it.slug }, !all) }) { Text(if (all) "All off" else "All on") } }
    LazyColumn(contentPadding = PaddingValues(bottom = 16.dp)) {
        item { Text(what.about(m.served), Modifier.padding(16.dp, 4.dp, 16.dp, 8.dp), color = colors.text2, fontSize = 14.sp) }
        items(feeds, { it.slug }) { f ->
            val s = m.show(f.slug)
            val on = what.of(s)
            Row(Modifier.fillMaxWidth().toggleable(on, role = Role.Switch) { set(listOf(f.slug), it) }.padding(16.dp, 6.dp), Arrangement.spacedBy(12.dp), Alignment.CenterVertically) {
                Picture(Cover.OfFeed(f.slug), f.name, Modifier.size(44.dp), 6.dp)
                Column(Modifier.weight(1f)) {
                    Text(f.name, fontWeight = FontWeight.Medium, maxLines = 1, overflow = TextOverflow.Ellipsis)
                    if (what == Auto.Download && on) Text(if (s.download == 1) "The newest episode" else "The newest ${s.download} episodes", color = colors.text2, fontSize = 13.sp)
                }
                Switch(on, null, colors = SwitchDefaults.colors(checkedTrackColor = colors.accent, checkedThumbColor = colors.onAccent))
            }
        }
    }
}
