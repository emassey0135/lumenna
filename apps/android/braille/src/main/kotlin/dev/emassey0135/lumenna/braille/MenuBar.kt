package dev.emassey0135.lumenna.braille

import dev.emassey0135.lumenna.app.CommandState
import dev.emassey0135.lumenna.app.LetteredMenu
import dev.emassey0135.lumenna.app.Offered
import dev.emassey0135.lumenna.app.ScreenAction

/** One menu of the core's braille menu bar, as it stands now. */
class BarMenu(val title: String, val letter: Char?, val items: List<BarItem>)

/** One item of it: a command by its [id], or in a row's menu the row's [action] to hand back. */
class BarItem(
    val id: String,
    val title: String,
    val letter: Char?,
    /** Whether its letter runs it from the screen under the menu too. */
    val hotKey: Boolean,
    /** Whether it asks something first. */
    val asks: Boolean,
    val action: Offered?,
)

/**
 * The core's menu bar ([bar]: `braille_menu_bar`, `braille_menu_bar_on_row`) as it stands: each
 * command by its name now and left out while it does not apply (`ViewModel::commands`,
 * `screen_actions`), as the devices' own menus leave theirs, and a menu left empty with it.
 */
fun menuBarNow(bar: List<LetteredMenu>, commands: List<CommandState>, actions: List<ScreenAction>): List<BarMenu> {
    val states = commands.associateBy { it.id }
    val screen = actions.associateBy { it.id }
    return bar.mapNotNull { menu ->
        val items = menu.items.mapNotNull { item ->
            val command = item.action == null
            if (command && (states[item.id]?.enabled == false || screen[item.id]?.enabled == false)) return@mapNotNull null
            val name = if (command) states[item.id]?.title?.ifEmpty { null } ?: screen[item.id]?.title else null
            BarItem(item.id, name ?: item.title, item.letter.singleOrNull(), item.hotKey && item.letter.isNotEmpty(), item.asks, item.action)
        }
        if (items.isEmpty()) null else BarMenu(menu.title, menu.letter.singleOrNull(), items)
    }
}
