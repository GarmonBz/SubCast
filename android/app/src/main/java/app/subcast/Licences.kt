package app.subcast

import org.json.JSONObject

/** A library in the app, with the texts of its licence. */
data class Library(val name: String, val version: String, val licence: String, val url: String, val texts: List<String>)

/** Reads what `tools/licences.py` has collected. Many libraries share the same text. */
fun libraries(json: String): List<Library> {
    val book = JSONObject(json)
    val texts = book.getJSONArray("texts").let { all -> List(all.length(), all::getString) }
    val libraries = book.getJSONArray("libraries")
    return List(libraries.length()) { i ->
        val l = libraries.getJSONObject(i)
        val own = l.getJSONArray("texts")
        Library(l.getString("name"), l.getString("version"), l.getString("licence"), l.getString("url"), List(own.length()) { texts[own.getInt(it)] })
    }
}
