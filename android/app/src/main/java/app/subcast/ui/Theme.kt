package app.subcast.ui

import androidx.compose.material3.LocalTextStyle
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Typography
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.remember
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.lerp
import androidx.compose.ui.graphics.toArgb
import androidx.compose.ui.unit.em
import androidx.compose.ui.unit.sp
import app.subcast.Accent
import app.subcast.Cover
import app.subcast.core.coverPaint

/** The colours of the designs, which the Windows app uses too. */
data class Palette(
    val dark: Boolean,
    val bg: Color, val surface: Color, val raised: Color, val line: Color,
    val text: Color, val text2: Color, val text3: Color,
    val accent: Color, val onAccent: Color, val accentText: Color,
    val cut: Color, val ok: Color, val danger: Color, val dangerText: Color, val star: Color, val bookmark: Color, val place: Places,
)

/** An accent as a fill, what is written on it, and as text on a light page. */
class Paint(val fill: Color, val on: Color, val onLight: Color)

val Accent.paint get() = when (this) {
    Accent.Blue -> Paint(Color(0xFF4A9AEB), Color(0xFF04162A), Color(0xFF1459B0))
    Accent.Green -> Paint(Color(0xFF45B068), Color(0xFF04220E), Color(0xFF17662F))
    Accent.Red -> Paint(Color(0xFFF0685F), Color(0xFF330407), Color(0xFFB41C2B))
    Accent.Purple -> Paint(Color(0xFFAC80EA), Color(0xFF1C0840), Color(0xFF6D35C4))
}

/** Every place in the app has its own colour, as in the Windows app's menu. */
class Places(val podcasts: Color, val discover: Color, val new: Color, val upNext: Color, val progress: Color, val server: Color, val sync: Color,
    val playlists: Color, val history: Color, val stats: Color, val files: Color, val publishers: Color)

private fun dark(a: Accent) = Palette(
    dark = true, bg = Color(0xFF15181D), surface = Color(0xFF1C2026), raised = Color(0xFF272C34), line = Color(0xFF434B57),
    text = Color(0xFFF3F4F6), text2 = Color(0xFFB4BBC6), text3 = Color(0xFF8D96A4),
    accent = a.paint.fill, onAccent = a.paint.on, accentText = a.paint.fill,
    // Cuts are violet, which nobody could tell from a purple accent.
    cut = if (a == Accent.Purple) Accent.Blue.paint.fill else Color(0xFFA97FE6), ok = Color(0xFF45B068), danger = Color(0xFFD8433B), dangerText = Color(0xFFF2685F), star = Color(0xFFF2BF30), bookmark = Color(0xFFD9568F),
    place = Places(podcasts = Color(0xFF4A9AEB), discover = Color(0xFF2BA898), new = Color(0xFF9A6BDB), upNext = Color(0xFF35A5CF), progress = Color(0xFFE0823A), server = Color(0xFF6A80E6), sync = Color(0xFF2FA876),
        playlists = Color(0xFFD9568F), history = Color(0xFF9A6BDB), stats = Color(0xFFE0823A), files = Color(0xFF7DAF3E), publishers = Color(0xFFE0823A)),
)
private fun light(a: Accent) = Palette(
    dark = false, bg = Color(0xFFF4F5F8), surface = Color.White, raised = Color(0xFFE6E9EF), line = Color(0xFFBCC3CE),
    text = Color(0xFF15181D), text2 = Color(0xFF454D59), text3 = Color(0xFF626B78),
    accent = a.paint.fill, onAccent = a.paint.on, accentText = a.paint.onLight,
    cut = if (a == Accent.Purple) Accent.Blue.paint.onLight else Color(0xFF6440C0), ok = Color(0xFF256B36), danger = Color(0xFFC2352E), dangerText = Color(0xFFB3261E), star = Color(0xFF8A6500), bookmark = Color(0xFFB0286E),
    place = Places(podcasts = Color(0xFF1459B0), discover = Color(0xFF006B60), new = Color(0xFF6440C0), upNext = Color(0xFF00658A), progress = Color(0xFF9A4500), server = Color(0xFF3F52C4), sync = Color(0xFF006C48),
        playlists = Color(0xFFA3195B), history = Color(0xFF6440C0), stats = Color(0xFF9A4500), files = Color(0xFF3E6612), publishers = Color(0xFF9A4500)),
)

private val type = Typography().let { t ->
    t.copy(
        bodyLarge = t.bodyLarge.copy(letterSpacing = 0.sp),
        labelMedium = t.labelMedium.copy(letterSpacing = 0.sp),
    )
}

private val LocalPalette = staticCompositionLocalOf { dark(Accent.Blue) }
val colors: Palette @Composable get() = LocalPalette.current

/** What a cover lends to the controls beside it. `rest` is what has not been heard yet, `back` the top of a page, `mark` the chapters. */
class CoverColors(val fill: Color, val on: Color, val ink: Color, val rest: Color, val back: Color, val mark: Color, val onMark: Color)

@Composable
fun paint(cover: Cover): CoverColors {
    val color = cover(cover)?.color
    // The listener's own accent, also where a cover has lent its colour to the page.
    val (accent, dark) = LocalAccent.current to colors.dark
    return remember(color, accent, dark) {
        val own = if (dark) accent.paint.fill else accent.paint.onLight
        val p = coverPaint(color, own.toArgb().toUInt() and 0xFFFFFFu, !dark)
        fun of(c: UInt) = Color(0xFF000000 or c.toLong())
        CoverColors(of(p.fill), of(p.on), of(p.ink), lerp(of(p.fill), if (dark) Color(0xFF6A7280) else Color(0xFF8A93A1), .82f), of(p.back),
            of(p.mark), of(p.onMark))
    }
}

/** Buttons and links in here have the colour of the cover. */
@Composable
fun Painted(cover: Cover, content: @Composable () -> Unit) {
    val p = paint(cover)
    val all = colors
    val own = remember(p, all) { all.copy(accent = p.fill, onAccent = p.on, accentText = p.ink) }
    CompositionLocalProvider(LocalPalette provides own, content = content)
}

/** A page that begins in the colour of its cover and ends in the usual background. */
@Composable
fun fade(cover: Cover): Brush {
    val (back, end) = paint(cover).back to colors.bg
    return remember(back, end) { Brush.verticalGradient(0f to back, .5f to lerp(back, end, .66f), 1f to end) }
}

private val LocalAccent = staticCompositionLocalOf { Accent.Blue }

@Composable
fun SubCastTheme(darkTheme: Boolean, accent: Accent, content: @Composable () -> Unit) {
    val p = remember(darkTheme, accent) { if (darkTheme) dark(accent) else light(accent) }
    val base = if (darkTheme) darkColorScheme() else lightColorScheme()
    val scheme = base.copy(
        secondary = p.text, primary = p.accentText, onPrimary = p.bg, primaryContainer = p.accent, onPrimaryContainer = p.onAccent,
        secondaryContainer = p.raised, onSecondaryContainer = p.text,
        background = p.bg, onBackground = p.text, surface = p.bg, onSurface = p.text,
        surfaceVariant = p.raised, onSurfaceVariant = p.text2, outline = p.line, outlineVariant = p.raised,
        surfaceContainerLowest = p.bg, surfaceContainerLow = p.surface, surfaceContainer = p.surface,
        surfaceContainerHigh = p.raised, surfaceContainerHighest = p.raised,
        error = p.dangerText, inverseSurface = p.text, inverseOnSurface = p.bg,
    )
    CompositionLocalProvider(LocalPalette provides p, LocalAccent provides accent) {
        MaterialTheme(colorScheme = scheme, typography = type) {
            // Lines follow the size of the text, which the screens set themselves. Not in the typography,
            // because text fields animate between its styles and cannot mix em and sp.
            val text = LocalTextStyle.current.copy(lineHeight = 1.35.em)
            CompositionLocalProvider(LocalTextStyle provides text, content = content)
        }
    }
}
