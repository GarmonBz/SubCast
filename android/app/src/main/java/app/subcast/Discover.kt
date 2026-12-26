package app.subcast

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import app.subcast.core.Server
import app.subcast.core.Show
import app.subcast.core.Suggestion
import java.time.LocalDate
import java.time.ZoneOffset

/** What Discover has loaded, so that coming back to it is quick and asks nobody. */
class Discover(private val model: Model) {
    /** By the category. The chart of all has none. */
    val charts = mutableStateMapOf<UInt?, List<Show>>()
    var suggestions by mutableStateOf<List<Suggestion>>(emptyList())
        private set
    private var day: LocalDate? = null
    private var server: Server? = null

    private fun fresh() {
        val today = LocalDate.now(ZoneOffset.UTC)
        if (day != today) charts.clear()
        if (day != today || server !== model.server) suggestions = emptyList()
        day = today
        server = model.server
    }

    suspend fun chart(country: String, genre: UInt?): List<Show> {
        fresh()
        val now = model.server ?: return emptyList()
        return charts[genre] ?: now.charts(country, genre).also { charts[genre] = it }
    }

    /** Podcasts like the ones that are followed. */
    suspend fun suggest(country: String) {
        fresh()
        val now = model.server ?: return
        if (suggestions.isNotEmpty() || model.feeds.isNullOrEmpty()) return
        val found = now.suggestions(country, 2u)
        if (now === model.server) suggestions = found
    }
}
