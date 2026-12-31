package app.subcast

/** Where the podcasts come from. Each has its own podcasts and lists. */
enum class Origin(val title: String, val about: String) {
    Server("My MinusPod server", "Your server fetches the episodes and cuts the ads."),
    Publishers("Straight from the publishers", "The app fetches the episodes itself. No server needed, but the ads stay in."),
}

/** What came along from the server, in a sentence or two. */
fun brought(new: Int, heard: Int, failed: Int) = buildList {
    add(if (new == 0) "No new podcast to bring." else "Brought ${podcasts(new)}.")
    if (heard > 0) add("Stars and progress came along for ${episodes(heard)}.")
    if (failed > 0) add("${podcasts(failed)} could not be brought.")
}.joinToString(" ")

/** The name of the button for that. `left` are the podcasts that are not here yet. */
fun bringing(left: Int?, busy: Boolean) = when {
    busy -> "Bringing them"
    left == null -> "Bring podcasts"
    left == 0 -> "Bring stars and progress"
    else -> "Bring ${podcasts(left)}"
}
