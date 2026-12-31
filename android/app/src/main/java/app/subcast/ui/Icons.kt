package app.subcast.ui

import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.StrokeJoin
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.graphics.vector.addPathNodes
import androidx.compose.ui.unit.dp

private fun icon(path: String, width: Float = 1.8f, filled: Boolean = false) =
    ImageVector.Builder(defaultWidth = 24.dp, defaultHeight = 24.dp, viewportWidth = 24f, viewportHeight = 24f)
        .addPath(
            addPathNodes(path),
            fill = if (filled) SolidColor(Color.White) else null,
            stroke = if (filled) null else SolidColor(Color.White),
            strokeLineWidth = width,
            strokeLineCap = StrokeCap.Round,
            strokeLineJoin = StrokeJoin.Round,
        )
        .build()

/** The same set as in the Windows app. */
object Icons {
    val Minus by lazy { icon("M5 12 H19") }
    val Add by lazy { icon("M12 5 V19 M5 12 H19") }
    val Less by lazy { icon("M5 12 H19") }
    val Bell by lazy { icon("M6.5 17 V11 A5.5 5.5 0 0 1 17.5 11 V17 L19.5 19 H4.5 Z M10.3 21.5 H13.7 M12 5.5 V3.5") }
    val BellFull by lazy { icon("M6.5 17 V11 A5.5 5.5 0 0 1 17.5 11 V17 L19.5 19 H4.5 Z M10.3 21.5 H13.7 V22 H10.3 Z M11.4 5.5 V3.3 H12.6 V5.5 Z", filled = true) }
    val Back by lazy { icon("M19 12 H5 M11 6 L5 12 L11 18") }
    val Back10 by lazy { icon("M4.5 12 A7.5 7.5 0 1 0 7 6.4 M6.5 2.5 V6.8 H10.8", width = 1.5f) }
    val Check by lazy { icon("M12 3.5 A8.5 8.5 0 1 1 11.99 3.5 Z M8 12.2 L11 15 L16 9.5") }
    val Close by lazy { icon("M6 6 L18 18 M18 6 L6 18") }
    val Compass by lazy { icon("M12 3.5 A8.5 8.5 0 1 1 11.99 3.5 Z M15.5 8.5 L13.5 13.5 L8.5 15.5 L10.5 10.5 Z") }
    val Down by lazy { icon("M6 9.5 L12 15.5 L18 9.5") }
    val Download by lazy { icon("M12 4 V15 M7 10.5 L12 15.5 L17 10.5 M5 20 H19") }
    val Sleep by lazy { icon("M19.5 14.2 A8 8 0 1 1 9.8 4.5 A6.3 6.3 0 0 0 19.5 14.2 Z") }
    val Forward30 by lazy { icon("M19.5 12 A7.5 7.5 0 1 1 17 6.4 M17.5 2.5 V6.8 H13.2", width = 1.5f) }
    val Last by lazy { icon("M4 6 H20 M4 12 H20 M4 18 H11 M17.5 15 V21 M14.8 18.4 L17.5 21 L20.2 18.4") }
    val New by lazy { icon("M12 3.5 L14 10 L20.5 12 L14 14 L12 20.5 L10 14 L3.5 12 L10 10 Z") }
    val Next by lazy { icon("M4 6 H11 M4 12 H20 M4 18 H20 M17.5 9 V3 M14.8 5.6 L17.5 3 L20.2 5.6") }
    val Pause by lazy { icon("M6.5 5 H10 V19 H6.5 Z M14 5 H17.5 V19 H14 Z", filled = true) }
    val Play by lazy { icon("M7 4.5 L19.5 12 L7 19.5 Z", filled = true) }
    val Podcasts by lazy { icon("M4 4 H10 V10 H4 Z M14 4 H20 V10 H14 Z M4 14 H10 V20 H4 Z M14 14 H20 V20 H14 Z") }
    val Progress by lazy { icon("M12 4 A8 8 0 1 1 4 12 M12 8 V12 L15 14") }
    val Queue by lazy { icon("M4 6 H20 M4 12 H20 M4 18 H13") }
    val Server by lazy { icon("M4 4.5 H20 V10.5 H4 Z M4 13.5 H20 V19.5 H4 Z M7.5 7.5 H8 M7.5 16.5 H8") }
    /** Podcasts straight from the publishers. */
    val Feed by lazy { icon("M5.5 18.5 H5.6 M5 12 A7 7 0 0 1 12 19 M5 5.5 A13.5 13.5 0 0 1 18.5 19") }
    val Sync by lazy { icon("M19.5 10 A8 8 0 0 0 5.6 7.2 L4 9 M4 4.5 V9 H8.5 M4.5 14 A8 8 0 0 0 18.4 16.8 L20 15 M20 19.5 V15 H15.5") }
    val Trash by lazy { icon("M4 6.5 H20 M9 6.5 V4 H15 V6.5 M6 6.5 L7 20 H17 L18 6.5 M10 10.5 V16.5 M14 10.5 V16.5") }
    val Up by lazy { icon("M6 14.5 L12 8.5 L18 14.5") }
    val Warning by lazy { icon("M12 4 L21 19.5 H3 Z M12 10 V14 M12 16.7 V16.9") }
    val Person by lazy { icon("M12 4 A4 4 0 1 1 11.99 4 Z M4.5 20 C4.5 16.5 8 14.5 12 14.5 C16 14.5 19.5 16.5 19.5 20") }
    val More by lazy { icon("M12 5.5 V5.6 M12 12 V12.1 M12 18.5 V18.6", width = 2.6f) }
    val Phone by lazy { icon("M7 3.5 H17 V20.5 H7 Z M11 17.5 H13") }
    val Search by lazy { icon("M10.5 4 A6.5 6.5 0 1 1 10.49 4 Z M15.5 15.5 L20 20") }
    val Tick by lazy { icon("M5 12.5 L10 17.5 L19 7") }
    val Right by lazy { icon("M9.5 6 L15.5 12 L9.5 18") }
    val Scissors by lazy { icon("M6.5 4.5 A2.3 2.3 0 1 1 6.49 4.5 Z M6.5 14.9 A2.3 2.3 0 1 1 6.49 14.9 Z M8.4 8.3 L20 16.5 M8.4 15.9 L20 7.5") }
    val Spectrum by lazy { icon("M4 19 H5.6 M4 14.4 H5.6 M4 9.8 H5.6 M8.8 19 H10.4 M8.8 14.4 H10.4 M8.8 9.8 H10.4 M8.8 5.2 H10.4 M13.6 19 H15.2 M13.6 14.4 H15.2 M18.4 19 H20 M18.4 14.4 H20 M18.4 9.8 H20", width = 2f) }
    val Archive by lazy { icon("M4 5 H20 V9 H4 Z M5.5 9 V19 H18.5 V9 M10 13 H14") }
    val Volume by lazy { icon("M4 9.5 V14.5 H7.5 L12 18.5 V5.5 L7.5 9.5 Z M15.5 9 C17 10.7 17 13.3 15.5 15 M18 6.5 C21 9.6 21 14.4 18 17.5") }
    val Unarchive by lazy { icon("M4 5 H20 V9 H4 Z M5.5 9 V19 H18.5 V9 M12 17 V12 M9.6 14.2 L12 11.8 L14.4 14.2") }
    val Bookmark by lazy { icon("M7 4 H17 V20 L12 15.5 L7 20 Z") }
    val Star by lazy { icon("M12 4 L14.5 9.2 L20.2 9.9 L16 13.8 L17.1 19.5 L12 16.7 L6.9 19.5 L8 13.8 L3.8 9.9 L9.5 9.2 Z") }
    val List by lazy { icon("M4 6 H4.1 M4 12 H4.1 M4 18 H4.1 M8.5 6 H20 M8.5 12 H20 M8.5 18 H20") }
    val Details by lazy { icon("M4 5 H20 V19 H4 Z M4 9.7 H20 M4 14.3 H20 M10 5 V19") }
    val Import by lazy { icon("M12 4 V14 M8 10.5 L12 14.5 L16 10.5 M4.5 14 V19.5 H19.5 V14") }
    val Export by lazy { icon("M12 14.5 V4 M8 8 L12 4 L16 8 M4.5 14 V19.5 H19.5 V14") }
    val Mic by lazy { icon("M12 3.5 C13.7 3.5 15 4.8 15 6.5 V11.5 C15 13.2 13.7 14.5 12 14.5 C10.3 14.5 9 13.2 9 11.5 V6.5 C9 4.8 10.3 3.5 12 3.5 Z M5.5 11.5 C5.5 15 8.4 17.5 12 17.5 C15.6 17.5 18.5 15 18.5 11.5 M12 17.5 V21") }
    val Link by lazy { icon("M10 14 L14 10 M9 8 L11.5 5.5 C13.4 3.6 16.6 3.6 18.5 5.5 C20.4 7.4 20.4 10.6 18.5 12.5 L16 15 M15 16 L12.5 18.5 C10.6 20.4 7.4 20.4 5.5 18.5 C3.6 16.6 3.6 13.4 5.5 11.5 L8 9") }
    val Select by lazy { icon("M4 4.5 H10 V10.5 H4 Z M5 16.5 L7 18.5 L10.5 14.5 M13.5 7.5 H20 M13.5 16.5 H20") }
    val TrashServer by lazy { icon("M3 6 H16 M7.5 6 V3.5 H11.5 V6 M4.5 6 L5.3 19.5 H9 M14.5 6 L14.2 9.5 M11.5 12 H22.5 V16.5 H11.5 Z M11.5 18 H22.5 V22.5 H11.5 Z M14 14.25 H14.1 M14 20.25 H14.1", width = 1.6f) }
    val StarFull by lazy { icon("M12 4 L14.5 9.2 L20.2 9.9 L16 13.8 L17.1 19.5 L12 16.7 L6.9 19.5 L8 13.8 L3.8 9.9 L9.5 9.2 Z", filled = true) }
    val Folder by lazy { icon("M3.5 5.5 H9.5 L11.5 8 H20.5 V19 H3.5 Z") }
    val Share by lazy { icon("M12 15 V3.5 M8 7 L12 3.5 L16 7 M7.5 10.5 H5.5 V20.5 H18.5 V10.5 H16.5") }
    val Order by lazy { icon("M8 5 V19 M4.8 8.2 L8 5 L11.2 8.2 M16 5 V19 M12.8 15.8 L16 19 L19.2 15.8") }
    val Playlist by lazy { icon("M4 6 H20 M4 11 H20 M4 16 H11 M15.5 13.5 V20 L21 16.7 Z") }
    val History by lazy { icon("M4.5 9 A8 8 0 1 1 4 12.5 M4 4.5 V9 H8.5 M12 8 V12.5 L15 14.5") }
    val Stats by lazy { icon("M5 20 V13 M12 20 V5 M19 20 V9") }
    val Settings by lazy { icon("M4 7 H12 M18 7 H20 M15 4.5 A2.5 2.5 0 1 0 15 9.5 A2.5 2.5 0 1 0 15 4.5 M4 17 H6 M12 17 H20 M9 14.5 A2.5 2.5 0 1 0 9 19.5 A2.5 2.5 0 1 0 9 14.5") }
    val File by lazy { icon("M6 3.5 H14 L18.5 8 V20.5 H6 Z M14 3.5 V8 H18.5 M10 16.5 A1.5 1.5 0 1 0 10 16.6 M11.5 16.5 V11.5 L14.5 12.5") }
    val ChapterBack by lazy { icon("M18 6 L10 12 L18 18 Z M6 6 H7.7 V18 H6 Z", filled = true) }
    val ChapterNext by lazy { icon("M6 6 L14 12 L6 18 Z M16.5 6 H18.2 V18 H16.5 Z", filled = true) }
}
