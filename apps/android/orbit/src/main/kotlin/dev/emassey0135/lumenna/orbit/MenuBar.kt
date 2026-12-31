package dev.emassey0135.lumenna.orbit

import dev.emassey0135.lumenna.app.LetteredItem
import dev.emassey0135.lumenna.app.LetteredMenu
import dev.emassey0135.lumenna.app.ActingOn
import dev.emassey0135.lumenna.app.ShellEvent
import dev.emassey0135.lumenna.app.settingsPageOf
import dev.emassey0135.lumenna.SettingsPages
import dev.emassey0135.orbit.ui.MenuItem

/**
 * The core's menu bar as it stands (`braille_menu_bar_on_row`, by `offered_now`) as Orbit's own
 * menus are, for the SDK's stack to open on the menu key ([dev.emassey0135.orbit.ui.MenuBar]): its
 * menus a list of submenus, the row in hand's actions first, then the screen's own, then File, Edit,
 * View, Task, Day and Help. An item's name is the core's, and a hot key's press is said after it on
 * the Speak. [hot] is what each hot key runs, from the whole bar; [run] runs an item.
 */
fun menuBarItems(
    bar: List<LetteredMenu>,
    withPress: (String, String?) -> String,
    hot: MutableMap<Char, () -> Unit>,
    run: (LetteredItem) -> Unit,
): List<MenuItem<() -> Unit>> = bar.map { menu ->
    MenuItem(menu.title, menu.letter.singleOrNull(), menu.items.map { item ->
        val letter = item.letter.singleOrNull()?.takeIf { item.hotKey }
        val running: () -> Unit = { run(item) }
        letter?.let { hot.putIfAbsent(it, running) }
        MenuItem(withPress(item.title, letter?.toString()), item.letter.singleOrNull(), value = running)
    })
}

/**
 * A command of the menu bar: what is this app's own to run (a screen action marked `shell`, a
 * heading's places, a settings page, leaving), else the core's `Key(id)`, sent as one of Home's own
 * actions' where the menu was opened [on] one, so that no row's command is run.
 */
fun Ui.runMenuCommand(id: String, on: ActingOn?) {
    view.screenActions.firstOrNull { it.id == id && it.shell }?.let {
        runScreenAction(it)
        return
    }
    when (id) {
        "filter" -> view.place?.let { push(FilterScreen(it)) } ?: refuse()
        "keyboard-help" -> push(KeyHelpScreen())
        "reminders-due" -> push(DueScreen())
        "about" -> push(AboutScreen())
        // A heading's places: Home, on the heading, unfolded, which the app shows.
        "projects", "labels", "filters", "calendars" -> {
            goHome()
            send(ShellEvent.Key(id))
        }
        "close-window", "quit" -> quit()
        // A command that opens a settings page (Devices, Export and Import, Restore from a Backup) is the core's to name.
        else -> settingsPageOf(id)?.let { openSettingsPage(it) } ?: send(if (on == ActingOn.ScreenAction) ShellEvent.KeyOn(on, id) else ShellEvent.Key(id))
    }
}

/** A settings page the menu bar names, over Settings; the devices page is the devices screen. */
private fun Ui.openSettingsPage(id: String) {
    val page = SettingsPages.of(id) ?: return refuse()
    if (page.devices) {
        push(DevicesScreen())
        return
    }
    push(SettingsScreen())
    push(PageScreen(page))
}
