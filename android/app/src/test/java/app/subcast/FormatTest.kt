package app.subcast

import app.subcast.core.DeleteReport
import java.time.LocalDate
import java.time.ZoneId
import java.time.ZoneOffset
import org.junit.Assert.assertEquals
import org.junit.Test

class FormatTest {
    private val today = LocalDate.of(2026, 12, 25)
    private fun day(iso: String?, zone: ZoneId = ZoneOffset.UTC) = day(iso, today, zone)

    @Test fun clocks() {
        assertEquals("0:00", clock(-3.0))
        assertEquals("0:09", clock(9.9))
        assertEquals("12:05", clock(725.0))
        assertEquals("1:02:03", clock(3723.0))
    }

    @Test fun lengths() {
        assertEquals("30 s", length(30.0))
        assertEquals("42 min", length(2520.0))
        assertEquals("1 h 0 min", length(3599.0))
    }

    @Test fun days() {
        assertEquals("Today", day("2026-12-25T08:00:00Z"))
        assertEquals("Yesterday", day("2026-12-24"))
        assertEquals("3 March", day("2026-03-03T08:00:00+00:00"))
        assertEquals("3 Mar 2025", day("2025-03-03T08:00:00Z"))
        assertEquals("Yesterday", day("2026-12-25T02:00:00Z", ZoneOffset.ofHours(-5)))
        assertEquals("", day(null))
        assertEquals("", day("soon"))
    }

    @Test fun stagesAndSizes() {
        assertEquals("Transcribing", stage("pass1:transcribing"))
        assertEquals("Waiting", stage(""))
        assertEquals("45 MB", megabytes(44_900_000))
        assertEquals("1.5 GB", megabytes(1_500_000_000))
    }

    @Test fun speeds() {
        assertEquals("1×", speedName(1f))
        assertEquals("1.2×", speedName(1.2f))
        assertEquals("1.25×", speedName(1.25f))
    }

    @Test fun deletionsSayFromWhere() {
        val none = DeleteReport(0u, 0u, 0u, 0.0, 0u, emptyList())
        assertEquals("Deleted 1 episode from this phone, freeing 28.8 MB.", deleted(none.copy(deviceDeleted = 1u, deviceFreedBytes = 28_800_000u)))
        assertEquals("Deleted 2 episodes from the server, freeing 1.2 GB.", deleted(none.copy(serverDeleted = 2u, serverFreedMb = 1200.0)))
        assertEquals("There was nothing to delete.", deleted(none))
    }

    @Test fun chapters() {
        val starts = listOf(0.0, 60.0, 90.0)
        assertEquals(listOf(0.0..60.0, 60.0..90.0, 90.0..100.0), segments(starts, 100.0))
        assertEquals(listOf(0.0..100.0), segments(emptyList(), 100.0))
        assertEquals(emptyList<Any>(), segments(starts, 0.0))
        assertEquals(0.0, chapterBefore(starts, 61.0), 0.0)
        assertEquals(60.0, chapterBefore(starts, 70.0), 0.0)
        assertEquals(90.0, chapterAfter(starts, 70.0)!!, 0.0)
        assertEquals(null, chapterAfter(starts, 95.0))
    }

    @Test fun moves() {
        assertEquals(listOf(2, 1, 3), listOf(1, 2, 3).moved(2, -1))
        assertEquals(listOf(1, 3, 2), listOf(1, 2, 3).moved(2, 1))
        assertEquals(null, listOf(1, 2, 3).moved(3, 1))
        assertEquals(null, listOf(1, 2, 3).moved(4, 1))
    }

    @Test fun statistics() {
        assertEquals("42 s", long(42.0))
        assertEquals("1 h 23 min", long(4980.0))
        assertEquals("1 day 1 h", long(90_000.0))
        assertEquals(listOf(0, 1, 2, 3, 4), listOf(0.0, 60.0, 1800.0, 5400.0, 9000.0).map(::shade))
        // The 25th is a Friday, so its week has six days so far.
        val year = weeks(today)
        assertEquals(53, year.size)
        assertEquals(LocalDate.of(2026, 12, 20), year.last().first())
        assertEquals(6, year.last().size)
        assertEquals(today, year.last().last())
        assertEquals(1, weeks(LocalDate.of(2026, 12, 20)).last().size)
    }
}
