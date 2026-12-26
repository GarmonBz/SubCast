package app.subcast

import android.app.PendingIntent
import android.appwidget.AppWidgetManager
import android.appwidget.AppWidgetProvider
import android.content.BroadcastReceiver
import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.content.res.ColorStateList
import android.content.res.Configuration
import android.graphics.Bitmap
import android.graphics.BitmapShader
import android.graphics.Canvas
import android.graphics.Paint
import android.graphics.Shader
import android.os.Build
import android.os.Bundle
import android.view.View
import android.widget.RemoteViews
import androidx.compose.ui.graphics.asAndroidBitmap
import androidx.compose.ui.graphics.toArgb
import androidx.core.graphics.createBitmap
import androidx.core.graphics.scale
import app.subcast.core.Listed
import app.subcast.ui.paint
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

/** What the player has, as the widgets show it. Seconds. */
data class OnAir(val e: Listed, val playing: Boolean, val position: Double, val duration: Double)

/** How much of a widget there is room for. */
enum class Room { Cover, Line, Full }

/** The layout for a size in dp, and how many episodes of Up next fit below. */
fun room(width: Int, height: Int): Pair<Room, Int> = when {
    width < 200 -> Room.Cover to 0
    height < 130 -> Room.Line to 0
    else -> Room.Full to ((height - 164) / 48).coerceIn(0, 6)
}

/** The player on the home screen. It shows more the larger it is made. */
open class PlayerWidget : AppWidgetProvider() {
    override fun onUpdate(context: Context, manager: AppWidgetManager, ids: IntArray) = refresh(context)
    override fun onAppWidgetOptionsChanged(context: Context, manager: AppWidgetManager, id: Int, options: Bundle) = refresh(context)

    private fun refresh(context: Context) {
        val model = (context.applicationContext as SubCast).model
        val pending = goAsync()
        model.scope.launch { try { model.start.await(); model.drawWidgets() } finally { pending.finish() } }
    }
}

/** The same, but large from the start. */
class UpNextWidget : PlayerWidget()

val WIDGETS = listOf(PlayerWidget::class.java, UpNextWidget::class.java)

private fun rounded(from: Bitmap, side: Int, corner: Float): Bitmap {
    val small = from.scale(side, side)
    val new = createBitmap(side, side)
    val paint = Paint(Paint.ANTI_ALIAS_FLAG).apply { shader = BitmapShader(small, Shader.TileMode.CLAMP, Shader.TileMode.CLAMP) }
    Canvas(new).drawRoundRect(0f, 0f, side.toFloat(), side.toFloat(), corner, corner, paint)
    return new
}

suspend fun Model.drawWidgets() {
    val manager = AppWidgetManager.getInstance(app) ?: return
    val ids = WIDGETS.flatMap { manager.getAppWidgetIds(ComponentName(app, it)).asList() }
    if (ids.isEmpty()) return
    val e = onAir?.e ?: lastOrNext()
    val heard = e?.let { lists.listened[it.key] }
    val position = onAir?.position ?: heard?.takeIf { !it.finished }?.position ?: 0.0
    val duration = onAir?.duration ?: heard?.duration ?: e?.duration ?: 0.0
    val playing = onAir?.playing == true
    val next = lists.upNext.filter { it.key != e?.key }
    val dark = when (look) {
        Look.Dark -> true
        Look.Light -> false
        Look.Phone -> app.resources.configuration.uiMode and Configuration.UI_MODE_NIGHT_MASK == Configuration.UI_MODE_NIGHT_YES
    }
    val text = if (dark) 0xFFF3F4F6.toInt() else 0xFF15181D.toInt()
    val quiet = if (dark) 0xFFB4BBC6.toInt() else 0xFF454D59.toInt()
    val fill = accent.paint.fill.toArgb()
    val pictures = HashMap<Listed, Bitmap?>()
    suspend fun picture(of: Listed, side: Int): Bitmap? = pictures.getOrPut(of) {
        (art.load(Cover.OfEpisode(of.key)) ?: art.load(Cover.OfFeed(of.key.slug)))?.image?.asAndroidBitmap()
    }?.let { rounded(it, side, side * .12f) }

    fun press(what: String, of: Listed? = null) = PendingIntent.getBroadcast(app, 0, Intent(app, WidgetReceiver::class.java).setAction(what).apply { of?.let { with(it) } },
        PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT)
    val open = PendingIntent.getActivity(app, 2, Intent(app, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK), PendingIntent.FLAG_IMMUTABLE)

    suspend fun draw(width: Int, height: Int): RemoteViews {
        val (room, rows) = room(width, height)
        val v = RemoteViews(app.packageName, when (room) { Room.Cover -> R.layout.widget_cover; Room.Line -> R.layout.widget_line; Room.Full -> R.layout.widget_full })
        v.setInt(R.id.root, "setBackgroundResource", if (dark) R.drawable.widget_dark else R.drawable.widget_light)
        v.setOnClickPendingIntent(R.id.root, open)
        val cover = e?.let { picture(it, 240) }
        if (cover != null) v.setImageViewBitmap(R.id.cover, cover) else v.setImageViewResource(R.id.cover, R.mipmap.ic_launcher)
        v.setInt(R.id.circle, "setColorFilter", fill)
        v.setImageViewResource(R.id.play, if (playing) R.drawable.ic_pause else R.drawable.ic_play)
        v.setInt(R.id.play, "setColorFilter", accent.paint.on.toArgb())
        v.setContentDescription(R.id.press, if (playing) "Pause" else "Play")
        v.setOnClickPendingIntent(R.id.press, if (e == null) open else press(WidgetReceiver.TOGGLE))
        if (room == Room.Cover) return v
        v.setTextViewText(R.id.title, e?.title?.ifEmpty { "Untitled episode" } ?: "Nothing to play yet")
        v.setTextColor(R.id.title, text)
        v.setTextViewText(R.id.podcast, e?.podcast ?: "Choose something in SubCast")
        v.setTextColor(R.id.podcast, quiet)
        fun skip(button: Int, arrow: Int, number: Int, what: String, seconds: Int, name: String) {
            v.setInt(arrow, "setColorFilter", text)
            v.setTextViewText(number, "$seconds")
            v.setTextColor(number, text)
            v.setContentDescription(button, "$name $seconds seconds")
            v.setOnClickPendingIntent(button, press(what))
        }
        if (room == Room.Full) skip(R.id.back, R.id.back_arrow, R.id.back_seconds, WidgetReceiver.BACK, prefs.skipBack, "Back")
        skip(R.id.forward, R.id.forward_arrow, R.id.forward_seconds, WidgetReceiver.FORWARD, prefs.skipForward, "Forward")
        v.setProgressBar(R.id.progress, 1000, if (duration > 0) (position / duration * 1000).toInt().coerceIn(0, 1000) else 0, false)
        if (Build.VERSION.SDK_INT >= 31) v.setColorStateList(R.id.progress, "setProgressTintList", ColorStateList.valueOf(fill))
        if (room == Room.Line) return v
        val left = duration - position
        v.setTextViewText(R.id.left, if (e != null && left > 0 && duration > 0) "${length(left)} left" else "")
        v.setTextColor(R.id.left, quiet)
        v.removeAllViews(R.id.rows)
        for (n in next.take(rows)) {
            val row = RemoteViews(app.packageName, R.layout.widget_row)
            picture(n, 96)?.let { row.setImageViewBitmap(R.id.cover, it) }
            row.setTextViewText(R.id.title, n.title.ifEmpty { "Untitled episode" })
            row.setTextColor(R.id.title, text)
            row.setTextViewText(R.id.podcast, n.podcast)
            row.setTextColor(R.id.podcast, quiet)
            row.setOnClickPendingIntent(R.id.root, press(WidgetReceiver.PLAY, n))
            v.addView(R.id.rows, row)
        }
        v.setTextViewText(R.id.empty, if (rows > 0 && next.isEmpty()) "Up next is empty" else "")
        v.setTextColor(R.id.empty, quiet)
        return v
    }

    for (id in ids) {
        val o = manager.getAppWidgetOptions(id)
        val narrow = o.getInt(AppWidgetManager.OPTION_APPWIDGET_MIN_WIDTH)
        val wide = o.getInt(AppWidgetManager.OPTION_APPWIDGET_MAX_WIDTH)
        val low = o.getInt(AppWidgetManager.OPTION_APPWIDGET_MIN_HEIGHT)
        val high = o.getInt(AppWidgetManager.OPTION_APPWIDGET_MAX_HEIGHT)
        // Upright, a widget is narrow and high. On its side, it is wide and low.
        val views = if (narrow == 0 || high == 0) draw(300, 90) else {
            val upright = draw(narrow, high)
            if (wide == narrow && low == high || room(wide, low) == room(narrow, high)) upright else RemoteViews(draw(wide, low), upright)
        }
        runCatching { manager.updateAppWidget(id, views) }
    }
}

/** The buttons of the widgets. */
class WidgetReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        val model = (context.applicationContext as SubCast).model
        val pending = goAsync()
        model.scope.launch {
            try {
                model.start.await()
                when (intent.action) {
                    TOGGLE -> model.player.toggle()
                    BACK -> model.player.skip(-1)
                    FORWARD -> model.player.skip(1)
                    PLAY -> intent.episode()?.let { model.player.play(it) }
                }
                // Until the player has begun, or Android may end the app before that.
                delay(4_000)
                model.letGo()
            } finally {
                pending.finish()
            }
        }
    }

    companion object {
        const val TOGGLE = "app.subcast.TOGGLE"
        const val BACK = "app.subcast.BACK"
        const val FORWARD = "app.subcast.FORWARD"
        const val PLAY = "app.subcast.PLAY"
    }
}
