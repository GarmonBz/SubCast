package app.subcast

import app.subcast.core.Feed
import org.json.JSONArray
import org.json.JSONObject

/** Podcasts kept together on all devices. A new one has no name yet. */
data class Folder(val id: String, val name: String, val colour: Int, val slugs: List<String>) {
    fun json(): String = JSONObject().put("name", name).put("colour", colour).put("podcasts", JSONArray(slugs)).toString()

    companion object {
        fun new(slugs: Collection<String> = emptyList()) = Folder(java.util.UUID.randomUUID().toString(), "", 0, slugs.toList())

        /** Null if another version of the app wrote something else. */
        fun read(id: String, json: String): Folder? = runCatching {
            val o = JSONObject(json)
            val all = o.getJSONArray("podcasts")
            Folder(id, o.getString("name"), o.optInt("colour"), (0 until all.length()).map(all::getString))
        }.getOrNull()
    }
}

private fun String.plain() = trim().lowercase().removePrefix("the ")

/** In the order that decides where a podcast is that two devices put in different folders. */
fun List<Folder>.sorted() = sortedWith(compareBy({ it.name.plain() }, { it.id }))

/** What stands in the list of podcasts. */
sealed interface Shelf {
    val id: String
    data class Of(val folder: Folder, val feeds: List<Feed>) : Shelf { override val id get() = "folder ${folder.id}" }
    data class Single(val feed: Feed) : Shelf { override val id get() = feed.slug }
}

/** A folder stands where its first podcast would, or before all podcasts in the server's order. */
fun shelves(feeds: List<Feed>, folders: List<Folder>, by: Order, played: List<String> = emptyList()): List<Shelf> {
    val order = folders.sorted()
    val home = HashMap<String, String>()
    for (f in order) for (slug in f.slugs) home.putIfAbsent(slug, f.id)
    val sorted = feeds.ordered(by, played)
    val inside = sorted.groupBy { home[it.slug] }
    val boxes = order.map { Shelf.Of(it, inside[it.id].orEmpty()) }
    val singles = inside[null].orEmpty().map(Shelf::Single)
    return when (by) {
        Order.Server -> boxes + singles
        Order.Name -> (boxes + singles).sortedBy { if (it is Shelf.Of) it.folder.name.plain() else (it as Shelf.Single).feed.name.plain() }
        else -> {
            val byId = boxes.associateBy { it.folder.id }
            sorted.map { f -> home[f.slug]?.let(byId::getValue) ?: Shelf.Single(f) }.distinctBy { it.id } + boxes.filter { it.feeds.isEmpty() }
        }
    }
}

/** What changes when these podcasts go into this folder, or into none. A podcast is in one folder at most. */
fun moved(folders: List<Folder>, slugs: Collection<String>, to: String?): List<Folder> = folders.mapNotNull { f ->
    f.copy(slugs = if (f.id == to) (f.slugs + slugs).distinct() else f.slugs - slugs.toSet()).takeIf { it != f }
}
