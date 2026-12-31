package dev.emassey0135.lumenna

import android.content.Context
import android.view.accessibility.AccessibilityManager
import androidx.compose.foundation.ScrollState
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.awaitVerticalTouchSlopOrCancellation
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.gestures.verticalDrag
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.wrapContentHeight
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.VerticalDivider
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.input.pointer.PointerType
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.layout
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.testTag
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import dev.emassey0135.lumenna.app.BoxLook
import dev.emassey0135.lumenna.app.Drawing
import dev.emassey0135.lumenna.app.DrawnBox
import dev.emassey0135.lumenna.app.Grip
import dev.emassey0135.lumenna.app.ShellEvent
import dev.emassey0135.lumenna.app.dragged
import kotlin.math.roundToInt

/**
 * The [list] with what the core drew of the same rows (`ViewModel.drawing`): beside it where there
 * is room, over it where there is not, and the list alone where nothing is drawn. The drawing is a second
 * way to see the list and never to reach it, so TalkBack and the keyboard never find it. [actions] are a
 * row's, by its key, and [show] brings the row into view in the list.
 */
@Composable
fun WithTimeline(app: AppModel, drawing: Drawing?, actions: (String) -> List<RowAction>, show: (String) -> Unit, list: @Composable () -> Unit) {
    val explored = touchExplored()
    BoxWithConstraints(Modifier.fillMaxSize()) {
        // A week's columns need more room than a day.
        val beside = maxWidth >= if (drawing?.columns?.isNotEmpty() == true) 820.dp else 560.dp
        // Over a list with large text it would leave the list no room.
        val (wide, tall) = maxWidth to maxHeight
        val fits = beside || (maxHeight >= 300.dp && LocalDensity.current.fontScale < 1.6f)
        val shown = drawing?.takeIf { it.overTouchReader || (!explored && fits) }
        when {
            shown == null -> list()
            beside -> Row(Modifier.fillMaxSize()) {
                Box(Modifier.weight(1f).fillMaxHeight()) { list() }
                VerticalDivider()
                Timeline(app, shown, actions, show, Modifier.width(wide * if (shown.columns.isEmpty()) 0.5f else 0.65f).fillMaxHeight())
            }
            else -> Column(Modifier.fillMaxSize()) {
                Timeline(app, shown, actions, show, Modifier.fillMaxWidth().height(tall * 0.45f))
                HorizontalDivider()
                Box(Modifier.weight(1f).fillMaxWidth()) { list() }
            }
        }
    }
}

/** Whether the screen is explored by touch, as TalkBack has it, where what says nothing is in the way. */
@Composable
private fun touchExplored(): Boolean {
    val manager = LocalContext.current.getSystemService(Context.ACCESSIBILITY_SERVICE) as AccessibilityManager
    var explored by remember { mutableStateOf(manager.isTouchExplorationEnabled) }
    DisposableEffect(manager) {
        val listener = AccessibilityManager.TouchExplorationStateChangeListener { explored = it }
        manager.addTouchExplorationStateChangeListener(listener)
        onDispose { manager.removeTouchExplorationStateChangeListener(listener) }
    }
    return explored
}

/** What presses on the drawing do: the same for every part of it. */
private class Presses(val app: AppModel, val actions: (String) -> List<RowAction>, val show: (String) -> Unit)

@Composable
private fun Timeline(app: AppModel, drawing: Drawing, actions: (String) -> List<RowAction>, show: (String) -> Unit, modifier: Modifier) {
    val presses = Presses(app, actions, show)
    // The box being dragged, by its place, drawn in place of itself.
    var ghost by remember { mutableStateOf<Pair<Int, DrawnBox>?>(null) }
    val scroll = remember { ScrollState(0) }
    val style = MaterialTheme.typography.labelMedium
    val line = with(LocalDensity.current) { style.lineHeight.toDp() }
    androidx.compose.material3.ProvideTextStyle(style) {
        // Its margin is as wide as the widest mark; what stays as the rest scrolls has the same.
        val widest = drawing.marks.maxByOrNull { it.title.length }?.title
        val margin: @Composable () -> Unit = { if (widest != null) Text(widest, Modifier.padding(horizontal = 6.dp).height(0.dp), color = Color.Transparent, maxLines = 1) }
        Column(modifier.clearAndSetSemantics { testTag = "timeline" }) {
            if (drawing.columns.isNotEmpty() || drawing.bannerLines > 0u) {
                Row {
                    margin()
                    Column(Modifier.weight(1f)) {
                        if (drawing.columns.isNotEmpty()) Row {
                            drawing.columns.forEach { column ->
                                Text(
                                    column.title,
                                    Modifier.weight(1f).heldRing(column.held).standsFor(presses, column.key, column.held).padding(vertical = 3.dp),
                                    fontWeight = if (column.today) FontWeight.Bold else null,
                                    textAlign = TextAlign.Center, maxLines = 1, overflow = TextOverflow.Clip, softWrap = false,
                                )
                            }
                        }
                        if (drawing.bannerLines > 0u) Box(Modifier.fillMaxWidth().height(line * drawing.bannerLines.toInt() * 1.3f)) {
                            drawing.banner.forEach { box -> DrawnBoxView(box, Modifier.placed(box).standsFor(presses, box.key, box.held)) }
                        }
                    }
                }
                HorizontalDivider()
            }
            BoxWithConstraints(Modifier.weight(1f).fillMaxWidth()) {
                val height = maxOf(maxHeight, line * drawing.lines.toInt())
                val opens = with(LocalDensity.current) { (height * drawing.openAt).roundToPx() }
                // Another day opens where the core says; the same one stays where it was scrolled.
                LaunchedEffect(drawing.shows) { scroll.scrollTo(opens) }
                Row(Modifier.verticalScroll(scroll).height(height)) {
                    Box(Modifier.fillMaxHeight()) {
                        margin()
                        drawing.marks.forEach { mark ->
                            // Centred on its line, or under the top of what it numbers.
                            Text(
                                mark.title,
                                Modifier.align(Alignment.TopEnd).padding(horizontal = 6.dp).layout { measurable, given ->
                                    val drawn = measurable.measure(given.copy(minWidth = 0, minHeight = 0))
                                    layout(drawn.width, 0) { drawn.place(0, (mark.top * given.maxHeight).roundToInt() - if (mark.line) drawn.height / 2 else 0) }
                                },
                                color = quiet(), maxLines = 1,
                            )
                        }
                    }
                    Space(presses, drawing, ghost, { ghost = it }, scroll, Modifier.weight(1f))
                }
            }
        }
    }
}

/** What scrolls, less its margin: the lines of the hours and days, every box, and now. */
@Composable
private fun Space(presses: Presses, drawing: Drawing, ghost: Pair<Int, DrawnBox>?, setGhost: (Pair<Int, DrawnBox>?) -> Unit, scroll: ScrollState, modifier: Modifier) {
    val edge = quiet().copy(alpha = 0.3f)
    Box(modifier.fillMaxHeight()) {
        drawing.marks.filter { it.line }.forEach { Box(Modifier.at(0f, it.top, 1f, 0f).fillMaxWidth().height(1.dp).background(edge)) }
        drawing.columns.drop(1).forEach { Box(Modifier.at(it.left, 0f, 0f, 1f).width(1.dp).fillMaxHeight().background(edge)) }
        drawing.boxes.forEachIndexed { at, given ->
            key(at) {
                val drawn = ghost?.takeIf { it.first == at }?.second ?: given
                DrawnBoxView(
                    drawn,
                    Modifier.placed(drawn).drags(presses.app, drawing, given, scroll) { setGhost(it?.let { box -> at to box }) }.standsFor(presses, given.key, given.held),
                )
            }
        }
        drawing.now?.let { Box(Modifier.at(it.left, it.top, it.width, 0f).fillMaxWidth().height(2.dp).background(MaterialTheme.colorScheme.error)) }
    }
}

/** Put by shares of the space it is in: as wide and as tall as given, or as it is where that is none. */
private fun Modifier.at(left: Float, top: Float, width: Float, height: Float): Modifier = layout { measurable, space ->
    val wide = (width * space.maxWidth).roundToInt()
    val tall = (height * space.maxHeight).roundToInt()
    val drawn = measurable.measure(
        Constraints(wide, if (width > 0f) wide else space.maxWidth, tall, if (height > 0f) tall else space.maxHeight),
    )
    layout(space.maxWidth, space.maxHeight) { drawn.place((left * space.maxWidth).roundToInt(), (top * space.maxHeight).roundToInt()) }
}

private fun Modifier.placed(box: DrawnBox): Modifier = at(box.left, box.top, box.width, box.height)

/** What stands for the row in hand is ringed. */
@Composable
private fun Modifier.heldRing(held: Boolean): Modifier = if (held) border(3.dp, MaterialTheme.colorScheme.primary, RoundedCornerShape(4.dp)) else this

/**
 * What a press on what stands for the row [key] does: takes it in hand, and once it is, opens it, as its
 * Enter does; a long press gives its actions.
 */
@Composable
private fun Modifier.standsFor(presses: Presses, key: String, held: Boolean): Modifier {
    if (key.isEmpty()) return this
    var menu by remember(key) { mutableStateOf(false) }
    val now by rememberUpdatedState(held)
    if (menu) DropdownMenu(expanded = true, onDismissRequest = { menu = false }) {
        presses.actions(key).forEach { action ->
            DropdownMenuItem(
                text = { Text(action.name, color = if (action.destructive) MaterialTheme.colorScheme.error else Color.Unspecified) },
                onClick = {
                    menu = false
                    action.run()
                },
            )
        }
    }
    return pointerInput(key) {
        detectTapGestures(onLongPress = { menu = true }) {
            if (now) {
                presses.app.rowKeys(key).key("open")
            } else {
                presses.app.send(ShellEvent.Focus(key))
                presses.show(key)
            }
        }
    }
}

/**
 * Drags the block [given] is to another time, or by its end to another length, drawn meanwhile as [show]
 * is given it. A finger drags only one whose row is in hand, or it could not scroll over the rest.
 */
@Composable
private fun Modifier.drags(app: AppModel, drawing: Drawing, given: DrawnBox, scroll: ScrollState, show: (DrawnBox?) -> Unit): Modifier {
    if (!given.moves && !given.stretches) return this
    val now by rememberUpdatedState(given)
    val draw by rememberUpdatedState(show)
    val clock by rememberUpdatedState(drawing.twelveHour)
    return pointerInput(given.block) {
        awaitEachGesture {
            val down = awaitFirstDown(requireUnconsumed = false)
            val box = now
            if (down.type == PointerType.Touch && !box.taken) return@awaitEachGesture
            val whole = size.height / box.height
            val grip = if (box.stretches && down.position.y > size.height - minOf(16.dp.toPx(), size.height / 3f)) Grip.END else Grip.WHOLE
            if (if (grip == Grip.END) !box.stretches else !box.moves) return@awaitEachGesture
            // How far the pointer went by the page, which this moves on as it is drawn elsewhere.
            var by = 0f
            var moved = box
            val edge = 32.dp.toPx()
            val follow = { change: Float ->
                by += change
                // Near an edge it scrolls on, and the block with it.
                val at = box.top * whole + down.position.y + by - scroll.value
                if (at > scroll.viewportSize - edge) by += scroll.dispatchRawDelta(edge / 4)
                if (at < edge) by += scroll.dispatchRawDelta(-edge / 4)
                moved = dragged(box, grip, by / whole, clock)
                draw(moved)
            }
            val slop = awaitVerticalTouchSlopOrCancellation(down.id) { change, _ ->
                change.consume()
                follow(change.position.y - down.position.y)
            } ?: return@awaitEachGesture
            val finished = verticalDrag(slop.id) { change ->
                // Where it is drawn moves with it, so what its own place says is what is left to go.
                follow(change.position.y - change.previousPosition.y)
                change.consume()
            }
            draw(null)
            val block = moved.block
            if (finished && block != null) app.send(ShellEvent.MoveBlock(block, grip, moved.start, moved.end))
        }
    }
}

/**
 * One box: a block filled lightly in its colour with a bar of it at the start, the way there faint, a day
 * or a month of a grid by its edges.
 */
@Composable
private fun DrawnBoxView(box: DrawnBox, modifier: Modifier) {
    val colour = box.swatch?.colour(isSystemInDarkTheme()) ?: quiet()
    val round = RoundedCornerShape(4.dp)
    val looks = when (box.look) {
        BoxLook.BLOCK -> modifier.padding(0.5.dp).background(colour.copy(alpha = if (box.faded) 0.1f else 0.22f), round)
        BoxLook.CELL -> modifier.border(if (box.today) 2.dp else Dp.Hairline, quiet().copy(alpha = if (box.today) 1f else 0.3f))
        else -> modifier
    }
    Box(looks.heldRing(box.held).clipToBounds()) {
        when (box.look) {
            BoxLook.BLOCK -> Spacer(Modifier.width(4.dp).fillMaxHeight().background(colour))
            BoxLook.TRAVEL -> Spacer(Modifier.width(2.dp).fillMaxHeight().background(colour.copy(alpha = 0.5f)))
            else -> {}
        }
        if (box.look != BoxLook.FREE && box.look != BoxLook.TRAVEL) Words(box)
    }
}

@Composable
private fun BoxScope.Words(box: DrawnBox) {
    val colour = if (box.faded) quiet() else MaterialTheme.colorScheme.onSurface
    val start = if (box.look == BoxLook.BLOCK) 8.dp else 4.dp
    // What does not fit is cut off, never squeezed.
    Column(Modifier.matchParentSize().wrapContentHeight(Alignment.Top, unbounded = true).padding(start = start, end = 2.dp, top = 1.dp)) {
        Said(box.title, box.emoji, colour, if (box.look == BoxLook.TASK) null else FontWeight.SemiBold)
        if (box.detail.isNotEmpty()) Said(box.detail, null, colour)
        box.lines.forEach { line ->
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(3.dp)) {
                line.swatch?.let { Spacer(Modifier.size(6.dp).background(it.colour(isSystemInDarkTheme()), CircleShape)) }
                Said(line.text, line.emoji, colour)
            }
        }
    }
}

@Composable
private fun Said(text: String, emoji: String?, colour: Color, weight: FontWeight? = null) {
    Text(withEmoji(emoji, text), color = colour, fontWeight = weight, maxLines = 1, softWrap = false)
}
