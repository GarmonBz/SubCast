package app.subcast.ui

import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.Icon
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.rotate
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import app.subcast.Cover
import app.subcast.Screen
import app.subcast.core.Genre
import app.subcast.core.Show
import app.subcast.core.SubCastException
import app.subcast.core.Suggestion
import app.subcast.core.genres
import app.subcast.core.youtubeLink

@Composable
private fun source() = "Charts come from Apple's public podcast directory." + if (model.served) " Adding a podcast makes your MinusPod server follow it." else ""

/** So many categories are on the first page. */
private val few = listOf("Comedy", "True Crime", "History", "Science", "Technology", "News")

@Composable
fun DiscoverScreen() {
    val m = model
    val server = m.server ?: return
    var typed by rememberSaveable { mutableStateOf("") }
    var searched by rememberSaveable { mutableStateOf("") }
    val adding = rememberAdding()
    val link = remember(searched, m.served) { if (m.served) youtubeLink(searched) else null }
    val found = load(searched) { if (searched.isEmpty() || link != null) null else server.search(searched) }
    val top = load(server) { m.discover.chart(country(), null) }
    LaunchedEffect(server, m.feeds == null) {
        // Discover is complete without them.
        try { m.discover.suggest(country()) } catch (_: SubCastException) { }
    }
    Column {
        Top("Discover", back = false) { Press(Icons.Search, "Search everywhere") { m.open(Screen.Search) } }
        OutlinedTextField(
            typed, { typed = it; if (it.isEmpty()) searched = "" }, Modifier.fillMaxWidth().padding(16.dp, 0.dp, 16.dp, 8.dp),
            placeholder = { Text("Podcast, feed address or YouTube link", color = colors.text3, maxLines = 1, overflow = TextOverflow.Ellipsis) }, singleLine = true, shape = CircleShape,
            leadingIcon = { Icon(Icons.Search, null, Modifier.size(20.dp), tint = colors.text2) },
            trailingIcon = { if (typed.isNotEmpty()) Press(Icons.Close, "Clear") { typed = ""; searched = "" } },
            keyboardOptions = KeyboardOptions(imeAction = ImeAction.Search), keyboardActions = KeyboardActions(onSearch = { defaultKeyboardAction(ImeAction.Done); searched = typed.trim() }),
        )
        if (link != null) LazyColumn { item { VideoCard(link) } }
        else if (searched.isNotEmpty()) LazyColumn {
            if (searched.startsWith("http://") || searched.startsWith("https://")) item { LookAt(searched) }
            val shows = found.value
            found.problem?.let { item { Problem(it, again = found.again) } }
            if (shows == null && found.problem == null) item { Waiting() }
            if (shows?.isEmpty() == true) item { Problem("No podcasts found.") }
            items(shows.orEmpty()) { ShowRow(it, adding) }
            item { Text(if (m.served) "Your MinusPod server did this search." else "Found in a public podcast directory.", Modifier.padding(16.dp), color = colors.text3, fontSize = 13.sp) }
        } else LazyColumn(contentPadding = PaddingValues(bottom = 16.dp)) {
            val alike = m.discover.suggestions
            alike.firstOrNull()?.let { item { Because(it, adding) } }
            item { Part("Trending") { m.open(Screen.Chart(null)) } }
            val chart = m.discover.charts[null]
            if (chart != null) itemsIndexed(chart.take(5)) { i, show -> Ranked(i, show, adding) }
            else item { top.problem?.let { Problem(it, again = top.again) } ?: Waiting() }
            alike.drop(1).forEach { item { Because(it, adding) } }
            item { Part("Categories") { m.open(Screen.Categories) } }
            item {
                val all = remember { genres() }
                Tiles(few.mapNotNull { name -> all.find { it.name == name } })
            }
            item { Text(source(), Modifier.padding(16.dp), color = colors.text3, fontSize = 13.sp) }
        }
    }
}

@Composable
fun ChartScreen(genre: UInt?) {
    val m = model
    val adding = rememberAdding()
    val loaded = load(genre, m.server) { m.discover.chart(country(), genre) }
    val name = remember(genre) { genres().find { it.id == genre }?.name } ?: "Trending"
    Column {
        Top(name)
        LazyColumn {
            val chart = m.discover.charts[genre]
            if (chart == null) item { loaded.problem?.let { Problem(it, again = loaded.again) } ?: Waiting() }
            else {
                if (chart.isEmpty()) item { Problem("There is no chart for this category.") }
                itemsIndexed(chart) { i, show -> Ranked(i, show, adding) }
                item { Text(source(), Modifier.padding(16.dp), color = colors.text3, fontSize = 13.sp) }
            }
        }
    }
}

@Composable
fun CategoriesScreen() = Column {
    Top("Categories")
    LazyColumn { item { Tiles(remember { genres() }) } }
}

@Composable
private fun Part(title: String, all: String = "Show all", open: () -> Unit) = Row(Modifier.fillMaxWidth().padding(16.dp, 12.dp, 4.dp, 0.dp), Arrangement.SpaceBetween, Alignment.CenterVertically) {
    Text(title, Modifier.weight(1f).semantics { heading() }, fontSize = 18.sp, fontWeight = FontWeight.SemiBold, maxLines = 1, overflow = TextOverflow.Ellipsis)
    TextButton(open) { Text(all, color = colors.accentText, fontWeight = FontWeight.SemiBold) }
}

/** Opens the podcast itself if the server has it, or else a look at it. */
@Composable
private fun Modifier.leadsTo(show: Show, adding: Adding): Modifier {
    val m = model
    return clickable(onClickLabel = "More about it", role = Role.Button) {
        val there = adding.slug(show.feedUrl)
        m.open(if (there != null) Screen.Podcast(there) else Screen.Preview(show))
    }
}

/** Adds a podcast, or says that it is there or on its way. */
@Composable
private fun Plus(show: Show, adding: Adding) = when {
    adding.slug(show.feedUrl) != null -> Box(Modifier.size(48.dp), Alignment.Center) { Icon(Icons.Tick, if (model.served) "On your server" else "You follow it", Modifier.size(22.dp), tint = colors.ok) }
    show.feedUrl in adding.now -> Box(Modifier.size(48.dp), Alignment.Center) { androidx.compose.material3.CircularProgressIndicator(Modifier.size(20.dp), color = colors.accentText, strokeWidth = 2.dp) }
    else -> Press(Icons.Add, "Add ${show.title}", tint = colors.text2) { adding.add(show.feedUrl, show.title) }
}

@Composable
private fun Ranked(i: Int, show: Show, adding: Adding) = Row(
    Modifier.fillMaxWidth().leadsTo(show, adding).padding(16.dp, 6.dp, 4.dp, 6.dp), Arrangement.spacedBy(12.dp), Alignment.CenterVertically,
) {
    Text("${i + 1}", Modifier.size(22.dp, 20.dp), color = colors.text3, fontSize = 15.sp, maxLines = 1)
    Picture(Cover.OfShow(show.artworkUrl), show.title, Modifier.size(56.dp))
    Names(show, Modifier.weight(1f))
    Plus(show, adding)
}

@Composable
private fun Names(show: Show, modifier: Modifier = Modifier, tint: Color = colors.text, tint2: Color = colors.text2, lines: Int = 1) = Column(modifier) {
    Text(show.title, color = tint, fontWeight = FontWeight.SemiBold, maxLines = lines, overflow = TextOverflow.Ellipsis)
    Text(show.author, color = tint2, fontSize = 13.sp, maxLines = 1, overflow = TextOverflow.Ellipsis)
}

/** Podcasts of the same category as a followed one. */
@Composable
private fun Because(of: Suggestion, adding: Adding) {
    val m = model
    val feed = m.feeds.orEmpty().find { it.slug == of.slug } ?: return
    val lead = of.shows.first()
    val round = RoundedCornerShape(12.dp)
    Column {
        Part("Because you follow ${feed.name}", "More") { m.open(Screen.Chart(of.genre)) }
        Row(Modifier.fillMaxWidth().height(236.dp).padding(horizontal = 16.dp), Arrangement.spacedBy(12.dp)) {
            Box(Modifier.weight(1.1f).fillMaxHeight().clip(round).background(colors.raised).leadsTo(lead, adding)) {
                cover(Cover.OfShow(lead.artworkUrl))?.let { Image(it.image, null, Modifier.fillMaxSize(), contentScale = ContentScale.Crop) }
                Box(Modifier.fillMaxSize().background(Brush.verticalGradient(.35f to Color.Transparent, .8f to Color.Black.copy(alpha = .82f))))
                Names(lead, Modifier.align(Alignment.BottomStart).padding(14.dp), Color.White, Color(0xFFD5DAE2), 2)
            }
            val others = of.shows.drop(1)
            if (others.isNotEmpty()) Column(Modifier.weight(1f), Arrangement.spacedBy(12.dp)) {
                for (show in others) Box(Modifier.weight(1f).fillMaxWidth().clip(round).background(colors.raised).leadsTo(show, adding)) {
                    Column(Modifier.fillMaxSize().padding(10.dp), Arrangement.SpaceBetween) {
                        Picture(Cover.OfShow(show.artworkUrl), show.title, Modifier.size(50.dp))
                        Names(show)
                    }
                    Box(Modifier.align(Alignment.TopEnd)) { Plus(show, adding) }
                }
            }
        }
    }
}

/** The categories in their colours, each with a cover from its chart. */
@Composable
private fun Tiles(all: List<Genre>) = Column(Modifier.padding(16.dp, 4.dp), Arrangement.spacedBy(10.dp)) {
    for (two in all.chunked(2)) Row(Modifier.fillMaxWidth(), Arrangement.spacedBy(10.dp)) {
        for (genre in two) Tile(genre, Modifier.weight(1f))
        if (two.size == 1) Box(Modifier.weight(1f))
    }
}

@Composable
private fun Tile(genre: Genre, modifier: Modifier) {
    val m = model
    val charts = m.discover.charts
    // Mostly the chart of all has one, so that nobody has to be asked.
    val show = charts[genre.id]?.firstOrNull() ?: charts[null]?.find { it.category == genre.name }
    Box(
        modifier.height(84.dp).clip(RoundedCornerShape(12.dp)).background(Color(0xFF000000 or genre.color.toLong()))
            .clickable(role = Role.Button) { m.open(Screen.Chart(genre.id)) },
    ) {
        if (show != null) Box(Modifier.align(Alignment.BottomEnd).offset(12.dp, 14.dp).rotate(14f)) { Picture(Cover.OfShow(show.artworkUrl), "", Modifier.size(72.dp)) }
        Text(genre.name, Modifier.padding(14.dp, 12.dp).fillMaxWidth(.72f), color = Color.White, fontSize = 16.sp, lineHeight = 20.sp, fontWeight = FontWeight.Bold)
    }
}
