package app.subcast.ui

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import app.subcast.core.EpisodeKey
import app.subcast.core.Listed
import app.subcast.download
import app.subcast.fetch
import app.subcast.isFile

/** What the listener ticked to do something with all of it at once. */
class Picks<K, V> {
    var on by mutableStateOf(false)
        private set
    val all = mutableStateMapOf<K, V>()

    fun begin() { on = true }
    fun toggle(key: K, value: V) { on = true; if (all.remove(key) == null) all[key] = value }
    fun close() { on = false; all.clear() }
}

/** `ready` says that the server has audio to download. */
class Pick(val episode: Listed, val ready: Boolean = true)
typealias EpisodePicks = Picks<EpisodeKey, Pick>

@Composable
fun <K, V> rememberPicks(): Picks<K, V> {
    val picks = remember { Picks<K, V>() }
    BackHandler(picks.on) { picks.close() }
    return picks
}

@Composable
fun SelectButton(picks: Picks<*, *>) =
    Press(if (picks.on) Icons.Close else Icons.Select, if (picks.on) "Stop selecting" else "Select several") { if (picks.on) picks.close() else picks.begin() }

@Composable
fun Tickbox(on: Boolean) = Box(
    Modifier.size(24.dp).clip(RoundedCornerShape(6.dp)).background(if (on) colors.accent else colors.bg.copy(alpha = .6f))
        .border(1.5.dp, if (on) colors.accent else colors.text3, RoundedCornerShape(6.dp)), Alignment.Center,
) { if (on) Icon(Icons.Tick, null, Modifier.size(18.dp), tint = colors.onAccent) }

/** The bar under a list while something can be ticked. */
@Composable
private fun <K, V> Bar(picks: Picks<K, V>, every: Map<K, V>, actions: @Composable () -> Unit) =
    Column(Modifier.fillMaxWidth().background(colors.surface).padding(vertical = 4.dp)) {
        Row(Modifier.padding(horizontal = 16.dp), verticalAlignment = Alignment.CenterVertically) {
            Text(if (picks.all.isEmpty()) "Tap what you want to select" else "${picks.all.size} selected", Modifier.weight(1f), fontWeight = FontWeight.SemiBold)
            val full = every.isNotEmpty() && picks.all.keys.containsAll(every.keys)
            TextButton({ if (full) picks.all.clear() else picks.all.putAll(every) }, enabled = every.isNotEmpty()) { Text(if (full) "None" else "All") }
            TextButton({ picks.close() }) { Text("Done") }
        }
        if (picks.all.isNotEmpty()) FlowRow(Modifier.fillMaxWidth().padding(horizontal = 8.dp), Arrangement.SpaceEvenly) { actions() }
    }

@Composable
private fun Action(icon: ImageVector, name: String, tint: Color = colors.text, onClick: () -> Unit) = Column(
    Modifier.clip(RoundedCornerShape(10.dp)).clickable(role = Role.Button, onClick = onClick).heightIn(56.dp).widthIn(76.dp).padding(8.dp),
    Arrangement.spacedBy(4.dp), Alignment.CenterHorizontally,
) { Icon(icon, null, Modifier.size(22.dp), tint = tint); Text(name, color = tint, fontSize = 12.sp, maxLines = 1) }

@Composable
fun EpisodesBar(picks: EpisodePicks, every: List<Pick>) {
    if (!picks.on) return
    val m = model
    val open = LocalPlaylist.current
    var adding by remember { mutableStateOf<List<Listed>?>(null) }
    adding?.let { AddToPlaylist(it) { adding = null; picks.close() } }
    fun act(what: (List<Listed>) -> Unit) { what(picks.all.values.map { it.episode }); picks.close() }
    Bar(picks, every.associateBy { it.episode.key }) {
        val keys = picks.all.keys
        val starred = m.lists.starred.map { it.key }
        val here = m.lists.downloads.map { it.key }
        if (!starred.containsAll(keys)) Action(Icons.Star, "Star", colors.star) { act { m.star(it, true) } }
        if (keys.any { it in starred }) Action(Icons.StarFull, "Remove stars", colors.star) { act { m.star(it, false) } }
        Action(Icons.Last, "Play last") { act { m.queueAll(it) } }
        Action(Icons.Playlist, "Add to playlist", colors.place.playlists) { adding = picks.all.values.map { it.episode } }
        if (open != null) Action(Icons.Close, "Take out") { act { m.putIn(open.playlist, it, false) } }
        // Those that still have ads go through the server first.
        if (keys.any { !it.isFile && it !in here }) Action(Icons.Download, "Download") {
            for (p in picks.all.values) if (!p.episode.key.isFile) m.fetch(p.episode, p.ready)
            picks.close()
        }
        Action(Icons.Check, "Mark played") { act { m.setPlayed(it, true) } }
        if (!m.lists.archived.containsAll(keys)) Action(Icons.Archive, "Archive") { act { m.archive(it, true) } }
        if (keys.any { it in here }) Action(Icons.Trash, "Delete from phone", colors.dangerText) { act { all -> m.delete(all.map { it.key }.filter { it in here }, fromServer = false) } }
        if (m.served && keys.any { !it.isFile }) Action(Icons.TrashServer, "Delete from server", colors.dangerText) { act { all -> m.delete(all.map { it.key }.filter { !it.isFile }, fromServer = true) } }
    }
}

@Composable
fun PodcastsBar(picks: Picks<String, String>, every: Map<String, String>) {
    if (!picks.on) return
    val m = model
    var choosing by remember { mutableStateOf(false) }
    if (choosing) FolderSheet(picks.all.keys.toList()) { choosing = false; picks.close() }
    Bar(picks, every) {
        Action(Icons.Folder, "Put in folder", colors.place.playlists) { choosing = true }
        Action(if (m.served) Icons.TrashServer else Icons.Trash, if (m.served) "Remove from server" else "Unfollow", colors.dangerText) { m.removeFeeds(picks.all.keys.toSet()); picks.close() }
    }
}
