package app.subcast.ui

import android.appwidget.AppWidgetManager
import android.content.ComponentName
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Icon
import androidx.compose.material3.Switch
import androidx.compose.material3.SwitchDefaults
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import app.subcast.Accent
import app.subcast.Auto
import app.subcast.Look
import app.subcast.Prefs
import app.subcast.Screen
import app.subcast.WIDGETS
import app.subcast.isFile
import app.subcast.listed
import app.subcast.megabytes
import app.subcast.podcasts

/** Something that is on or off. */
@Composable
fun Toggle(title: String, about: String?, on: Boolean, change: (Boolean) -> Unit) = Row(
    Modifier.fillMaxWidth().toggleable(on, role = Role.Switch, onValueChange = change).padding(vertical = 6.dp),
    Arrangement.spacedBy(16.dp), Alignment.CenterVertically,
) {
    Column(Modifier.weight(1f)) {
        Text(title, fontWeight = FontWeight.Medium)
        if (about != null) Text(about, color = colors.text2, fontSize = 13.sp)
    }
    Switch(on, null, colors = SwitchDefaults.colors(checkedTrackColor = colors.accent, checkedThumbColor = colors.onAccent))
}

@Composable
fun Card(title: String, content: @Composable () -> Unit) = Column(
    Modifier.fillMaxWidth().padding(horizontal = 12.dp).clip(RoundedCornerShape(12.dp)).background(colors.surface).padding(16.dp), Arrangement.spacedBy(14.dp),
) { Heading(title); content() }

@Composable
fun PreferencesScreen() = Column {
    val m = model
    val p = m.prefs
    fun set(change: Prefs.() -> Prefs) = m.set(p.change())
    var wifi by remember { mutableStateOf(m.settings.wifiOnly) }
    var leave by remember { mutableStateOf(false) }
    val import = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { if (it != null) m.importOpml(it) }
    val export = rememberLauncherForActivityResult(ActivityResultContracts.CreateDocument("application/octet-stream")) { m.saveOpml(it) }
    Top("Settings")
    Column(Modifier.verticalScroll(rememberScrollState()).padding(top = 4.dp, bottom = 24.dp), Arrangement.spacedBy(12.dp)) {
        OriginCard()
        Card("Appearance") {
            Group("Theme") { for (l in Look.entries) Chip(l.title, m.look == l) { m.setAppearance(l) } }
            Group("Accent color") { for (a in Accent.entries) Chip(a.name, m.accent == a, a.paint.fill) { m.paint(a) } }
            Toggle("Show the spectrum in the player", "The tones of an episode in place of its waveform. The button in the player changes it too.", p.spectrum, m::showSpectrum)
        }
        Card("Playback") {
            val seconds = listOf(5, 10, 15, 30, 45, 60)
            Group("Skip back") { for (n in seconds) Chip("$n s", p.skipBack == n) { set { copy(skipBack = n) } } }
            Group("Skip forward") { for (n in seconds) Chip("$n s", p.skipForward == n) { set { copy(skipForward = n) } } }
            Toggle("Trim silence", "Shortens long pauses. Quiet music can lose something too.", p.trim) { set { copy(trim = it) } }
            Toggle("Volume boost", "Makes quiet voices louder", p.boost) { set { copy(boost = it) } }
            Toggle("Keep playing", "When Up next is empty, goes on with the list you started from", p.autoplay) { set { copy(autoplay = it) } }
            Toggle("Pick up the thread", "Goes back 10 seconds after 5 minutes, 15 after an hour and 30 after a day", p.rewind) { set { copy(rewind = it) } }
            Toggle("Headset buttons jump to chapters", "Next and previous, where an episode has chapters", p.chapterKeys) { set { copy(chapterKeys = it) } }
        }
        Card("New episodes") {
            Text("Choose the podcasts. Each podcast also has its own settings on its page.", color = colors.text2, fontSize = 13.sp)
            for (a in Auto.entries) {
                val on = m.feeds.orEmpty().count { a.of(m.show(it.slug)) }
                Row(Modifier.fillMaxWidth().clickable { m.open(Screen.Each(a)) }.padding(vertical = 6.dp), Arrangement.spacedBy(8.dp), Alignment.CenterVertically) {
                    Text(a.title, Modifier.weight(1f), fontWeight = FontWeight.Medium)
                    Text(if (on == 0) "Off" else podcasts(on), color = colors.text2, fontSize = 14.sp)
                    Icon(Icons.Right, null, Modifier.size(18.dp), tint = colors.text3)
                }
            }
        }
        val context = LocalContext.current
        if (AppWidgetManager.getInstance(context)?.isRequestPinAppWidgetSupported == true) Card("Widgets") {
            Text("The player on your home screen. Hold a widget to change its size: the larger, the more of Up next it shows.", color = colors.text2, fontSize = 13.sp)
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                for ((name, kind) in listOf("Add player", "Add Up next").zip(WIDGETS)) Quiet(name) {
                    AppWidgetManager.getInstance(context).requestPinAppWidget(ComponentName(context, kind), null, null)
                }
            }
        }
        Card("Swiping") {
            Group("Swipe an episode to the right", "To the left archives it, or takes it out of Up next.") {
                Chip("Play next", p.swipeFirst) { set { copy(swipeFirst = true) } }
                Chip("Play last", !p.swipeFirst) { set { copy(swipeFirst = false) } }
            }
        }
        Card("Downloads") { Toggle("Download on Wi-Fi only", "Streaming still works on mobile data", wifi) { wifi = it; m.settings.wifiOnly = it } }
        Card("Archive") {
            Group("Archive played episodes", "They stay ${if (m.served) "on the server and " else ""}in their podcast. Only the lists leave them out.") {
                for ((h, name) in listOf(null to "Never", 0 to "At once", 24 to "After 1 day", 48 to "After 2 days", 168 to "After 1 week")) Chip(name, p.archiveAfter == h) { set { copy(archiveAfter = h) } }
            }
            Toggle("Starred episodes too", null, p.archiveStarred) { set { copy(archiveStarred = it) } }
            Toggle("Show archived episodes in podcasts", "The menu on a podcast's page changes it too", p.showArchived) { set { copy(showArchived = it) } }
        }
        Card("My files") {
            Toggle("Put new files in Up next", null, p.queueFiles) { set { copy(queueFiles = it) } }
            Toggle("Delete files once they are played", "Only the copy in SubCast", p.deletePlayedFiles) { set { copy(deletePlayedFiles = it) } }
        }
        Card("Import and export") {
            Text("An OPML file with your podcasts, which other podcast apps can read too.", color = colors.text2, fontSize = 13.sp)
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                Quiet("Import", icon = Icons.Import) { import.launch(arrayOf("*/*")) }
                Quiet("Export", icon = Icons.Export) { m.prepareOpml { export.launch("SubCast podcasts.opml") } }
            }
        }
        if (m.served) Card("Server") {
            Text("Connected to ${m.server?.address().orEmpty()}", color = colors.text2)
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                Quiet("Sync", icon = Icons.Sync) { m.open(Screen.Sync) }
                Quiet("Disconnect") { leave = true }
            }
        }
        val version = remember { context.packageManager.getPackageInfo(context.packageName, 0).versionName }
        Row(Modifier.fillMaxWidth().padding(start = 28.dp, end = 12.dp), Arrangement.SpaceBetween, Alignment.CenterVertically) {
            Text("SubCast $version", color = colors.text3, fontSize = 13.sp)
            Quiet("Licences") { m.open(Screen.Licences) }
        }
    }
    if (leave) AlertDialog(
        { leave = false }, { TextButton({ leave = false; m.disconnect() }) { Text("Disconnect") } },
        dismissButton = { TextButton({ leave = false }) { Text("Cancel") } },
        title = { Text("Disconnect?") }, text = { Text("The token is removed from this phone. Downloads and progress stay for when you connect again.") },
    )
}

@Composable
fun FilesScreen() {
    val m = model
    val all = m.lists.downloads.filter { it.key.isFile }
    val pick = rememberLauncherForActivityResult(ActivityResultContracts.OpenMultipleDocuments()) { m.addFiles(it) }
    OwnList("My files", all.map { it.listed() }, "Add audio files of your own, such as lectures or audiobooks. They are copied and stay on this phone.",
        "${if (all.size == 1) "1 file" else "${all.size} files"}, ${megabytes(all.sumOf { it.bytes.toLong() })}") {
        Press(Icons.Add, "Add files") { pick.launch(arrayOf("audio/*")) }
    }
}
