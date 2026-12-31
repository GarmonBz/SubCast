package app.subcast

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Test

class OriginTest {
    @Test
    fun saysWhatCameAlong() {
        assertEquals("Bring podcasts", bringing(null, false))
        assertEquals("Bring stars and progress", bringing(0, false))
        assertEquals("Bring 14 podcasts", bringing(14, false))
        assertEquals("Bringing them", bringing(14, true))
        assertEquals("Brought 1 podcast. Stars and progress came along for 3 episodes. 2 podcasts could not be brought.", brought(1, 3, 2))
        assertEquals("No new podcast to bring.", brought(0, 0, 0))
    }

    @Test
    fun nothingIsSaidOfAServerWithoutOne() {
        assertEquals(Order.Name, Order.Server.here(false))
        assertEquals(Order.Server, Order.Server.here(true))
        assertEquals(Order.Played, Order.Played.here(false))
        assertEquals("One, at 1:05\nhttps://a.test", shared("One", 65.0, "https://a.test", cut = false))
        for (a in Auto.entries) assertFalse(a.about(false).contains("ads"))
    }
}
