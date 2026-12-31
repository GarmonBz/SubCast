package app.subcast.ui

import androidx.activity.compose.BackHandler
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Icon
import androidx.compose.material3.RadioButton
import androidx.compose.material3.RadioButtonDefaults
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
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
import app.subcast.Origin
import app.subcast.Screen
import app.subcast.bringing

private val Origin.icon get() = if (this == Origin.Server) Icons.Server else Icons.Feed
private val Origin.tint @Composable get() = if (this == Origin.Server) colors.place.server else colors.place.publishers

/** The first part of the settings. */
@Composable
fun OriginCard() = Card("Where podcasts come from") {
    val m = model
    Column(Modifier.selectableGroup(), Arrangement.spacedBy(12.dp)) { for (o in Origin.entries) Tile(o, m.served == (o == Origin.Server)) { m.choose(o) } }
    Text("Each has its own podcasts, and nothing is lost when you change over.", color = colors.text3, fontSize = 13.sp)
    if (m.canBring) {
        LaunchedEffect(m.server) { m.countToBring() }
        Column {
            Text("Bring my podcasts along", fontWeight = FontWeight.Medium)
            Text("Copies the podcasts from your server, with stars and progress where the episodes match.", color = colors.text2, fontSize = 13.sp)
        }
        Quiet(bringing(m.toBring, m.bringing), enabled = !m.bringing) { m.bring() }
    }
}

@Composable
private fun Tile(o: Origin, on: Boolean, choose: () -> Unit) {
    val shape = RoundedCornerShape(10.dp)
    Row(
        Modifier.fillMaxWidth().clip(shape).background(if (on) colors.raised else Color.Transparent)
            .border(if (on) 2.dp else 1.dp, if (on) colors.accent else colors.line, shape)
            .selectable(on, role = Role.RadioButton, onClick = choose).padding(14.dp),
        Arrangement.spacedBy(14.dp),
    ) {
        Icon(o.icon, null, Modifier.size(24.dp), tint = o.tint)
        Column(Modifier.weight(1f)) {
            Text(o.title, fontWeight = FontWeight.Medium)
            Text(o.about, color = colors.text2, fontSize = 13.sp)
        }
        RadioButton(on, null, colors = RadioButtonDefaults.colors(selectedColor = colors.accent, unselectedColor = colors.text3))
    }
}

/** The first page, until the listener has chosen where the podcasts come from. */
@Composable
fun WelcomeScreen() {
    val m = model
    var connecting by rememberSaveable { mutableStateOf(false) }
    BackHandler(connecting) { connecting = false }
    if (connecting) return ConnectScreen()
    Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(24.dp), Arrangement.spacedBy(16.dp, Alignment.CenterVertically)) {
        Title("Welcome to SubCast")
        Text("Where should your podcasts come from? You can change this later in Settings.", color = colors.text2)
        Choice(Origin.Publishers, "", "Start") { m.choose(Origin.Publishers) }
        Choice(Origin.Server, " You need its address, and its password if it has one.", "Connect my server") { connecting = true }
    }
}

@Composable
private fun Choice(o: Origin, more: String, button: String, go: () -> Unit) {
    val shape = RoundedCornerShape(12.dp)
    Column(Modifier.fillMaxWidth().clip(shape).background(colors.surface).border(1.dp, colors.line, shape).padding(18.dp), Arrangement.spacedBy(10.dp)) {
        Icon(o.icon, null, Modifier.size(34.dp), tint = o.tint)
        Heading(o.title)
        Text(o.about + more, color = colors.text2, fontSize = 14.sp)
        Main(button, Modifier.fillMaxWidth(), onClick = go)
    }
}

/** The ways to the first podcast. */
@Composable
fun FirstPodcast() = Column(Modifier.padding(8.dp, 48.dp), Arrangement.spacedBy(14.dp)) {
    val m = model
    val import = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { if (it != null) m.importOpml(it) }
    Title("No podcasts yet")
    To(Icons.Compass, colors.place.discover, "Discover podcasts", "Browse and search, then follow what you like") { m.tab(Screen.Discover) }
    To(Icons.Import, colors.place.podcasts, "Import from another app", "An OPML file, which most podcast apps can make") { import.launch(arrayOf("*/*")) }
    To(Icons.Link, colors.place.playlists, "Enter an address", "The feed address of a podcast, also a private one") { m.open(Screen.Search) }
}

@Composable
private fun To(icon: ImageVector, tint: Color, title: String, about: String, go: () -> Unit) {
    val shape = RoundedCornerShape(12.dp)
    Row(
        Modifier.fillMaxWidth().clip(shape).border(1.dp, colors.line, shape).clickable(role = Role.Button, onClick = go).padding(18.dp, 14.dp),
        Arrangement.spacedBy(18.dp), Alignment.CenterVertically,
    ) {
        Icon(icon, null, Modifier.size(24.dp), tint = tint)
        Column(Modifier.weight(1f)) {
            Text(title, fontWeight = FontWeight.Medium)
            Text(about, color = colors.text2, fontSize = 13.sp)
        }
    }
}
