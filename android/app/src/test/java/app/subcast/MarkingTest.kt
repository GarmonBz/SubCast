package app.subcast

import app.subcast.core.Spot
import org.junit.Assert.assertEquals
import org.junit.Test

class MarkingTest {
    private fun spot(start: Double, end: Double) = Spot(start, end, "")
    private val Marks.ends get() = all.map { it.start to it.end }

    @Test fun marksStayInOrderAndApart() {
        val two = Marks().plus(spot(200.0, 260.0)).plus(spot(90.0, 220.0))
        assertEquals(listOf(90.0 to 200.0, 200.0 to 260.0), two.ends)
        assertEquals(0, two.chosen)
        // One that is there already is only chosen.
        assertEquals(two.copy(chosen = 1), two.plus(spot(210.0, 230.0)))
        assertEquals(listOf(200.0 to 260.0), two.without(0).ends)
        assertEquals(null, Marks().plus(spot(1.0, 9.0)).without(0).chosen)
    }

    @Test fun endsDoNotCross() {
        val two = Marks().plus(spot(100.0, 130.0)).plus(spot(200.0, 260.0))
        assertEquals(100.0 to 200.0, two.moved(0, false, 500.0, 1000.0).ends[0])
        assertEquals(100.0 to 103.0, two.moved(0, false, 20.0, 1000.0).ends[0])
        assertEquals(127.0 to 130.0, two.moved(0, true, 400.0, 1000.0).ends[0])
        assertEquals(200.0 to 1000.0, two.moved(1, false, 1050.0, 1000.0).ends[1])
    }

    @Test fun aSentenceHoldsAnEnd() {
        assertEquals(40.0, listOf(9.5, 40.0).near(38.5, 2.0), .0)
        assertEquals(30.0, listOf(9.5, 40.0).near(30.0, 2.0), .0)
    }
}
