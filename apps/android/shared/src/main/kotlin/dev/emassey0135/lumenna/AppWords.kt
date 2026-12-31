package dev.emassey0135.lumenna

import dev.emassey0135.lumenna.app.ActingOn
import dev.emassey0135.lumenna.app.Action
import dev.emassey0135.lumenna.app.Choice
import dev.emassey0135.lumenna.app.Item
import dev.emassey0135.lumenna.app.Line
import dev.emassey0135.lumenna.app.ListView
import dev.emassey0135.lumenna.app.Offered
import dev.emassey0135.lumenna.app.Place
import dev.emassey0135.lumenna.app.ShellEvent
import dev.emassey0135.lumenna.app.SidebarEntry
import dev.emassey0135.lumenna.app.SidebarKind
import dev.emassey0135.lumenna.app.Side
import dev.emassey0135.lumenna.app.KeyCommand
import dev.emassey0135.lumenna.app.keyboardShortcuts
import dev.emassey0135.lumenna.app.foldState
import dev.emassey0135.lumenna.app.sidebarKey
import dev.emassey0135.lumenna.app.Capitals
import dev.emassey0135.lumenna.app.ShellWords
import dev.emassey0135.lumenna.app.ThisDevice
import dev.emassey0135.lumenna.app.shellWords
import dev.emassey0135.lumenna.app.Arrangement
import dev.emassey0135.lumenna.app.placeArrangement
import dev.emassey0135.lumenna.app.WatchKind

// What Android adds to the lines the core words (crates/app, through the turn's `lines`):
// what a tree control would report by itself, which a Compose list does not.

/** The shared keyboard table's commands by id (`keyboard_shortcuts()`), named in sentence case. */
val sharedCommands: Map<String, KeyCommand> by lazy { keyboardShortcuts().flatMap { it.commands }.associateBy { it.id } }

/**
 * A shared command's name, as every app's menus and keyboard help call it ("Undo", "Previous
 * day"): what a button doing the same is called here too.
 */
fun commandTitle(id: String): String = sharedCommands[id]?.title ?: id

/**
 * What this device is, as the core's sentences call it ("this phone") and pairing names it: the
 * watch's Application says so as its process starts, before anything is worded.
 */
@Volatile
var thisDevice: ThisDevice = ThisDevice.PHONE

/**
 * Every fixed word drawn here, the core's (`shell_words`): in sentence case, as Material and Wear
 * OS write, and as [thisDevice] calls itself.
 */
val appWords: ShellWords by lazy { shellWords(Capitals.SENTENCE, thisDevice) }

/** An action's name in this platform's capitals: sentence case, as Material and Wear OS write. */
val Action.name: String get() = sentence.ifEmpty { title }

/** A choice the app offers, as its [line] reads, with why it is offered. */
fun option(choice: Choice, line: Line): Option =
    Option(choice.id, line.title, line.detail, choice.depth.toInt(), choice.reason.orEmpty(), choice.swatch, line.level)

/** A choice that is a name and what tells it apart: a project in the details' picker. */
fun option(choice: Choice): Option =
    Option(choice.id, choice.title, choice.detail.orEmpty(), choice.depth.toInt(), choice.reason.orEmpty(), choice.swatch)

/** An action as a row offers it, in short: its name, in sentence case as the app words it here. */
val Offered.name: String get() = sentence.ifEmpty { title }

/** [item]'s actions in short: its places among the list's own ([ListView.offered]). */
fun ListView.offeredOf(item: Item): List<Offered> = item.actions.mapNotNull { offered.getOrNull(it.toInt()) }

/**
 * A row's actions, in short: each runs on [row] (a row of the place shown, or held in a list
 * beside the main one, [side]: the places, a reminder list, the devices, so the change lands
 * back there). The app puts the row in hand and runs its action whole as it has it now. One
 * that is [local] (a form this app opens itself) only puts the row in hand.
 */
fun AppModel.rowActions(row: String, actions: List<Offered>, local: (Offered) -> Boolean = { false }, side: Side? = null): List<RowAction> =
    actingOn(if (side != null) ActingOn.Held(side, row) else ActingOn.Row(row), actions, local)

/** The actions offered on what [on] names, in short: a row, the day, the details' task, a reminder list. */
fun AppModel.actingOn(on: ActingOn, actions: List<Offered>, local: (Offered) -> Boolean = { false }): List<RowAction> =
    actions.map { action ->
        RowAction(action.name, action.kind, action.destructive, action.primary) {
            if (!local(action)) {
                send(ShellEvent.ActOn(on, action))
            } else {
                when (on) {
                    is ActingOn.Row -> send(ShellEvent.Focus(on.field0))
                    is ActingOn.Held -> send(ShellEvent.Hold(on.field0, on.field1))
                    else -> {}
                }
            }
        }
    }

/** What a key does to [row], or to a row of the list beside the main one, [side]. */
class RowKeys(private val app: AppModel, private val row: String, private val side: Side?) {
    /**
     * A key of the core's table by its id ("delete"): what it does to the row is the core's
     * (`keys::runs`), which puts it in hand first. Naming the row and the key in one event, the
     * app runs it on that row or refuses it, never on whatever is in hand by then.
     */
    fun key(id: String) = app.send(ShellEvent.KeyOn(if (side != null) ActingOn.Held(side, row) else ActingOn.Row(row), id))
}

/** The keys on [row], or on a row held in [side]. */
fun AppModel.rowKeys(row: String, side: Side? = null): RowKeys = RowKeys(this, row, side)

/**
 * Everything a row says after its title: the core's line, then whether what is under it is
 * folded away, and the level where it changes from the row shown before, both in the core's
 * words, which folding keeps right. A tree control would say those two itself.
 */
fun spoken(line: Line?, expanded: Boolean?, level: String?): String =
    listOfNotNull(line?.detail?.ifEmpty { null }, expanded?.let(::foldState), level).joinToString(", ")

/** A list's rows not folded away, each with its line. */
fun shownRows(items: List<Item>, lines: List<Line>): List<Pair<Item, Line?>> =
    items.mapIndexed { index, item -> item to lines.getOrNull(index) }.filter { !it.first.hidden }

/** A list row's speech after its title. */
fun spoken(item: Item, line: Line?): String = spoken(line, item.row.expanded, item.level)

/** What identifies a place's row across a reload, as the app names its row in hand. */
fun placeKey(place: Place): String = sidebarKey(SidebarKind.Place(place))

/**
 * Whether this and [other] are one place: by the record they are of, whatever name each was read
 * with, so one renamed is the same place and two that share a name are not.
 */
infix fun Place?.isPlace(other: Place?): Boolean = when (this) {
    is Place.Project -> other is Place.Project && id == other.id
    is Place.Label -> other is Place.Label && id == other.id
    is Place.Filter -> other is Place.Filter && id == other.id
    is Place.Calendar -> other is Place.Calendar && id == other.id
    else -> this == other
}

/** One of the app's places as a row: its name, what is in it, and whether it is folded away. */
data class PlaceRow(
    val key: String,
    val entry: SidebarEntry,
    val title: String,
    val detail: String,
    val depth: Int,
    /** Folded away under a collapsed row above it. */
    val hidden: Boolean,
    /** For a row with something under it: whether that is shown, as its Collapse says. */
    val expanded: Boolean?,
    /** "level 2" where its level changes from the row shown before, in the core's words. */
    val level: String? = null,
)

/** The app's sidebar [entries] as rows, folded and their levels said as the app has them. */
fun placeRows(entries: List<SidebarEntry>): List<PlaceRow> = entries.map { entry ->
    PlaceRow(entry.key, entry, entry.title, entry.detail, entry.depth.toInt(), entry.hidden, entry.expanded, entry.level)
}

/**
 * Where a phone and a watch put the places, the core's (`place_arrangement`), from the view's
 * own [sidebar] in this app's capitals: the phone's tabs, Browse's rows and each group's screen,
 * and the watch's root list, Home as a Wear OS watch has it: one that syncs itself, so with Sync
 * now (the phone reads no root list). No screen here picks places out of the sidebar by kind.
 */
fun arrangement(sidebar: List<SidebarEntry>): Arrangement = placeArrangement(sidebar, WatchKind.SYNCS_ITSELF, Capitals.SENTENCE)
