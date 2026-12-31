package app.subcast

import android.content.Context
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import android.util.Base64
import androidx.core.content.edit
import app.subcast.core.EpisodeKey
import app.subcast.core.Sort
import app.subcast.core.Listed
import java.security.KeyStore
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec
import org.json.JSONArray
import org.json.JSONObject

enum class Look(val title: String) { Dark("Dark"), Light("Light"), Phone("Same as phone") }

/** The colour of buttons, links and whatever plays. */
enum class Accent { Blue, Green, Red, Purple }

/** How the podcasts are shown. */
enum class View(val title: String) {
    Large("Large"), Tiles("Medium"), Small("Small"), List("List"), Details("Details");
    val tiles get() = this == Large || this == Tiles || this == Small
}

/** What a podcast's cover tells about episodes that were not played yet. */
enum class Badges(val title: String) { Off("Nothing"), Newest("Dot if the newest is unplayed"), Unplayed("Number of unplayed") }

/** What can be chosen on the settings page. */
data class Prefs(
    /** Shortens the pauses between words. */
    val trim: Boolean = false,
    /** Makes quiet voices louder. */
    val boost: Boolean = false,
    /** Seconds. */
    val skipBack: Int = 10,
    val skipForward: Int = 30,
    /** Goes on with the list an episode was started from when Up next is empty. */
    val autoplay: Boolean = false,
    /** Goes back a little after a break. */
    val rewind: Boolean = true,
    /** Next and previous on a headset lead to the next and previous chapter. */
    val chapterKeys: Boolean = false,
    /** Hours after which a played episode is archived, or null for never. */
    val archiveAfter: Int? = null,
    val archiveStarred: Boolean = false,
    /** Whether the pages of podcasts show archived episodes. */
    val showArchived: Boolean = true,
    /** How the episodes of every podcast are listed. */
    val sort: Sort = Sort.NEWEST,
    val queueFiles: Boolean = false,
    val deletePlayedFiles: Boolean = false,
    /** Swiping an episode to the right puts it at the start of Up next, or at its end. */
    val swipeFirst: Boolean = true,
    /** The player shows the tones of an episode in place of how loud it is. */
    val spectrum: Boolean = false,
)

/** Small settings. Tokens are encrypted with a key that never leaves the phone's key store. */
class Settings(context: Context) {
    private val saved = context.getSharedPreferences("settings", Context.MODE_PRIVATE)

    var server: String
        get() = saved.getString("server", "")!!
        set(v) = saved.edit { putString("server", v) }
    /** Where the podcasts come from. Null until the listener has chosen. */
    var origin: Origin?
        // Versions before there was a choice only knew the server.
        get() = if (saved.getString("origin", null) == Origin.Publishers.name) Origin.Publishers else Origin.Server.takeIf { server.isNotEmpty() }
        set(v) = saved.edit { putString("origin", v?.name) }
    /** Each origin has its own, or their lists would mix. */
    private fun sync(name: String) = if (origin == Origin.Publishers) "own $name" else name
    var syncService: String
        get() = saved.getString(sync("sync"), "")!!
        set(v) = saved.edit { putString(sync("sync"), v) }
    /** MinusPod's own sync is used instead of the service, which is kept for going back. */
    var syncResting: Boolean
        get() = saved.getBoolean(sync("syncResting"), false)
        set(v) = saved.edit { putBoolean(sync("syncResting"), v) }
    var speed: Float
        get() = saved.getFloat("speed", 1f)
        set(v) = saved.edit { putFloat("speed", v) }
    var wifiOnly: Boolean
        get() = saved.getBoolean("wifi", true)
        set(v) = saved.edit { putBoolean("wifi", v) }
    var look: Look
        get() = Look.entries.find { it.name == saved.getString("look", null) } ?: Look.Dark
        set(v) = saved.edit { putString("look", v.name) }
    var accent: Accent
        get() = Accent.entries.find { it.name == saved.getString("accent", null) } ?: Accent.Blue
        set(v) = saved.edit { putString("accent", v.name) }
    var view: View
        get() = View.entries.find { it.name == saved.getString("view", null) } ?: View.Tiles
        set(v) = saved.edit { putString("view", v.name) }
    var badges: Badges
        get() = Badges.entries.find { it.name == saved.getString("badges", null) } ?: Badges.Unplayed
        set(v) = saved.edit { putString("badges", v.name) }
    /** The buttons of the player. The first ones are always in sight. */
    var actions: List<Action>
        get() = actions(saved.getString("actions", "")!!)
        set(v) = saved.edit { putString("actions", v.joinToString(",") { it.name }) }
    /** The length of the sleep timer that was set by hand last. */
    var sleepMinutes: Int
        get() = saved.getInt("sleep", 40)
        set(v) = saved.edit { putInt("sleep", v) }
    var order: Order
        get() = Order.entries.find { it.name == saved.getString("order", null) } ?: Order.Server
        set(v) = saved.edit { putString("order", v.name) }

    /** What is set for single podcasts of a server. */
    fun shows(address: String): Map<String, Show> = read("shows $address") { o ->
        Show(o.optBoolean("notify"), o.optBoolean("queue"), o.optInt("download")).with(o)
    }
    /** Whether this phone's settings for podcasts were handed over to the ones all devices share. */
    fun sharesShows(address: String) = saved.getBoolean("shares $address", false)
    fun saveSharesShows(address: String) = saved.edit { putBoolean("shares $address", true) }
    fun saveShows(address: String, all: Map<String, Show>) = write("shows $address", all.filterValues { it != Show() }) { s ->
        put("notify", s.notify).put("queue", s.queue).put("download", s.download)
        s.share(this)
    }

    /** What the search for new episodes has seen. */
    fun seen(address: String): Map<String, Seen> = read("seen $address") { o ->
        val waiting = o.getJSONArray("waiting")
        Seen(o.getLong("latest"), (0 until waiting.length()).map(waiting::getString).toSet())
    }
    fun saveSeen(address: String, all: Map<String, Seen>) =
        write("seen $address", all) { put("latest", it.latest).put("waiting", JSONArray(it.waiting)) }

    private fun <T> read(name: String, what: (JSONObject) -> T): Map<String, T> = runCatching {
        val all = JSONObject(saved.getString(name, "{}")!!)
        all.keys().asSequence().associateWith { what(all.getJSONObject(it)) }
    }.getOrDefault(emptyMap())
    private fun <T> write(name: String, all: Map<String, T>, what: JSONObject.(T) -> Unit) = saved.edit {
        putString(name, JSONObject(all.mapValues { (_, v) -> JSONObject().apply { what(v) } }).toString())
    }

    /** Episodes that were downloaded because of a podcast's settings. */
    fun automatic(address: String): Set<EpisodeKey> =
        saved.getStringSet("automatic $address", emptySet())!!.map { EpisodeKey(it.substringBefore('/'), it.substringAfter('/')) }.toSet()
    fun saveAutomatic(address: String, all: Set<EpisodeKey>) =
        saved.edit { putStringSet("automatic $address", all.map { "${it.slug}/${it.episodeId}" }.toSet()) }

    /** Episodes to download as soon as the server has removed their ads. */
    fun expected(address: String): List<Expected> = try {
        val all = org.json.JSONArray(saved.getString("expected $address", "[]"))
        (0 until all.length()).map { Expected.read(all.getJSONObject(it)) }
    } catch (_: org.json.JSONException) { emptyList() }
    fun saveExpected(address: String, all: Collection<Expected>) =
        saved.edit { putString("expected $address", org.json.JSONArray(all.map { it.json() }).toString()) }

    var prefs: Prefs
        get() = Prefs().let { d ->
            Prefs(
                saved.getBoolean("trim", d.trim), saved.getBoolean("boost", d.boost), saved.getInt("skipBack", d.skipBack), saved.getInt("skipForward", d.skipForward),
                saved.getBoolean("autoplay", d.autoplay), saved.getBoolean("rewind", d.rewind), saved.getBoolean("chapterKeys", d.chapterKeys),
                saved.getInt("archiveAfter", -1).takeIf { it >= 0 }, saved.getBoolean("archiveStarred", d.archiveStarred),
                saved.getBoolean("showArchived", d.showArchived),
                Sort.entries.find { it.name == saved.getString("sort", null) } ?: d.sort,
                saved.getBoolean("queueFiles", d.queueFiles), saved.getBoolean("deletePlayedFiles", d.deletePlayedFiles),
                saved.getBoolean("swipeFirst", d.swipeFirst), saved.getBoolean("spectrum", d.spectrum),
            )
        }
        set(v) = saved.edit {
            putBoolean("trim", v.trim)
            putBoolean("boost", v.boost)
            putInt("skipBack", v.skipBack)
            putInt("skipForward", v.skipForward)
            putBoolean("autoplay", v.autoplay)
            putBoolean("rewind", v.rewind)
            putBoolean("chapterKeys", v.chapterKeys)
            putInt("archiveAfter", v.archiveAfter ?: -1)
            putBoolean("archiveStarred", v.archiveStarred)
            putBoolean("showArchived", v.showArchived)
            putString("sort", v.sort.name)
            putBoolean("queueFiles", v.queueFiles)
            putBoolean("deletePlayedFiles", v.deletePlayedFiles)
            putBoolean("swipeFirst", v.swipeFirst)
            putBoolean("spectrum", v.spectrum)
        }
    fun remember(e: Listed) { last = listOf(e.key.slug, e.key.episodeId, e.title, e.podcast) }

    /** What was started last on any device, as far as the player here has dealt with it. */
    var handed: String
        get() = saved.getString("handed", "")!!
        set(v) = saved.edit { putString("handed", v) }

    /** What played last, to go on from the headset or the lock screen. */
    var last: List<String>
        get() = saved.getString("last", "")!!.split('\n').takeIf { it.size == 4 }.orEmpty()
        set(v) = saved.edit { putString("last", v.joinToString("\n") { it.replace('\n', ' ') }) }

    /** An episode of one origin means nothing to the other. */
    fun forgetLast() { last = emptyList(); handed = "" }

    /** Blank if there is none, or if the phone lost the key, for example after a restore. */
    fun token(address: String): String = runCatching {
        val all = Base64.decode(saved.getString("token $address", "")!!, Base64.NO_WRAP)
        if (all.isEmpty()) return ""
        val cipher = Cipher.getInstance(CIPHER)
        cipher.init(Cipher.DECRYPT_MODE, key(), GCMParameterSpec(128, all, 0, IV))
        String(cipher.doFinal(all, IV, all.size - IV))
    }.getOrDefault("")

    fun saveToken(address: String, token: String) {
        if (token.isBlank()) return saved.edit { remove("token $address") }
        val cipher = Cipher.getInstance(CIPHER)
        cipher.init(Cipher.ENCRYPT_MODE, key())
        val all = cipher.iv + cipher.doFinal(token.trim().toByteArray())
        saved.edit { putString("token $address", Base64.encodeToString(all, Base64.NO_WRAP)) }
    }

    private fun key(): SecretKey {
        val store = KeyStore.getInstance("AndroidKeyStore").apply { load(null) }
        (store.getKey("tokens", null) as? SecretKey)?.let { return it }
        val use = KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT
        val spec = KeyGenParameterSpec.Builder("tokens", use)
            .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
            .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
            .setKeySize(256)
            .build()
        return KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, "AndroidKeyStore")
            .apply { init(spec) }.generateKey()
    }

    private companion object {
        const val CIPHER = "AES/GCM/NoPadding"
        const val IV = 12
    }
}
