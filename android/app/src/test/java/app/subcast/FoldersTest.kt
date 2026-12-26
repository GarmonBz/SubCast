package app.subcast

import app.subcast.core.Feed
import java.time.ZonedDateTime
import org.junit.Assert.assertEquals
import org.junit.Test

class FoldersTest {
    private fun feed(name: String, day: Int) = Feed(name.lowercase(), name, "", 1uL, 1uL, false, "2026-12-%02dT03:00:00Z".format(day), "", null)
    private val feeds = listOf(feed("Delta", 1), feed("Alpha", 4), feed("Charlie", 3), feed("Bravo", 2))
    private val news = Folder("1", "The Beta news", 0, listOf("charlie", "delta", "gone"))
    private val empty = Folder("2", "Zulu", 0, emptyList())
    private fun names(by: Order, folders: List<Folder> = listOf(empty, news), played: List<String> = emptyList()) =
        shelves(feeds, folders, by, played).map { if (it is Shelf.Of) it.folder.name + it.feeds.map { f -> f.slug } else it.id }

    @Test fun foldersStandWhereTheOrderPutsThem() {
        assertEquals(listOf("The Beta news[delta, charlie]", "Zulu[]", "alpha", "bravo"), names(Order.Server))
        assertEquals(listOf("alpha", "The Beta news[charlie, delta]", "bravo", "Zulu[]"), names(Order.Name))
        assertEquals(listOf("alpha", "The Beta news[charlie, delta]", "bravo", "Zulu[]"), names(Order.Newest))
        assertEquals(listOf("bravo", "The Beta news[delta, charlie]", "alpha", "Zulu[]"), names(Order.Played, played = listOf("bravo", "delta", "bravo")))
        assertEquals(listOf("delta", "alpha", "charlie", "bravo"), names(Order.Server, emptyList()))
    }

    @Test fun aPodcastIsInOneFolderEvenIfDevicesDisagree() =
        assertEquals(listOf("Apple[delta]", "The Beta news[charlie]", "alpha", "bravo"), names(Order.Server, listOf(news, Folder("3", "Apple", 0, listOf("delta")))))

    @Test fun movingChangesOnlyWhatHasTo() {
        val other = Folder("3", "Other", 1, listOf("alpha"))
        assertEquals(listOf(news.copy(slugs = listOf("charlie", "gone")), other.copy(slugs = listOf("alpha", "delta"))), moved(listOf(news, empty, other), listOf("alpha", "delta"), "3"))
        assertEquals(listOf(other.copy(slugs = emptyList())), moved(listOf(news, empty, other), setOf("alpha"), null))
        assertEquals(emptyList<Folder>(), moved(listOf(news, empty, other), listOf("bravo"), null))
    }

    @Test fun savedActionsKeepTheirOrderAndNothingIsLost() {
        assertEquals(Action.entries, actions(""))
        val some = actions("Share,Nonsense,Star,Share")
        assertEquals(listOf(Action.Share, Action.Star, Action.Speed), some.take(3))
        assertEquals(Action.entries.toSet(), some.toSet())
        assertEquals(Action.entries.size, some.size)
    }

    @Test fun aTimeThatHasPassedIsMeantForTomorrow() {
        val now = ZonedDateTime.parse("2026-12-25T23:10:30+01:00")
        fun at(text: String) = ZonedDateTime.parse(text).toInstant().toEpochMilli()
        assertEquals(at("2026-12-25T23:30:00+01:00"), next(23, 30, now))
        assertEquals(at("2026-12-26T00:15:00+01:00"), next(0, 15, now))
        assertEquals(at("2026-12-26T23:10:00+01:00"), next(23, 10, now))
    }

    @Test fun aCutIsShownWithWhatIsAroundIt() {
        assertEquals(85.0..145.0, around(100.0, 130.0, null))
        assertEquals(0.0..25.0, around(5.0, 10.0, null))
        assertEquals(40.0..102.0, around(100.0, 101.0, 102.0).let { 40.0..it.endInclusive })
        assertEquals(40.0..460.0, around(100.0, 400.0, 3000.0))
    }
}
