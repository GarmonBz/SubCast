package app.subcast.ui

import androidx.compose.animation.core.animate
import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.detectHorizontalDragGestures
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.dp
import kotlin.math.abs
import kotlin.math.roundToInt
import kotlinx.coroutines.launch

/** What happens when a row is pushed far enough to a side. */
class Swipe(val icon: ImageVector, val name: String, val tint: Color, val what: () -> Unit)

/** A row that can be pushed aside. The menu of an episode has the same actions, for whoever cannot swipe. */
@Composable
fun Swipeable(right: Swipe?, left: Swipe?, content: @Composable () -> Unit) {
    val scope = rememberCoroutineScope()
    val touch = LocalHapticFeedback.current
    val toRight by rememberUpdatedState(right)
    val toLeft by rememberUpdatedState(left)
    var x by remember { mutableFloatStateOf(0f) }
    val swipes = if (right == null && left == null) Modifier else Modifier.pointerInput(Unit) {
        val far = 96.dp.toPx()
        fun settle() { scope.launch { animate(x, 0f) { at, _ -> x = at } } }
        detectHorizontalDragGestures(onDragEnd = {
            val end = x
            settle()
            if (end >= far) toRight?.what?.invoke() else if (end <= -far) toLeft?.what?.invoke()
        }, onDragCancel = { settle() }) { change, by ->
            change.consume()
            val before = abs(x) >= far
            x = (x + by).coerceIn(if (toLeft == null) 0f else -far * 1.6f, if (toRight == null) 0f else far * 1.6f)
            // Can be felt from where on letting go does something.
            if (!before && abs(x) >= far) touch.performHapticFeedback(HapticFeedbackType.LongPress)
        }
    }
    Box(swipes) {
        val shown = if (x > 0) right else if (x < 0) left else null
        if (shown != null) Row(
            Modifier.matchParentSize().background(shown.tint.copy(alpha = .22f)).padding(horizontal = 20.dp),
            Arrangement.spacedBy(8.dp, if (x > 0) Alignment.Start else Alignment.End), Alignment.CenterVertically,
        ) {
            Icon(shown.icon, null, tint = shown.tint)
            Text(shown.name, color = colors.text, fontWeight = FontWeight.SemiBold)
        }
        Box(Modifier.offset { IntOffset(x.roundToInt(), 0) }.background(if (x == 0f) Color.Transparent else colors.bg)) { content() }
    }
}
