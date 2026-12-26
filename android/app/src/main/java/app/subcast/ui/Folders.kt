package app.subcast.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import app.subcast.Cover
import app.subcast.Folder
import app.subcast.Screen
import app.subcast.Shelf
import app.subcast.core.Feed
import app.subcast.shelves

/** The colours of folders. White covers and white pictures stand out from all of them. */
private val PAINTS = listOf(
    "Blue" to Color(0xFF2F6DB5), "Teal" to Color(0xFF17786E), "Green" to Color(0xFF3B7A38), "Orange" to Color(0xFFA85A1C),
    "Red" to Color(0xFFB03A44), "Pink" to Color(0xFFA83C78), "Purple" to Color(0xFF7550B8), "Grey" to Color(0xFF59626F),
)
val Folder.paint get() = PAINTS[colour.mod(PAINTS.size)].second

/** A folder's picture: its first four podcasts on its colour. */
@Composable
fun FolderPicture(folder: Folder, feeds: List<Feed>, modifier: Modifier = Modifier) =
    Box(modifier.clip(RoundedCornerShape(8.dp)).background(folder.paint), Alignment.Center) {
        if (feeds.isEmpty()) Icon(Icons.Folder, null, Modifier.fillMaxSize(.45f), tint = Color.White)
        else Column(Modifier.fillMaxSize(.86f), Arrangement.spacedBy(3.dp)) {
            for (row in 0..1) Row(Modifier.weight(1f), Arrangement.spacedBy(3.dp)) {
                for (column in 0..1) feeds.getOrNull(row * 2 + column).let { f ->
                    if (f != null) Picture(Cover.OfFeed(f.slug), f.name, Modifier.weight(1f).aspectRatio(1f), 4.dp) else Box(Modifier.weight(1f))
                }
            }
        }
    }

@Composable
fun FolderScreen(id: String) {
    val m = model
    val folder = m.folders.find { it.id == id }
    // It was deleted here or on another device.
    if (folder == null) { LaunchedEffect(Unit) { if (m.stack.lastOrNull() == Screen.Folder(id)) m.back() }; return }
    val picks = rememberPicks<String, String>()
    val played = played()
    val feeds = remember(m.feeds, m.folders, m.order, played) {
        shelves(m.feeds.orEmpty(), m.folders, m.order, played).filterIsInstance<Shelf.Of>().find { it.folder.id == id }?.feeds.orEmpty()
    }
    Column {
        Top(folder.name) {
            Press(Icons.Settings, "Edit folder") { m.open(Screen.EditFolder(folder)) }
            if (feeds.isNotEmpty()) SelectButton(picks)
        }
        Podcasts(m.feeds?.let { feeds.map(Shelf::Single) }, picks, Modifier.weight(1f)) { Problem("This folder is empty.", "Choose podcasts") { m.open(Screen.EditFolder(folder)) } }
        PodcastsBar(picks, feeds.associate { it.slug to it.name })
    }
}

@Composable
fun EditFolderScreen(screen: Screen.EditFolder) {
    val m = model
    var f by screen::draft
    val old = m.folders.any { it.id == f.id }
    val feeds = remember(m.feeds) { m.feeds.orEmpty().sortedBy { it.name.lowercase() } }
    Column(Modifier.imePadding()) {
        Top(if (old) "Edit folder" else "New folder") {
            if (old) Press(Icons.Trash, "Delete folder", tint = colors.dangerText) { m.deleteFolder(screen.folder) }
            Main("Save", Modifier.padding(end = 8.dp)) { m.saveFolder(f) }
        }
        LazyColumn(Modifier.weight(1f)) {
            item {
                Column(Modifier.padding(16.dp, 4.dp, 16.dp, 12.dp), Arrangement.spacedBy(18.dp)) {
                    OutlinedTextField(f.name, { f = f.copy(name = it) }, Modifier.fillMaxWidth(), label = { Text("Name") }, singleLine = true)
                    Group("Color") {
                        PAINTS.forEachIndexed { i, (name, paint) ->
                            val on = f.colour == i
                            Box(Modifier.size(40.dp).clip(CircleShape).background(paint).border(3.dp, if (on) colors.text else Color.Transparent, CircleShape)
                                .clickable(role = Role.RadioButton) { f = f.copy(colour = i) }.semantics { contentDescription = name; selected = on }, Alignment.Center) {
                                if (on) Icon(Icons.Tick, null, Modifier.size(20.dp), tint = Color.White)
                            }
                        }
                    }
                    Heading("Podcasts")
                }
            }
            items(feeds, { it.slug }) { feed ->
                val on = feed.slug in f.slugs
                val other = m.folders.find { it.id != f.id && feed.slug in it.slugs }
                Row(Modifier.fillMaxWidth().toggleable(on, role = Role.Checkbox) { f = f.copy(slugs = if (it) f.slugs + feed.slug else f.slugs - feed.slug) }.padding(16.dp, 6.dp), Arrangement.spacedBy(12.dp), Alignment.CenterVertically) {
                    Picture(Cover.OfFeed(feed.slug), feed.name, Modifier.size(44.dp), 6.dp)
                    Column(Modifier.weight(1f)) {
                        Text(feed.name, fontWeight = FontWeight.Medium, maxLines = 1, overflow = TextOverflow.Ellipsis)
                        if (other != null) Text(if (on) "Moves here from ${other.name}" else "In ${other.name}", color = colors.text2, fontSize = 13.sp)
                    }
                    Tickbox(on)
                }
            }
        }
    }
}

/** The folder of these podcasts, to choose another. */
@Composable
fun FolderChips(slugs: List<String>) {
    val m = model
    val now = m.folders.find { f -> slugs.any { it in f.slugs } }
    Group("Shown in", "Folders are the same on all your devices with the SubCast sync service.") {
        Chip("No folder", now == null) { m.putInFolder(slugs, null) }
        for (f in m.folders) Chip(f.name, now == f, f.paint) { m.putInFolder(slugs, f) }
        Chip("New folder", false) { m.open(Screen.EditFolder(Folder.new(slugs))) }
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun FolderSheet(slugs: List<String>, close: () -> Unit) = ModalBottomSheet(close, sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true), containerColor = colors.surface) {
    val m = model
    Column(Modifier.verticalScroll(rememberScrollState()).padding(bottom = 24.dp)) {
        Heading("Put in folder", Modifier.padding(16.dp, 8.dp))
        @Composable fun entry(name: String, tint: Color, icon: androidx.compose.ui.graphics.vector.ImageVector = Icons.Folder, what: () -> Unit) = Row(
            Modifier.fillMaxWidth().clickable { what(); close() }.heightIn(52.dp).padding(horizontal = 16.dp), Arrangement.spacedBy(16.dp), Alignment.CenterVertically,
        ) { Box(Modifier.size(32.dp).clip(RoundedCornerShape(8.dp)).background(tint), Alignment.Center) { Icon(icon, null, Modifier.size(20.dp), tint = Color.White) }; Text(name) }
        entry("New folder", PAINTS.last().second, Icons.Add) { m.open(Screen.EditFolder(Folder.new(slugs))) }
        for (f in m.folders) entry(f.name, f.paint) { m.putInFolder(slugs, f) }
        if (m.folders.any { f -> slugs.any { it in f.slugs } }) entry("Take out of the folder", PAINTS.last().second, Icons.Close) { m.putInFolder(slugs, null) }
    }
}
