package app.subcast.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.compositeOver
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.LocalUriHandler
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import app.subcast.Cover
import app.subcast.Screen
import app.subcast.core.PreviewEpisode
import app.subcast.core.Show
import app.subcast.core.genres
import app.subcast.day
import app.subcast.episodes
import app.subcast.length
import java.time.OffsetDateTime

/** A podcast that is not on the server yet, as its publisher describes it. */
@Composable
fun PreviewScreen(show: Show) {
    val m = model
    val server = m.server ?: return
    val adding = rememberAdding()
    val loaded = load(show.feedUrl) { server.preview(show.feedUrl) }
    val found = loaded.value
    var whole by rememberSaveable { mutableStateOf(false) }
    var similar by rememberSaveable { mutableStateOf(false) }
    var search by rememberSaveable { mutableStateOf("") }
    var open by rememberSaveable { mutableStateOf<Int?>(null) }
    val all = remember { genres() }
    val genre = found?.genre ?: all.find { it.name == show.category }?.id
    val others = load(similar, genre) { if (similar && genre != null) m.discover.chart(country(), genre) else null }

    val title = show.title.ifEmpty { found?.title.orEmpty() }.ifEmpty { "Podcast" }
    val author = show.author.ifEmpty { found?.details?.author.orEmpty() }
    val art = Cover.OfShow(show.artworkUrl.ifEmpty { found?.artworkUrl.orEmpty() })
    val about = found?.details?.description?.ifEmpty { null } ?: show.description
    val link = found?.details?.link.orEmpty().takeIf { it.startsWith("http://") || it.startsWith("https://") }
    val glow = (cover(art)?.color ?: colors.raised).copy(alpha = .45f).compositeOver(colors.bg)
    val listed = remember(found, search) {
        found?.episodes.orEmpty().withIndex().filter { search.isBlank() || it.value.title.contains(search.trim(), ignoreCase = true) }
    }
    LazyColumn(contentPadding = PaddingValues(bottom = 16.dp)) {
        item {
            Column(Modifier.fillMaxWidth().background(Brush.verticalGradient(listOf(glow, colors.bg))), horizontalAlignment = Alignment.CenterHorizontally) {
                Top("") { if (link != null) Press(Icons.Share, "Share") { m.share(link) } }
                Picture(art, title, Modifier.size(200.dp), 14.dp)
                val category = found?.details?.categories?.firstOrNull() ?: show.category
                Text(listOf(category, author).filter { it.isNotEmpty() }.joinToString(" · "), Modifier.padding(16.dp, 14.dp, 16.dp, 0.dp), color = colors.text2, fontSize = 13.sp, textAlign = TextAlign.Center)
                Text(title, Modifier.padding(16.dp, 6.dp), fontSize = 22.sp, lineHeight = 27.sp, fontWeight = FontWeight.Bold, textAlign = TextAlign.Center)
                val there = adding.slug(show.feedUrl)
                val busy = show.feedUrl in adding.now
                if (there != null) Quiet("Open podcast", Modifier.padding(vertical = 8.dp), Icons.Check) { m.open(Screen.Podcast(there)) }
                else Main(if (busy) "Adding…" else "Add to server", Modifier.padding(vertical = 8.dp), Icons.Add, enabled = !busy) { adding.add(show.feedUrl, title) }
            }
        }
        if (about.isNotBlank()) item {
            var long by remember { mutableStateOf(false) }
            Column(Modifier.clickable(enabled = long || whole) { whole = !whole }.padding(16.dp, 8.dp)) {
                if (whole) Notes(about)
                else Text(plain(about), color = colors.text2, lineHeight = 22.sp, maxLines = 3, overflow = TextOverflow.Ellipsis, onTextLayout = { long = it.hasVisualOverflow })
                if (long || whole) Text(if (whole) "See less" else "See more", Modifier.padding(top = 4.dp), color = colors.accentText, fontWeight = FontWeight.SemiBold)
            }
        }
        if (found == null) {
            item { loaded.problem?.let { Problem(it, again = loaded.again) } ?: Waiting() }
            return@LazyColumn
        }
        item {
            val web = LocalUriHandler.current
            Column(Modifier.padding(16.dp, 8.dp).fillMaxWidth().border(1.dp, colors.line, RoundedCornerShape(10.dp)).padding(vertical = 6.dp)) {
                if (author.isNotEmpty()) Fact(Icons.Mic, author)
                if (link != null) Fact(Icons.Link, link.substringAfter("://").removePrefix("www.").trimEnd('/')) { runCatching { web.openUri(link) } }
                val newest = remember(found) { found.episodes.mapNotNull { it.published }.maxByOrNull { runCatching { OffsetDateTime.parse(it).toEpochSecond() }.getOrDefault(0) } }
                val day = day(newest)
                if (day.isNotEmpty()) Fact(Icons.New, "Newest episode: $day")
            }
        }
        if (genre != null) item {
            Row(Modifier.padding(16.dp, 8.dp), Arrangement.spacedBy(8.dp)) {
                Chip("Episodes", !similar) { similar = false }
                Chip("You might like", similar) { similar = true }
            }
        }
        if (similar && genre != null) {
            val shows = others.value
            if (shows == null) item { others.problem?.let { Problem(it, again = others.again) } ?: Waiting() }
            else {
                item { Text("Popular in ${all.find { it.id == genre }?.name}, from Apple Podcasts", Modifier.padding(horizontal = 16.dp), color = colors.text3, fontSize = 13.sp) }
                items(shows.filter { !it.feedUrl.same(show.feedUrl) }.take(20)) { ShowRow(it, adding) }
            }
            return@LazyColumn
        }
        item { Field(search, "Search episodes", Modifier.padding(16.dp, 4.dp)) { search = it; open = null } }
        item { Text(episodes(listed.size), Modifier.padding(16.dp, 8.dp), color = colors.text3, fontSize = 13.sp); HorizontalDivider(color = colors.line) }
        if (listed.isEmpty()) item { Problem("No episodes found.") }
        items(listed, { it.index }) { (i, e) -> Preview(e, open == i) { open = if (open == i) null else i } }
    }
}

@Composable
private fun Fact(icon: ImageVector, text: String, open: (() -> Unit)? = null) = Row(
    Modifier.fillMaxWidth().then(if (open != null) Modifier.clickable(onClick = open) else Modifier).heightIn(44.dp).padding(horizontal = 16.dp), Arrangement.spacedBy(14.dp), Alignment.CenterVertically,
) {
    Icon(icon, null, Modifier.size(20.dp), tint = colors.text3)
    Text(text, color = if (open != null) colors.accentText else colors.text, maxLines = 1, overflow = TextOverflow.Ellipsis)
}

/** Unfolds to show what the publisher wrote about it. */
@Composable
private fun Preview(e: PreviewEpisode, open: Boolean, press: () -> Unit) = Column {
    Row(Modifier.fillMaxWidth().clickable(onClickLabel = if (open) "Hide notes" else "Show notes", onClick = press).padding(16.dp, 10.dp), Arrangement.spacedBy(12.dp), Alignment.CenterVertically) {
        Column(Modifier.weight(1f), Arrangement.spacedBy(2.dp)) {
            val above = listOfNotNull(e.details.number?.let { "E$it" }, day(e.published).ifEmpty { null }).joinToString(" · ")
            if (above.isNotEmpty()) Text(above, color = colors.text3, fontSize = 12.sp)
            Text(e.title.ifEmpty { "Without a title" }, fontWeight = FontWeight.Medium, maxLines = if (open) Int.MAX_VALUE else 2, overflow = TextOverflow.Ellipsis)
            e.duration?.let { Text(length(it), color = colors.text2, fontSize = 13.sp) }
        }
        Icon(if (open) Icons.Up else Icons.Down, null, Modifier.size(20.dp), tint = colors.text3)
    }
    if (open) Box(Modifier.padding(16.dp, 0.dp, 16.dp, 14.dp)) {
        if (e.details.description.isBlank()) Text("The publisher wrote nothing about this episode.", color = colors.text3) else Notes(e.details.description)
    }
    HorizontalDivider(color = colors.line)
}
