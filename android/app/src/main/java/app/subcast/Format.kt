package app.subcast

import app.subcast.core.DeleteReport
import java.time.LocalDate
import java.time.OffsetDateTime
import java.time.ZoneId
import java.time.format.DateTimeFormatter
import java.util.Locale

/** 1:02:03 or 2:03. */
fun clock(seconds: Double): String {
    val s = seconds.coerceAtLeast(0.0).toLong()
    val rest = "%02d:%02d".format(s / 60 % 60, s % 60)
    return if (s >= 3600) "${s / 3600}:$rest" else rest.removePrefix("0")
}

/** 1 h 5 min, 42 min or 30 s. */
fun length(seconds: Double): String {
    val minutes = Math.round(seconds / 60)
    return when {
        seconds < 60 -> "${seconds.toLong()} s"
        minutes < 60 -> "$minutes min"
        else -> "${minutes / 60} h ${minutes % 60} min"
    }
}

fun day(iso: String?, today: LocalDate = LocalDate.now(), zone: ZoneId = ZoneId.systemDefault()): String {
    val date = iso?.let {
        runCatching { OffsetDateTime.parse(it).atZoneSameInstant(zone).toLocalDate() }
            .recoverCatching { _ -> LocalDate.parse(it.take(10)) }.getOrNull()
    } ?: return ""
    return when {
        date == today -> "Today"
        date == today.minusDays(1) -> "Yesterday"
        date.year == today.year -> date.format(DateTimeFormatter.ofPattern("d MMMM", Locale.ENGLISH))
        else -> date.format(DateTimeFormatter.ofPattern("d MMM yyyy", Locale.ENGLISH))
    }
}

fun megabytes(bytes: Long): String =
    if (bytes >= 1_000_000_000) "%.1f GB".format(Locale.ENGLISH, bytes / 1e9) else "${Math.round(bytes / 1e6)} MB"

/** 1 episode, 2 episodes. */
fun episodes(count: Int) = if (count == 1) "1 episode" else "$count episodes"

fun podcasts(count: Int) = if (count == 1) "1 podcast" else "$count podcasts"

/** 1×, 1.2× or 1.25×. */
fun speedName(speed: Float): String = "%.2f".format(Locale.ENGLISH, speed).trimEnd('0').trimEnd('.') + "×"

/** Says what was deleted and from where. */
fun deleted(r: DeleteReport): String {
    fun size(mb: Double) = if (mb >= 1000) "%.1f GB".format(Locale.ENGLISH, mb / 1000) else "%.1f MB".format(Locale.ENGLISH, mb)
    val parts = buildList {
        if (r.deviceDeleted > 0u) add("Deleted ${episodes(r.deviceDeleted.toInt())} from this phone, freeing ${size(r.deviceFreedBytes.toLong() / 1e6)}.")
        if (r.serverDeleted > 0u) add("Deleted ${episodes(r.serverDeleted.toInt())} from the server, freeing ${size(r.serverFreedMb)}.")
        if (r.serverSkipped > 0u) add("The server left ${episodes(r.serverSkipped.toInt())} alone: nothing processed to delete, or busy right now.")
        addAll(r.errors)
    }
    return parts.joinToString(" ").ifEmpty { "There was nothing to delete." }
}

/** The parts of the progress bar, cut where a chapter begins. */
fun segments(starts: List<Double>, duration: Double): List<ClosedFloatingPointRange<Double>> {
    if (duration <= 0) return emptyList()
    val cuts = listOf(0.0) + starts.filter { it > 0 && it < duration }.distinct().sorted() + duration
    return cuts.zipWithNext { from, to -> from..to }
}

/** Where "previous chapter" leads. Shortly after a chapter began it is the one before. */
fun chapterBefore(starts: List<Double>, at: Double): Double = starts.lastOrNull { it < at - 3 } ?: 0.0
fun chapterAfter(starts: List<Double>, at: Double): Double? = starts.firstOrNull { it > at + 0.5 }

/** `pass1:transcribing` as something to read. */
fun stage(raw: String): String =
    raw.substringAfter(':').replace('_', ' ').replaceFirstChar(Char::uppercase).ifEmpty { "Waiting" }

/** The list with one entry moved, or null if it cannot go there. */
fun <T> List<T>.moved(what: T, by: Int): List<T>? {
    val from = indexOf(what)
    if (from < 0 || from + by !in indices) return null
    return toMutableList().apply { add(from + by, removeAt(from)) }
}

/** 11 days 4 h, 1 h 23 min, 42 min or 30 s. */
fun long(seconds: Double): String {
    val minutes = (seconds / 60).toLong()
    val days = minutes / 1440
    return when {
        minutes < 1 -> "${seconds.toLong()} s"
        minutes < 60 -> "$minutes min"
        days < 1 -> "${minutes / 60} h ${minutes % 60} min"
        else -> "$days ${if (days == 1L) "day" else "days"} ${minutes / 60 % 24} h"
    }
}

/** How dark a day is in the year's picture, from 0 to 4. */
fun shade(seconds: Double): Int = when {
    seconds <= 0 -> 0
    seconds < 20 * 60 -> 1
    seconds < 60 * 60 -> 2
    seconds < 120 * 60 -> 3
    else -> 4
}

/** The days of the last year in weeks that begin on Sunday. The last week ends today. */
fun weeks(today: LocalDate, count: Int = 53): List<List<LocalDate>> {
    val start = today.minusDays(today.dayOfWeek.value % 7L).minusWeeks(count - 1L)
    return (0 until count).map { w -> (0..6).map { start.plusDays(w * 7L + it) }.filter { it <= today } }
}
