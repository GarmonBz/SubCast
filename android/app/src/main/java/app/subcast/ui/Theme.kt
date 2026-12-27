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
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.unit.em
import androidx.compose.ui.unit.sp
import app.subcast.Accent

/** The colours of the designs, which the Windows app uses too. */
class Palette(
    val bg: Color, val surface: Color, val raised: Color, val line: Color,
    val text: Color, val text2: Color, val text3: Color,
    val accent: Color, val onAccent: Color, val accentText: Color,
    val cut: Color, val ok: Color, val danger: Color, val dangerText: Color, val star: Color, val bookmark: Color, val place: Places,
)

/** An accent as a fill, what is written on it, and as text on a light page. */
class Paint(val fill: Color, val on: Color, val onLight: Color)

val Accent.paint get() = when (this) {
    Accent.Blue -> Paint(Color(0xFF62AAFF), Color(0xFF05182F), Color(0xFF1459B0))
    Accent.Green -> Paint(Color(0xFF5FD37E), Color(0xFF04220E), Color(0xFF17662F))
    Accent.Red -> Paint(Color(0xFFFF7B7B), Color(0xFF330407), Color(0xFFB41C2B))
    Accent.Purple -> Paint(Color(0xFFB993FF), Color(0xFF1C0840), Color(0xFF6D35C4))
}

/** Every place in the app has its own colour, as in the Windows app's menu. */
class Places(val discover: Color, val new: Color, val upNext: Color, val progress: Color, val server: Color, val sync: Color,
    val playlists: Color, val history: Color, val stats: Color, val files: Color)

private fun dark(a: Accent) = Palette(
    bg = Color(0xFF15181D), surface = Color(0xFF1C2026), raised = Color(0xFF272C34), line = Color(0xFF434B57),
    text = Color(0xFFF3F4F6), text2 = Color(0xFFB4BBC6), text3 = Color(0xFF8D96A4),
    accent = a.paint.fill, onAccent = a.paint.on, accentText = a.paint.fill,
    // Cuts are violet, which nobody could tell from a purple accent.
    cut = if (a == Accent.Purple) Accent.Blue.paint.fill else Color(0xFFBBA8FF), ok = Color(0xFF7CCB8B), danger = Color(0xFFD8433B), dangerText = Color(0xFFFF8F87), star = Color(0xFFFFD54A), bookmark = Color(0xFFF48FC6),
    place = Places(discover = Color(0xFF3FD0C0), new = if (a == Accent.Purple) Accent.Blue.paint.fill else Color(0xFFBBA8FF), upNext = Color(0xFF5CCBF2), progress = Color(0xFFFFA36E), server = Color(0xFF8FA2FF), sync = Color(0xFF5FD9A6),
        playlists = Color(0xFF7FD8E8), history = Color(0xFFE0B0FF), stats = Color(0xFFFFC28A), files = Color(0xFFA8D67A)),
)
private fun light(a: Accent) = Palette(
    bg = Color(0xFFF4F5F8), surface = Color.White, raised = Color(0xFFE6E9EF), line = Color(0xFFBCC3CE),
    text = Color(0xFF15181D), text2 = Color(0xFF454D59), text3 = Color(0xFF626B78),
    accent = a.paint.fill, onAccent = a.paint.on, accentText = a.paint.onLight,
    cut = if (a == Accent.Purple) Accent.Blue.paint.onLight else Color(0xFF6440C0), ok = Color(0xFF256B36), danger = Color(0xFFC2352E), dangerText = Color(0xFFB3261E), star = Color(0xFF8A6500), bookmark = Color(0xFFB0286E),
    place = Places(discover = Color(0xFF006B60), new = if (a == Accent.Purple) Accent.Blue.paint.onLight else Color(0xFF6440C0), upNext = Color(0xFF00658A), progress = Color(0xFF9A4500), server = Color(0xFF3F52C4), sync = Color(0xFF006C48),
        playlists = Color(0xFF0B6270), history = Color(0xFF7A2FA6), stats = Color(0xFF8F4E00), files = Color(0xFF3E6612)),
)

private val type = Typography().let { t ->
    t.copy(
        bodyLarge = t.bodyLarge.copy(letterSpacing = 0.sp),
        labelMedium = t.labelMedium.copy(letterSpacing = 0.sp),
    )
}

private val LocalPalette = staticCompositionLocalOf { dark(Accent.Blue) }
val colors: Palette @Composable get() = LocalPalette.current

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
    CompositionLocalProvider(LocalPalette provides p) {
        MaterialTheme(colorScheme = scheme, typography = type) {
            // Lines follow the size of the text, which the screens set themselves. Not in the typography,
            // because text fields animate between its styles and cannot mix em and sp.
            val text = LocalTextStyle.current.copy(lineHeight = 1.35.em)
            CompositionLocalProvider(LocalTextStyle provides text, content = content)
        }
    }
}
