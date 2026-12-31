package dev.emassey0135.lumenna.wear

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.unit.dp
import androidx.wear.compose.material3.MaterialTheme
import dev.emassey0135.lumenna.app.BoxLook
import dev.emassey0135.lumenna.app.Drawing
import dev.emassey0135.lumenna.colour

/**
 * The day as a narrow bar, where no more fits: each block in its colour along the time from the first
 * thing in the day to the last, and where now is. Kept from TalkBack, which has the rows.
 */
@Composable
fun DayBar(drawing: Drawing) {
    val blocks = drawing.boxes.filter { it.look == BoxLook.BLOCK }
    val ends = drawing.boxes.flatMap { listOf(it.top, it.top + it.height) } + listOfNotNull(drawing.now?.top)
    val from = ends.minOrNull() ?: return
    val length = ends.max() - from
    if (blocks.isEmpty() || length <= 0f) return
    val (plain, ground, now) = with(MaterialTheme.colorScheme) { Triple(primary, onSurfaceVariant.copy(alpha = 0.25f), error) }
    Canvas(Modifier.fillMaxWidth().height(14.dp).clearAndSetSemantics {}) {
        val round = CornerRadius(2.dp.toPx())
        val across = { share: Float -> (share - from) / length * size.width }
        drawRoundRect(ground, cornerRadius = CornerRadius(size.height / 2))
        blocks.forEach { box ->
            // What overlaps shares the bar's height, as it does the day's width.
            val wide = maxOf(across(box.top + box.height) - across(box.top) - 1.dp.toPx(), 2.dp.toPx())
            val colour = box.swatch?.colour(dark = true) ?: plain
            drawRoundRect(colour, Offset(across(box.top), box.left * size.height), Size(wide, box.width * size.height), round, alpha = if (box.faded) 0.5f else 1f)
        }
        drawing.now?.let { drawRect(now, Offset(across(it.top) - 1.dp.toPx(), 0f), Size(2.dp.toPx(), size.height)) }
    }
}
