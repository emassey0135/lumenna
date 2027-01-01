package dev.emassey0135.lumenna

import dev.emassey0135.lumenna.app.ComesBack
import dev.emassey0135.lumenna.app.ShellEvent
import androidx.activity.compose.BackHandler
import androidx.compose.foundation.focusGroup
import androidx.compose.foundation.text.BasicText
import androidx.compose.foundation.text.TextAutoSize
import androidx.compose.material3.LocalContentColor
import androidx.compose.material3.LocalTextStyle
import androidx.compose.ui.unit.sp
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.width
import dev.emassey0135.lumenna.app.Place
import dev.emassey0135.lumenna.app.Route
import dev.emassey0135.lumenna.app.linkLaunch
import dev.emassey0135.lumenna.app.routeId
import dev.emassey0135.lumenna.app.windowKeepsRow
import dev.emassey0135.lumenna.app.SidebarGroup
import dev.emassey0135.lumenna.app.TabKind
import androidx.compose.material3.NavigationRail
import androidx.compose.material3.NavigationRailItem
import androidx.compose.material3.VerticalDivider
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.saveable.rememberSaveableStateHolder
import androidx.compose.runtime.withFrameNanos
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.input.key.onKeyEvent
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.ArrowBack
import androidx.compose.material.icons.automirrored.filled.List
import androidx.compose.material.icons.filled.CheckCircle
import androidx.compose.material.icons.filled.DateRange
import androidx.compose.material.icons.filled.Settings
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.NavigationBar
import androidx.compose.material3.NavigationBarItem
import androidx.compose.material3.Scaffold
import androidx.compose.material3.SnackbarHost
import androidx.compose.material3.SnackbarHostState
import androidx.compose.material3.Text
import androidx.compose.material3.TopAppBar
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.Saver
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshots.SnapshotStateList
import androidx.compose.runtime.toMutableStateList
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.graphics.vector.addPathNodes
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.paneTitle
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.collectLatest

/** Somewhere to be: what a tab's back stack holds. */
sealed interface Screen {
    /**
     * The day planner: a reminder's block on its day, else today; [followed], the day the app
     * has just gone to itself (Upcoming's Show the day), which it keeps rather than opening today.
     */
    data class Day(val block: BlockOn? = null, val followed: Boolean = false) : Screen

    /** A place's tasks, as the app lists them: every open task, a project's, the trash. */
    data class Tasks(val place: dev.emassey0135.lumenna.app.Place = dev.emassey0135.lumenna.app.Place.Tasks) : Screen

    /** One task's details. */
    data class Task(val id: String) : Screen

    /** Adding a task in a line: the app's, starting with what the place adds. */
    data object QuickAdd : Screen

    /** The app's block form, while it has one open. */
    data object BlockForm : Screen

    /** Every place that is no tab of its own, and the groups: the core's arrangement. */
    data object Browse : Screen

    /** One group's places, opened from Browse: the project tree, the labels, the saved filters. */
    data class Group(val group: SidebarGroup) : Screen

    /** Every block series. */
    data object Blocks : Screen

    /** The settings pages. */
    data object Settings : Screen

    /** The paired devices and syncing. */
    data object Devices : Screen

    /** Pairing another device. */
    data object Pairing : Screen

    /** One of the core's pages of settings, by its id: Planning, General. */
    data class SettingsPage(val id: String) : Screen

    /** This device's backups. */
    data object Backups : Screen

    /** Export and import. */
    data object Export : Screen

    /** A task's or a block series' reminders: the app's list, while it has one open. */
    data object Reminders : Screen

    /** Reminders on this device: whether, and what Android allows them. */
    data object ReminderSettings : Screen

    /** Replan from Now or Plan the Day: the app's proposal, to accept in part, while it has one open. */
    data object Proposal : Screen
}

/** The tabs the app's own commands go to: Today's and Tasks', places of the core's tabs. */
private val TODAY = TabKind.Place(Place.Today)
private val TASKS = TabKind.Place(Place.Tasks)

/**
 * The tabs are the core's (`Arrangement.tabs`: which, in what order, and their titles), each its
 * own back stack, as on the iPhone. Its icon is Android's look for what it shows.
 */
private fun TabKind.icon(): ImageVector = when (this) {
    is TabKind.Place -> when (field0) {
        Place.Today -> Icons.Filled.DateRange
        Place.Tasks -> Icons.Filled.CheckCircle
        else -> Icons.AutoMirrored.Filled.List
    }
    TabKind.Browse -> Icons.AutoMirrored.Filled.List
    TabKind.Settings -> Icons.Filled.Settings
}

/** The screen a tab's stack starts on. */
private fun TabKind.root(): Screen = when (this) {
    is TabKind.Place -> Destination.At(field0).screen()
    TabKind.Browse -> Screen.Browse
    TabKind.Settings -> Screen.Settings
}

/** What a wide window's sidebar has chosen while this is shown, or null for one opened from there. */
private fun Screen.destination(): Destination? = when (this) {
    is Screen.Day -> Destination.At(Place.Today)
    is Screen.Tasks -> Destination.At(place)
    Screen.Blocks -> Destination.At(Place.Blocks)
    Screen.Settings -> Destination.Settings
    else -> null
}

/** The screen of [place], which the app went to itself: a day it shows is kept, where opening Today shows today. */
private fun went(place: Place): Screen = if (place == Place.Today) Screen.Day(followed = true) else Destination.At(place).screen()

/** Whether this screen draws the app's [place]. */
private fun Screen.shows(place: Place): Boolean = (destination() as? Destination.At)?.place isPlace place

/** The screens that are this app's own, by the text each is kept as while Android has the app closed. */
private val OWN = mapOf(
    "browse" to Screen.Browse,
    "devices" to Screen.Devices,
    "backups" to Screen.Backups,
    "export" to Screen.Export,
    "reminder-settings" to Screen.ReminderSettings,
)

/**
 * What this screen is kept as while Android has the app closed, or null for one that is there only
 * while the app has something open (quick add, a form, a proposal, a reminder list, pairing), which
 * goes with the app. A day is kept as today.
 */
private fun Screen.route(): Route? = when (this) {
    is Screen.Task -> Route.Task(id)
    is Screen.Group -> Route.Group(group)
    is Screen.SettingsPage -> Route.SettingsPage(id)
    Screen.Settings -> Route.Settings
    is Screen.Day, is Screen.Tasks, Screen.Blocks -> Route.Place((destination() as Destination.At).place)
    else -> OWN.entries.firstOrNull { it.value == this }?.let { Route.Shell(it.key) }
}

/** The screen [route] is, if it is still one of this app's. */
private fun screenOf(route: Route): Screen? = when (route) {
    is Route.Place -> Destination.At(route.field0).screen()
    is Route.Group -> Screen.Group(route.field0)
    is Route.Task -> Screen.Task(route.field0)
    Route.Settings -> Screen.Settings
    is Route.SettingsPage -> Screen.SettingsPage(route.field0)
    is Route.Shell -> OWN[route.field0]
}

/** What each tab, and a wide window's sidebar, has open: the screens over each other, the first beneath. */
private typealias Stacks = MutableMap<String, SnapshotStateList<Screen>>

/** [Stacks] as Android keeps them while it has the app closed ([kept]), one with nothing left to open as it starts. */
private fun stacksSaver(app: AppModel) = Saver<Stacks, HashMap<String, ArrayList<String>>>(
    save = { stacks -> stacks.mapValuesTo(HashMap()) { (_, stack) -> kept(stack) { it.route() } } },
    restore = { stacks ->
        stacks.mapValues { (_, routes) -> app.reopened(routes, ::screenOf) }.filterValues { it.isNotEmpty() }
            .mapValuesTo(mutableMapOf()) { (_, stack) -> stack.toMutableStateList() }
    },
)

/** The key of a wide window's own stack among [Stacks]. */
private const val WIDE = "wide"

/** What names a tab across a recreation: its place's key, else what it is. */
private fun TabKind.key(): String = when (this) {
    is TabKind.Place -> placeKey(field0)
    TabKind.Browse -> "browse"
    TabKind.Settings -> "settings"
}

/**
 * Going somewhere, and coming back, from one place in a tab's stack: [depth], or the top when
 * null. Side by side, the parent's pane and the child's each have one, so a row chosen in
 * the parent replaces the child beside it rather than stacking a third screen.
 */
class Navigator(private val stack: SnapshotStateList<Screen>, private val depth: Int? = null) {
    private val at: Int get() = depth ?: stack.lastIndex
    val current: Screen get() = stack[at]
    val canGoBack: Boolean get() = at > 0

    /** The screen on top of the stack: this one, or what was opened from it. */
    val top: Screen get() = stack.last()

    fun push(screen: Screen) {
        while (stack.size > at + 1) stack.removeAt(stack.lastIndex)
        stack.add(screen)
    }

    /** Leaves this screen, and whatever was opened from it. */
    fun back() {
        if (canGoBack) while (stack.size > at) stack.removeAt(stack.lastIndex)
    }
}

/** From this width the tabs are a rail at the side, as Material lays out a medium window. */
private val RailWidth = 600.dp

/**
 * From this width the places are a sidebar, and a screen opened from another shows beside
 * it: Material's expanded window.
 */
private val SplitWidth = 840.dp

/** The sidebar's width, as Material's navigation drawer's. */
private val SidebarWidth = 300.dp

@Composable
fun LumennaApp(
    core: Core,
    launched: StateFlow<Pair<Long, String>?>? = null,
    shortcuts: Shortcuts = remember { Shortcuts() },
    opened: StateFlow<Pair<Long, ReminderOpened>?>? = null,
) {
    // The tabs, the core's: what each shows, in order, and its title.
    val shownView by core.app.view.collectAsState()
    val sidebar = shownView?.sidebar.orEmpty()
    val tabs = remember(sidebar) { arrangement(sidebar).tabs }
    // The place its window was opened to show, which the app shows already, a tab of its own or inside
    // Browse; else today. A task kept in hand there has its details open beside it where there is room.
    val opens = remember(core) { core.opensOn?.let { core.app.view.value?.place } }
    val opensIn = opens?.let { place -> TabKind.Place(place).takeIf { kind -> tabs.any { it.kind == kind } } ?: TabKind.Browse }
    var tabKey by rememberSaveable { mutableStateOf((opensIn ?: TODAY).key()) }
    val stacks = rememberSaveable(saver = remember(core) { stacksSaver(core.app) }) {
        mutableMapOf<String, SnapshotStateList<Screen>>().apply {
            if (opens == null) return@apply
            val screen = went(opens)
            val task = core.app.view.value?.details?.task?.id?.takeIf { core.opensOn?.let(::windowKeepsRow) == true }
            this[WIDE] = listOfNotNull(screen, task?.let(Screen::Task)).toMutableStateList()
            this[opensIn!!.key()] = if (opensIn == TabKind.Browse) mutableStateListOf(Screen.Browse, screen) else mutableStateListOf(screen)
        }
    }
    fun stackOf(kind: TabKind) = stacks.getOrPut(kind.key()) { mutableStateListOf(kind.root()) }
    // A wide window's: the place the sidebar chose, and what was opened from it.
    val placeStack = remember(stacks) { stacks.getOrPut(WIDE) { mutableStateListOf(Screen.Day()) } }
    val destination = placeStack.first().destination() ?: Destination.At(Place.Today)
    val snackbar = remember { SnackbarHostState() }
    // Each screen keeps what it holds — its scroll, a half-typed filter — while another is
    // over it, or as it moves between panes.
    val saved = rememberSaveableStateHolder()
    // The moment proposals are made against: a test's, or now.
    val plannerNow = LocalPlannerNow.current
    LaunchedEffect(plannerNow) { core.app.send(ShellEvent.PlanFrom(plannerNow)) }
    // What this phone can do that settings depend on: it saves and picks files, keeps backups on
    // a schedule (in its own storage, `backUpIfDue`), and has no About of its own, so About is a
    // settings page.
    val windows = roomForWindows()
    fun able() = core.app.able(files = true, ownAbout = false, links = true, prints = true, draws = true, browser = ComesBack.TO_AN_ANDROID_APP, windows = windows)
    LaunchedEffect(core) { able() }
    // Whether there is room for another window is the one in front's to say.
    val inFront = androidx.compose.ui.platform.LocalWindowInfo.current.isWindowFocused
    LaunchedEffect(core, windows, inFront) { if (inFront) able() }
    val context = androidx.compose.ui.platform.LocalContext.current
    LaunchedEffect(core) { core.app.openings.collect { Outside.open(context, core, it) } }
    LaunchedEffect(core) { core.app.windows.collect { context.startActivity(Windows.intent(context, it)) } }

    // The core's sentence for each change, said politely: a snackbar is a live region, and
    // Material gives it the time the person's accessibility settings ask for. A newer one takes
    // the place of the one showing, which TalkBack has begun saying already: waiting for each in
    // turn, the last of a run was shown long after what it said was done.
    LaunchedEffect(core) {
        core.announcements.collectLatest { snackbar.showSnackbar(it) }
    }

    FilePicking(core) { CompositionLocalProvider(LocalShortcuts provides shortcuts) {
        BoxWithConstraints(Modifier.fillMaxSize().onKeyEvent { shortcuts.handle(it.nativeKeyEvent) }) {
            // Wide, the places are a sidebar, as on the desktop apps and the iPad; narrower,
            // the tabs are a rail, then a bar along the bottom.
            val wide = maxWidth >= SplitWidth
            val rail = !wide && maxWidth >= RailWidth
            // Turned, unfolded or resized across the two, what is shown is shown the other way,
            // with whatever is half typed in it.
            val layout = rememberSaveable { booleanArrayOf(wide) }
            val moving = remember { arrayOf(false) }
            if (layout[0] != wide) {
                layout[0] = wide
                moving[0] = true
                if (wide) {
                    val from = stackOf(tabs.firstOrNull { it.kind.key() == tabKey }?.kind ?: TODAY)
                    val at = from.indexOfFirst { it.destination() != null }
                    if (at >= 0) {
                        val shown = from.drop(at)
                        placeStack.clear()
                        placeStack.addAll(shown)
                    }
                } else {
                    val own = when (val from = destination) {
                        Destination.Settings -> TabKind.Settings
                        is Destination.At -> TabKind.Place(from.place).takeIf { kind -> tabs.any { it.kind == kind } }
                    }
                    tabKey = (own ?: TabKind.Browse).key()
                    stackOf(own ?: TabKind.Browse).apply {
                        clear()
                        if (own == null) add(Screen.Browse)
                        addAll(placeStack)
                    }
                }
            }
            LaunchedEffect(wide) {
                withFrameNanos {}
                withFrameNanos {}
                moving[0] = false
            }
            val tab = tabs.firstOrNull { it.kind.key() == tabKey }?.kind ?: TODAY
            val stack = if (wide) placeStack else stackOf(tab)

            /** The sidebar's [place], with [screens] opened from it. */
            fun show(place: Destination, vararg screens: Screen) {
                placeStack.clear()
                placeStack.add(place.screen())
                placeStack.addAll(screens)
            }

            // Where a place's action leads is the app's (made, merged, deleted): when the
            // app moves on from the place shown, the screen goes with it. A move made here shows
            // its place first, so it is not the app's to follow. A day shown from a list (Upcoming's
            // day or block) goes over the list rather than in its place, so Back comes back to it.
            val appPlace = shownView?.place
            var lastPlace by remember { mutableStateOf(appPlace) }
            // Where a command went, and a way in from outside (`ViewModel.went`), is shown from
            // whatever screen it was given.
            val went = shownView?.went ?: 0u
            var lastWent by remember { mutableStateOf(went) }
            var followedWent by remember { mutableStateOf(went) }
            LaunchedEffect(appPlace, went) {
                val was = lastPlace
                val gone = went != lastWent
                lastPlace = appPlace
                lastWent = went
                if (gone) return@LaunchedEffect
                if (appPlace == null || was == null || was isPlace appPlace) return@LaunchedEffect
                val to = Destination.At(appPlace)
                val day = appPlace == Place.Today
                val shown = went(appPlace)
                if (wide) {
                    if (placeStack.first().shows(was)) {
                        placeStack.clear()
                        placeStack.add(shown)
                    }
                } else {
                    val top = stack.lastOrNull()
                    if (top is Screen.Tasks && top.place isPlace was) {
                        if (day) stack.add(shown) else stack[stack.lastIndex] = shown
                    }
                }
            }

            /** A tab at its root, with [screens] opened on it; wide, the sidebar's place for it. */
            fun go(to: TabKind, vararg screens: Screen) {
                if (wide) {
                    if (to == TabKind.Settings) show(Destination.Settings, *screens)
                    else show(Destination.At((to as? TabKind.Place)?.field0 ?: Place.Tasks), *screens)
                    return
                }
                tabKey = to.key()
                stackOf(to).apply {
                    while (size > 1) removeAt(lastIndex)
                    // A day the app went to was the root's; this is today again.
                    if (first() != to.root()) this[0] = to.root()
                    addAll(screens)
                }
            }

            /**
             * [place], which the app went to itself, shown as its own tab, inside Browse, or chosen
             * in the sidebar. It is open already, so its screen does not open it again: opening
             * it closes the question it was gone to for (Energy Today's).
             */
            fun follow(place: Place, vararg screens: Screen) {
                val screen = went(place)
                if (wide) {
                    placeStack.clear()
                    placeStack.add(screen)
                    placeStack.addAll(screens)
                    return
                }
                val own = TabKind.Place(place).takeIf { kind -> tabs.any { it.kind == kind } }
                go(own ?: TabKind.Browse)
                val root = stackOf(own ?: TabKind.Browse)
                if (own == null) root.add(screen) else root[0] = screen
                root.addAll(screens)
            }

            /** The launch shortcut last done, for the details a search result's asks for. */
            val launching = remember { arrayOfNulls<String>(1) }

            LaunchedEffect(went) {
                val now = shownView?.takeIf { went != followedWent } ?: return@LaunchedEffect
                followedWent = went
                val place = now.place ?: return@LaunchedEffect
                // A task found by a search, over whichever place lists it. The details follow
                // the row in hand too, so those of any other going are not asked for.
                val task = now.details?.task?.id?.takeIf { launching[0] == "task:$it" }
                launching[0] = null
                when {
                    // Its line opened: quick add, over the tasks.
                    now.line != null -> go(TASKS, Screen.QuickAdd)
                    task != null -> follow(place, Screen.Task(task))
                    !stack.last().shows(place) -> follow(place)
                }
            }

            BackHandler(enabled = stack.size > 1) { Navigator(stack).back() }

            // A way in from outside the app (the icon's shortcuts, the Quick Settings tile, a
            // widget, a search result): the app does what it says, and the screens follow it.
            val launch = launched?.collectAsState()?.value
            val open = { id: String ->
                launching[0] = linkLaunch(id) ?: id
                Opened.launch(context, core, id)
            }
            LaunchedEffect(launch) { launch?.second?.let(open) }

            // A reminder's notification, tapped: its task, or its block's day; its Replan button, Replan from Now.
            val tapped = opened?.collectAsState()?.value
            LaunchedEffect(tapped) {
                when (val reminded = tapped?.second?.reminded) {
                    is Reminded.Task -> go(TASKS, Screen.Task(reminded.id))
                    is Reminded.Block -> reminded.on?.let { go(TODAY, Screen.Day(it)) } ?: go(TODAY)
                    is Reminded.Replan -> {
                        go(TODAY)
                        core.app.replan(reminded)
                    }
                    // The day's energy check-in: Today, its question asked by the app.
                    is Reminded.Launch -> open(reminded.id)
                    null -> {}
                }
            }

            // The commands any screen answers; a screen offering one of its own answers instead.
            Offer(Command.NEW_TASK) { go(TASKS, Screen.QuickAdd) }
            // On the day or the blocks shown, or today where the app goes for it: shown already, the
            // app goes nowhere, so a screen over it is left here.
            Offer(Command.NEW_BLOCK) {
                val place = core.app.view.value?.place
                if ((place == Place.Today || place == Place.Blocks) && !stack.last().shows(place)) follow(place)
                core.app.send(ShellEvent.Key("new-block"))
            }
            Offer(Command.FILTER) {
                go(TASKS)
                shortcuts.filterAsked.value = true
            }
            Offer(Command.UNDO) { core.app.send(ShellEvent.Key("undo")) }
            Offer(Command.REDO) { core.app.send(ShellEvent.Key("redo")) }
            // The app goes to each place, and asks on today what Energy today asks; the screens
            // follow it. How much of the running sitting is left is said from any screen.
            for (command in listOf(
                Command.GO_TODAY, Command.GO_UPCOMING, Command.GO_TASKS, Command.GO_BLOCKS, Command.GO_TRASH,
                Command.GO_HISTORY, Command.GO_REVIEW, Command.GO_REPORT, Command.GO_WEEKS, Command.GO_AHEAD, Command.ENERGY_TODAY, Command.TIME_LEFT, Command.PRINT,
            )) {
                androidx.compose.runtime.key(command) { Offer(command) { command.id?.let { core.app.send(ShellEvent.Key(it)) } } }
            }
            if (windows) Offer(Command.NEW_WINDOW) { core.app.send(ShellEvent.Key("new-window")) }
            Offer(Command.SETTINGS) { go(TabKind.Settings) }
            Offer(Command.SYNC_NOW) { core.app.syncNow() }

            // The app has one question open at a time, asked once over whatever is shown; a
            // task's form is its details.
            AppQuestions(core) { action ->
                val form = Screen.Task(action.target)
                // Beside its list, another task's details take the place of the one shown.
                if (stack.last() is Screen.Task) stack[stack.lastIndex] = form else stack.add(form)
            }
            HeldBackAsk()

            val split = wide && stack.size > 1
            // The tabs or the sidebar, then each pane shown: what F6 moves between, as on
            // Windows and GTK.
            val regions = remember { List(3) { FocusRequester() } }
            var inRegion by remember { mutableIntStateOf(-1) }
            val shownRegions = if (split) 3 else 2
            // Coming back to a pane lands on the row it was left on, not its first control.
            // Compose's own saveFocusedChild remembers only a pane's immediate child, which
            // gives focus to that child's first control.
            val panes = remember { List(3) { Pane() } }
            fun moveTo(index: Int) {
                val back = panes[index].row?.let { runCatching { it.requestFocus() }.isSuccess } == true
                if (!back) regions[index].tryFocus()
            }
            Offer(Command.NEXT_PANE) { moveTo((inRegion + 1).mod(shownRegions)) }
            Offer(Command.PREVIOUS_PANE) { moveTo((inRegion - 1).mod(shownRegions)) }
            // Whether a command is for the details shown, by where focus was last: alone on screen,
            // they are what is in front whatever has it.
            val inDetails = remember(split) { { !split || inRegion == 2 } }
            fun Modifier.region(index: Int) = onFocusChanged { if (it.hasFocus) inRegion = index }
                .focusRequester(regions[index])
                .focusGroup()

            val choose = { each: TabKind -> if (each == tab) go(each) else tabKey = each.key() }
            val changes by core.changes.collectAsState()

            Scaffold(
                snackbarHost = { SnackbarHost(snackbar) },
                bottomBar = {
                    if (!wide && !rail) {
                        NavigationBar(Modifier.region(0)) {
                            tabs.forEach { each ->
                                NavigationBarItem(
                                    selected = each.kind == tab,
                                    onClick = { choose(each.kind) },
                                    icon = { Icon(each.kind.icon(), contentDescription = null) },
                                    label = { TabLabel(each.title) },
                                )
                            }
                        }
                    }
                },
            ) { padding ->
                Row(Modifier.padding(padding).fillMaxSize()) {
                    if (wide) {
                        Sidebar(
                            core, destination, choose = { show(it) },
                            modifier = Modifier.width(SidebarWidth).fillMaxHeight().region(0),
                        )
                        VerticalDivider()
                    } else if (rail) {
                        NavigationRail(Modifier.region(0)) {
                            tabs.forEach { each ->
                                NavigationRailItem(
                                    selected = each.kind == tab,
                                    onClick = { choose(each.kind) },
                                    icon = { Icon(each.kind.icon(), contentDescription = null) },
                                    label = { TabLabel(each.title) },
                                )
                            }
                        }
                    }
                    @Composable
                    fun Pane(depth: Int, modifier: Modifier, region: Int) {
                        val screen = stack[depth]
                        Box(modifier.fillMaxHeight().region(region)) {
                            CompositionLocalProvider(LocalPane provides panes[region], LocalInDetails provides inDetails, LocalMoving provides { moving[0] }) {
                                // By its route, which a rename leaves as it was.
                                val key = screen.route()?.let(::routeId) ?: screen.toString()
                                saved.SaveableStateProvider("$depth $key") {
                                    Screens(core, Navigator(stack, depth), screen, changes)
                                }
                            }
                        }
                    }
                    if (split) {
                        Pane(stack.lastIndex - 1, Modifier.weight(2f), 1)
                        VerticalDivider()
                        Pane(stack.lastIndex, Modifier.weight(3f), 2)
                        // A screen opened beside its parent takes focus, as it would replacing
                        // it — unless it has already put focus in itself, as quick add does.
                        LaunchedEffect(stack.size, stack.last()) {
                            withFrameNanos {}
                            withFrameNanos {}
                            if (inRegion != 2) regions[2].tryFocus()
                        }
                    } else {
                        Pane(stack.lastIndex, Modifier.weight(1f), 1)
                    }
                }
            }
        }
    } }
}

/** One of the window's panes: the row focus was last on in it, for F6 to come back to. */
class Pane {
    var row: FocusRequester? = null
}

/**
 * Whether focus is in the task's details, so that a row's command pressed is theirs: beside a list,
 * only while it is in their pane.
 */
val LocalInDetails = staticCompositionLocalOf<() -> Boolean> { { true } }

/** The pane a screen is shown in. */
val LocalPane = staticCompositionLocalOf<Pane?> { null }

/**
 * A tab's name on one line, shrunk only as far as it must be to fit. At the largest font in
 * a small phone a four-tab bar has no room for "Settings" at full size, and wrapped, it broke
 * mid-word ("Setting", "s"). TalkBack reads the whole name either way.
 */
@Composable
private fun TabLabel(title: String) {
    val style = LocalTextStyle.current
    val colour = LocalContentColor.current
    BasicText(
        title,
        style = style.copy(color = colour),
        maxLines = 1,
        softWrap = false,
        autoSize = TextAutoSize.StepBased(minFontSize = 8.sp, maxFontSize = style.fontSize),
    )
}

/** Focus into what [this] is attached to, if it is shown. */
private fun FocusRequester.tryFocus() {
    runCatching { requestFocus() }
}

@Composable
private fun Screens(core: Core, navigator: Navigator, screen: Screen, changes: Long) {
    when (screen) {
        is Screen.Tasks -> TaskListScreen(core, navigator, screen)
        Screen.QuickAdd -> QuickAddScreen(core, navigator)
        is Screen.Task -> TaskDetailScreen(core, navigator, screen)
        is Screen.Day -> DayScreen(core, navigator, screen)
        Screen.BlockForm -> BlockFormScreen(core, navigator)
        Screen.Browse -> BrowseScreen(core, navigator)
        is Screen.Group -> GroupScreen(core, navigator, screen.group)
        Screen.Blocks -> BlocksScreen(core, navigator)
        Screen.Settings -> SettingsScreen(core, navigator)
        Screen.Devices -> DevicesScreen(core, navigator)
        Screen.Pairing -> PairingScreen(core, navigator)
        is Screen.SettingsPage -> SettingsPageScreen(core, navigator, screen.id)
        Screen.Backups -> BackupsScreen(core, navigator)
        Screen.Export -> ExportScreen(core, navigator)
        Screen.Reminders -> RemindersScreen(core, navigator)
        Screen.ReminderSettings -> ReminderSettingsScreen(core, navigator, changes)
        Screen.Proposal -> ProposalScreen(core, navigator)
    }
}

/**
 * A screen's frame: its title as a heading and the pane's name, a way back when there is one,
 * and its actions, all in the top bar, as on the iPhone. A place's are the core's ([screen]: New
 * task, the filter, the day's moves, Undo and Redo, in its order), icons while they fit and the
 * rest in the bar's overflow menu. A screen that is no place (a task's details, a form, settings)
 * has only its own [actions], after Undo and Redo, which the core lists for places alone.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun ScreenFrame(
    title: String,
    core: Core,
    navigator: Navigator,
    screen: ScreenButtons? = null,
    actions: @Composable RowScope.() -> Unit = {},
    content: @Composable ColumnScope.() -> Unit,
) {
    BoxWithConstraints {
        // The way back takes an icon's room from the actions.
        val room = iconRoom(if (navigator.canGoBack) maxWidth - 48.dp else maxWidth)
        Scaffold(
            // TalkBack says a new pane's title when it appears, as VoiceOver says a new screen's.
            modifier = Modifier.semantics { paneTitle = title },
            topBar = {
                TopAppBar(
                    title = { Text(title, Modifier.semantics { heading() }) },
                    navigationIcon = {
                        if (navigator.canGoBack) {
                            IconButton(onClick = navigator::back) {
                                Icon(Icons.AutoMirrored.Filled.ArrowBack, contentDescription = appWords.back)
                            }
                        }
                    },
                    actions = {
                        if (screen == null) {
                            IconButton(onClick = { core.app.send(ShellEvent.Key("undo")) }) {
                                Icon(Glyphs.undo, contentDescription = Command.UNDO.title)
                            }
                            IconButton(onClick = { core.app.send(ShellEvent.Key("redo")) }) {
                                Icon(Glyphs.redo, contentDescription = Command.REDO.title)
                            }
                        }
                        actions()
                        if (screen != null) ScreenActionButtons(core.app, screen, room)
                    },
                )
            },
        ) { padding ->
            androidx.compose.foundation.layout.Column(
                Modifier.padding(padding).fillMaxSize(),
                content = content,
            )
        }
    }
}

/** Icons the core Material set lacks, drawn from Material's own paths. */
object Glyphs {
    private fun glyph(name: String, data: String) = ImageVector.Builder(
        name = name, defaultWidth = 24.dp, defaultHeight = 24.dp, viewportWidth = 24f, viewportHeight = 24f,
    ).addPath(pathData = addPathNodes(data), fill = SolidColor(androidx.compose.ui.graphics.Color.Black)).build()

    val undo = glyph(
        "Undo",
        "M12.5,8c-2.65,0 -5.05,0.99 -6.9,2.6L2,7v9h9l-3.62,-3.62c1.39,-1.16 3.16,-1.88 5.12,-1.88 " +
            "3.54,0 6.55,2.31 7.6,5.5l2.37,-0.78C21.08,11.03 17.15,8 12.5,8z",
    )
    val circle = glyph(
        "Not done",
        "M12,2C6.48,2 2,6.48 2,12s4.48,10 10,10 10,-4.48 10,-10S17.52,2 12,2zM12,20c-4.42,0 -8,-3.58 " +
            "-8,-8s3.58,-8 8,-8 8,3.58 8,8 -3.58,8 -8,8z",
    )
    val today = glyph(
        "Today",
        "M19,3h-1L18,1h-2v2L8,3L8,1L6,1v2L5,3c-1.11,0 -1.99,0.9 -1.99,2L3,19c0,1.1 0.89,2 2,2h14c1.1,0 " +
            "2,-0.9 2,-2L21,5c0,-1.1 -0.9,-2 -2,-2zM19,19L5,19L5,8h14v11zM7,10h5v5L7,15z",
    )
    val redo = glyph(
        "Redo",
        "M18.4,10.6C16.55,8.99 14.15,8 11.5,8c-4.65,0 -8.58,3.03 -9.96,7.22L3.9,16c1.05,-3.19 " +
            "4.05,-5.5 7.6,-5.5 1.95,0 3.73,0.72 5.12,1.88L13,16h9V7l-3.6,3.6z",
    )
}

/**
 * A button's least height: 48dp, Android's minimum touch target. Material's text and outlined
 * buttons are 40dp, which the accessibility checks rightly flag.
 */
val Target: Modifier = Modifier.heightIn(min = 48.dp)

/** Quiet text, still above contrast: secondary lines and readbacks. */
@Composable
fun quiet() = MaterialTheme.colorScheme.onSurfaceVariant
