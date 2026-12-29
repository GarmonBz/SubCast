package app.subcast

import app.subcast.core.Episode
import app.subcast.core.EpisodeKey
import app.subcast.core.EpisodeState
import app.subcast.core.Feed
import org.junit.Assert.assertEquals
import org.junit.Test

class ShowsTest {
    private fun episode(id: String, day: Int, state: EpisodeState = EpisodeState.Ready) =
        Episode(EpisodeKey("s", id), id, "S", "2026-12-%02dT03:00:00Z".format(day), 60.0, 0u, 0.0, false, false, state, false)
    private fun List<Episode>.ids() = map { it.key.episodeId }

    @Test fun firstLookFindsNothing() {
        val (fresh, seen) = news(listOf(episode("b", 2), episode("a", 1)), emptyMap())
        assertEquals(emptyList<String>(), fresh.ids())
        assertEquals(emptyList<String>(), news(listOf(episode("b", 2), episode("a", 1)), seen).first.ids())
    }

    @Test fun newEpisodesAreToldOnceWhenTheyAreReady() {
        var seen = news(listOf(episode("a", 1)), emptyMap()).second
        fun look(vararg all: Episode) = news(all.toList(), seen).also { seen = it.second }.first.ids()
        assertEquals(emptyList<String>(), look(episode("b", 2, EpisodeState.Processing), episode("a", 1)))
        assertEquals(listOf("b", "c"), look(episode("c", 3), episode("b", 2), episode("a", 1)))
        assertEquals(emptyList<String>(), look(episode("c", 3), episode("b", 2), episode("a", 1)))
    }

    @Test fun oldEpisodesAreNoNews() {
        val seen = news(listOf(episode("b", 5), episode("a", 1, EpisodeState.NotProcessed)), emptyMap()).second
        // One was processed by hand, the other one moved up because a newer one was deleted.
        assertEquals(emptyList<String>(), news(listOf(episode("b", 5), episode("a", 1), episode("z", 3)), seen).first.ids())
    }

    @Test fun whatIsBeingProcessedAtTheFirstLookIsNews() {
        val seen = news(listOf(episode("a", 1, EpisodeState.Queued)), emptyMap()).second
        assertEquals(listOf("a"), news(listOf(episode("a", 1)), seen).first.ids())
    }

    @Test fun newestAreTheNewestReadyOnes() =
        assertEquals(listOf("d", "b"), newest(listOf(episode("a", 1), episode("b", 2), episode("c", 3, EpisodeState.Queued), episode("d", 4)), 2).ids())

    @Test fun podcastsAreSorted() {
        fun feed(slug: String, name: String, latest: String?) = Feed(slug, name, "", 1u, 1u, false, latest, "", null)
        val all = listOf(feed("1", "The Zoo", "2026-12-01"), feed("2", "alpha", null), feed("3", "Beta", "2026-12-24T03:00:00Z"))
        fun by(o: Order) = all.ordered(o, listOf("3", "2", "3")).map { it.slug }
        assertEquals(listOf("1", "2", "3"), by(Order.Server))
        assertEquals(listOf("2", "3", "1"), by(Order.Name))
        assertEquals(listOf("3", "1", "2"), by(Order.Newest))
        assertEquals(listOf("3", "2", "1"), by(Order.Played))
    }
}
