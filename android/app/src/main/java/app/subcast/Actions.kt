package app.subcast

import java.time.LocalTime
import java.time.ZonedDateTime

/** What the listener can put on the player. */
enum class Action(val title: String) {
    Speed("Speed and effects"), Sleep("Sleep timer"), Star("Star"), Bookmark("Bookmark"), Missed("Mark missed ads"),
    Played("Mark as played"),
    Share("Share"), Playlist("Add to playlist"), Download("Download"), Archive("Archive"), Podcast("Go to podcast"), Episode("About this episode");

    companion object {
        /** How many are always in sight. The others are behind "More". */
        const val SHOWN = 5
    }
}

/** Reads the saved order. Actions it does not know, such as new ones, follow at the end. */
fun actions(saved: String): List<Action> =
    (saved.split(',').mapNotNull { name -> Action.entries.find { it.name == name } } + Action.entries).distinct()

/** What is sent when the listener shares a place. The times are those without ads, which the publisher's page does not know. */
fun shared(title: String, at: Double, link: String, cut: Boolean = true) = "$title, at ${clock(at)}${if (cut) " in the version without ads" else ""}\n$link"

/** The next time it is this late, in milliseconds since 1970. */
fun next(hour: Int, minute: Int, now: ZonedDateTime = ZonedDateTime.now()): Long {
    val today = now.with(LocalTime.of(hour, minute))
    return (if (today > now) today else now.plusDays(1).with(LocalTime.of(hour, minute))).toInstant().toEpochMilli()
}
