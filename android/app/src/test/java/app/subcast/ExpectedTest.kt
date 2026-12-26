package app.subcast

import app.subcast.core.EpisodeState
import org.junit.Assert.assertEquals
import org.junit.Test

class ExpectedTest {
    @Test
    fun `an episode downloads when it is ready and is not given up too early`() {
        val hour = 3_600_000L
        assertEquals(Next.Download, whatNext(EpisodeState.Ready, 0, 0))
        assertEquals(Next.Wait, whatNext(EpisodeState.Processing, 0, 90 * hour))
        // The server still shows how it went before.
        assertEquals(Next.Wait, whatNext(EpisodeState.Failed("old"), 0, 5_000))
        assertEquals(Next.GiveUp, whatNext(EpisodeState.Failed("new"), 0, hour))
        assertEquals(Next.Wait, whatNext(null, 0, hour))
        assertEquals(Next.GiveUp, whatNext(null, 0, 25 * hour))
    }
}
