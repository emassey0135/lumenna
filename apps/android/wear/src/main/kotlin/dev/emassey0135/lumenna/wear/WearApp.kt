package dev.emassey0135.lumenna.wear

import dev.emassey0135.lumenna.appWords
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.size
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.Saver
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.hideFromAccessibility
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import androidx.navigation.NavHostController
import androidx.wear.compose.material3.AlertDialog
import androidx.wear.compose.material3.AlertDialogDefaults
import androidx.wear.compose.material3.AppScaffold
import androidx.wear.compose.material3.Icon
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.graphics.vector.addPathNodes
import androidx.wear.compose.material3.Text
import androidx.wear.compose.navigation.SwipeDismissableNavHost
import androidx.wear.compose.navigation.composable
import androidx.wear.compose.navigation.rememberSwipeDismissableNavController
import dev.emassey0135.lumenna.Option
import dev.emassey0135.lumenna.AppModel
import dev.emassey0135.lumenna.Core
import dev.emassey0135.lumenna.isPlace
import dev.emassey0135.lumenna.kept
import dev.emassey0135.lumenna.reopened
import dev.emassey0135.lumenna.app.Route
import dev.emassey0135.lumenna.Reminded
import dev.emassey0135.lumenna.Said
import dev.emassey0135.lumenna.replan
import dev.emassey0135.lumenna.sayInTurn
import dev.emassey0135.lumenna.app.Place
import androidx.compose.runtime.rememberCoroutineScope
import java.util.UUID
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

/** What can be shown: each screen of the app, and each list of choices it offers. */
sealed interface Screen {
    data object Places : Screen
    data class Tasks(val place: Place) : Screen
    /** The day planner: a reminder's block on its day, in hand, else the day the app shows. */
    data class Day(val block: dev.emassey0135.lumenna.BlockOn? = null) : Screen
    data object Blocks : Screen
    data class Task(val id: String) : Screen
    /** Quick add: the app's line. */
    data object AddTask : Screen
    /** The app's block form, while it has one open. */
    data object BlockForm : Screen
    data object Settings : Screen
    /** One of the core's pages of settings, by its id: Planning, Backups, General, About. */
    data class SettingsPage(val id: String) : Screen
    data object Devices : Screen
    /** A task's or a block series' reminders: the app's list, while it has one open. */
    data object Reminders : Screen
    /** Reminders on this watch. */
    data object ReminderSettings : Screen
    /** Replan from Now or Plan the Day: the app's proposal, to accept in part, while it has one open. */
    data object Proposal : Screen
    /**
     * A list to choose one from: an action, a project, a task, a length. Left without a choice,
     * [cancelled] says so.
     */
    data class Choose(
        val title: String,
        val message: String?,
        val choices: List<Option>,
        val chosen: (Option) -> Unit,
        val cancelled: () -> Unit = {},
    ) : Screen {
        var answered = false
    }
}

/** The screens that are this app's own, by the text each is kept as while Wear OS has the app closed. */
private val OWN = mapOf("devices" to Screen.Devices, "reminder-settings" to Screen.ReminderSettings)

/**
 * What this screen is kept as while Wear OS has the app closed, or null for one that is there only
 * while the app has something open (quick add, a form, a proposal, a reminder list, a question's
 * choices), which goes with the app. A day is kept as today.
 */
private fun Screen.route(): Route? = when (this) {
    is Screen.Day -> Route.Place(Place.Today)
    is Screen.Tasks -> Route.Place(place)
    Screen.Blocks -> Route.Place(Place.Blocks)
    is Screen.Task -> Route.Task(id)
    Screen.Settings -> Route.Settings
    is Screen.SettingsPage -> Route.SettingsPage(id)
    else -> OWN.entries.firstOrNull { it.value == this }?.let { Route.Shell(it.key) }
}

/** The screen [route] is, if it is still one of this app's. */
private fun screenOf(route: Route): Screen? = when (route) {
    is Route.Place -> placeScreen(route.field0)
    is Route.Task -> Screen.Task(route.field0)
    Route.Settings -> Screen.Settings
    is Route.SettingsPage -> Screen.SettingsPage(route.field0)
    is Route.Shell -> OWN[route.field0]
    // The root list has every group's places on it.
    is Route.Group -> null
}

/**
 * Opens screens over the one before, as swiping right closes each: Wear's own navigation, by
 * route, with each route standing for the screen opened under it ([opened], the first opened first).
 */
class Navigator private constructor(private val controller: NavHostController, private val opened: MutableMap<String, Screen>) {
    constructor(controller: NavHostController) : this(controller, linkedMapOf())

    fun open(screen: Screen) {
        // Never one that a stack kept from before Wear OS closed the screens still holds.
        val route = "screen/${UUID.randomUUID()}"
        opened[route] = screen
        controller.navigate(route)
    }

    /**
     * Back to the last screen that is still there, when the stack is one Wear OS kept while it had
     * the screens closed: the rest of its routes name nothing now, and each would show the places
     * over again.
     */
    fun settle() {
        while (true) {
            val route = controller.currentBackStackEntry?.arguments?.getString("n")?.let { "screen/$it" } ?: return
            if (route in opened || !controller.popBackStack()) return
        }
    }

    /** Back to the screen before. */
    fun back() {
        controller.popBackStack()
    }

    /** This screen in place of the one shown. */
    fun replace(screen: Screen) {
        back()
        open(screen)
    }

    /** The screen shown now. */
    fun current(): Screen = screen(controller.currentBackStackEntry?.arguments?.getString("n")?.let { "screen/$it" })

    /** A screen gone from the back stack for good, by back or a swipe: nothing will show it again. */
    fun forget(route: String) {
        opened.remove(route)
    }

    /** Offers `choices`; `chosen` runs once the list has closed, `cancelled` if it closed without one. */
    fun choose(title: String, choices: List<Option>, message: String? = null, cancelled: () -> Unit = {}, chosen: (Option) -> Unit) {
        lateinit var screen: Screen.Choose
        screen = Screen.Choose(title, message, choices, { choice ->
            screen.answered = true
            back()
            chosen(choice)
        }, cancelled)
        open(screen)
    }

    /** Offers a row's actions as a list, for a long press. */
    fun actions(title: String, actions: List<dev.emassey0135.lumenna.RowAction>) {
        choose(title, actions.mapIndexed { index, action -> Option(index.toString(), action.name) }) { chosen ->
            actions[chosen.key.toInt()].run()
        }
    }

    fun screen(route: String?): Screen = route?.let { opened[it] } ?: Screen.Places

    /** The confirmation being asked, shown as Wear's own AlertDialog over the screen. */
    var confirming by mutableStateOf<Confirming?>(null)
        private set

    /** Asks [title] before something that cannot be taken back; [yes] runs once confirmed, [dismissed] if not. */
    fun confirm(title: String, message: String, yes: String, dismissed: () -> Unit = {}, confirmed: () -> Unit) {
        confirming = Confirming(title, message, yes, confirmed, dismissed)
    }

    fun answered() {
        confirming = null
    }

    companion object {
        /**
         * The screens open as Wear OS keeps them while it has the app closed ([kept]), each beside
         * the route [controller] keeps for it itself.
         */
        fun saver(controller: NavHostController, app: AppModel) = Saver<Navigator, ArrayList<ArrayList<String>>>(
            save = { arrayListOf(ArrayList(it.opened.keys), kept(it.opened.values) { screen -> screen.route() }) },
            restore = { (routes, screens) -> Navigator(controller, routes.zip(app.reopened(screens, ::screenOf)).toMap(linkedMapOf())) },
        )
    }
}

/** A question before something that cannot be taken back: the core's title, message and button. */
data class Confirming(val title: String, val message: String, val yes: String, val confirmed: () -> Unit, val dismissed: () -> Unit = {})

/**
 * Wear OS's own confirmation: the question, the message, then a confirm and a dismiss button.
 * Each button is named in words, the confirm one by the core's ("Delete label"): the
 * platform's icons alone say only "Confirm" and "Dismiss".
 */
@Composable
private fun Confirmation(navigator: Navigator) {
    val asked = navigator.confirming
    val dismissed = {
        navigator.answered()
        asked?.dismissed?.invoke()
        Unit
    }
    AskDialog(asked != null, asked?.title.orEmpty(), asked?.message, asked?.yes, dev.emassey0135.lumenna.appWords.quickAdd.cancel, dismissed, no = dismissed) {
        navigator.answered()
        asked?.confirmed?.invoke()
    }
}

/** Wear OS's AlertDialog asking [title] and [message], its two buttons named in words; [closed] is a swipe or back. */
@Composable
internal fun AskDialog(
    visible: Boolean, title: String, message: String?, yesName: String?, noName: String,
    closed: () -> Unit, no: () -> Unit, yes: () -> Unit,
) = AlertDialog(
    visible = visible,
    onDismissRequest = closed,
    title = { Text(title) },
    text = message?.takeIf { it.isNotEmpty() }?.let { { Text(it) } },
    confirmButton = { AlertDialogDefaults.ConfirmButton(onClick = yes) { Icon(glyph(CHECK), contentDescription = yesName) } },
    dismissButton = { AlertDialogDefaults.DismissButton(onClick = no) { Icon(glyph(CLOSE), contentDescription = noName) } },
)

private const val CHECK = "M9,16.17L4.83,12l-1.42,1.41L9,19 21,7l-1.41,-1.41z"
private const val CLOSE = "M19,6.41L17.59,5 12,10.59 6.41,5 5,6.41 10.59,12 5,17.59 6.41,19 12,13.41 17.59,19 19,17.59 13.41,12z"

/** One of Material's icon paths, drawn in the button's own colour. */
private fun glyph(path: String) = ImageVector.Builder(
    defaultWidth = 24.dp, defaultHeight = 24.dp, viewportWidth = 24f, viewportHeight = 24f,
).addPath(pathData = addPathNodes(path), fill = SolidColor(Color.Black)).build()

@Composable
fun WearApp(
    core: Core,
    entry: TextEntry? = null,
    opened: kotlinx.coroutines.flow.StateFlow<Pair<Long, dev.emassey0135.lumenna.ReminderOpened>?>? = null,
    launched: kotlinx.coroutines.flow.StateFlow<Pair<Long, String>?>? = null,
) {
    val controller = rememberSwipeDismissableNavController()
    val navigator = rememberSaveable(controller, saver = Navigator.saver(controller, core.app)) { Navigator(controller) }
    LaunchedEffect(navigator) { navigator.settle() }
    // A reminder's notification, tapped: its task, or its block on its day, in hand, as the
    // phone opens it.
    val tapped = opened?.collectAsState()?.value
    LaunchedEffect(tapped) {
        when (val reminded = tapped?.second?.reminded) {
            is Reminded.Task -> navigator.open(Screen.Task(reminded.id))
            is Reminded.Block -> navigator.open(Screen.Day(reminded.on))
            is Reminded.Replan -> core.app.replan(reminded)
            // The day's energy check-in: the app goes to today and asks its question (`Follow`).
            is Reminded.Launch -> core.app.send(dev.emassey0135.lumenna.app.ShellEvent.Launch(reminded.id))
            null -> {}
        }
    }
    // A way in from outside the app (the tile, a complication): the app does what it says, and
    // the screens follow it there (`Follow`).
    val launch = launched?.collectAsState()?.value
    LaunchedEffect(launch) { launch?.second?.let { core.app.send(dev.emassey0135.lumenna.app.ShellEvent.Launch(it)) } }
    val changes by core.changes.collectAsState()
    // The moment proposals are made against: a test's, or now.
    val plannerNow = dev.emassey0135.lumenna.LocalPlannerNow.current
    LaunchedEffect(plannerNow) { core.app.send(dev.emassey0135.lumenna.app.ShellEvent.PlanFrom(plannerNow)) }
    // What this watch can do that settings depend on: no file to save or pick, so no Export and
    // Import; backups kept on a schedule in its own storage (`backUpIfDue`), with Back up now; and
    // no About of its own, so About is a settings page.
    LaunchedEffect(core) {
        core.app.able(files = false, ownAbout = false, links = false, draws = true)
    }
    val context = androidx.compose.ui.platform.LocalContext.current
    LaunchedEffect(core) { core.app.openings.collect { openFromWatch(context, core, it) } }
    // What changes say, one at a time and in turn, each held long enough to be heard: set as
    // they came, each overwrote the one before before TalkBack had said it.
    var said by remember { mutableStateOf<Said?>(null) }
    LaunchedEffect(core) { sayInTurn(core.announcements) { said = it } }
    LaunchedEffect(said) {
        if (said != null) {
            delay(Said.CLEARED)
            said = null
        }
    }
    // AppScaffold shows the time at the top of every screen, as Wear OS asks of an app; each
    // screen's ScreenScaffold (`WearList`) moves it out of the way as its list scrolls.
    val scope = rememberCoroutineScope()
    val name = dev.emassey0135.lumenna.deviceName(androidx.compose.ui.platform.LocalContext.current)
    CompositionLocalProvider(LocalTextEntry provides (entry ?: rememberSystemTextEntry { to, text -> scope.launch { deliver(core, navigator, name, to, text) } })) {
        AppScaffold {
            Box(Modifier.fillMaxSize()) {
                SwipeDismissableNavHost(navController = controller, startDestination = "places") {
                    composable("places") { PlacesScreen(core, navigator) }
                    composable("screen/{n}") { backStack ->
                        val route = "screen/${backStack.arguments?.getString("n")}"
                        // Popped by back or a swipe, a screen is forgotten: the routes otherwise
                        // kept every screen ever opened.
                        LaunchedEffect(backStack) {
                            backStack.lifecycle.addObserver(
                                androidx.lifecycle.LifecycleEventObserver { _, event ->
                                    if (event == androidx.lifecycle.Lifecycle.Event.ON_DESTROY) navigator.forget(route)
                                },
                            )
                        }
                        when (val screen = navigator.screen(route)) {
                            Screen.Places -> PlacesScreen(core, navigator)
                            is Screen.Tasks -> TasksScreen(core, navigator, screen.place)
                            is Screen.Day -> DayScreen(core, navigator, screen.block)
                            Screen.Blocks -> BlocksScreen(core, navigator)
                            is Screen.Task -> TaskScreen(core, navigator, screen)
                            Screen.AddTask -> AddTaskScreen(core, navigator)
                            Screen.BlockForm -> BlockFormScreen(core, navigator)
                            Screen.Settings -> SettingsScreen(core, navigator)
                            is Screen.SettingsPage -> SettingsPageScreen(core, screen.id)
                            Screen.Devices -> DevicesScreen(core, navigator)
                            Screen.Reminders -> RemindersScreen(core, navigator)
                            Screen.ReminderSettings -> ReminderSettingsScreen(core, changes)
                            is Screen.Choose -> ChooseScreen(screen)
                            Screen.Proposal -> ProposalScreen(core, navigator)
                        }
                    }
                }
                Confirmation(navigator)
                // The screens the app opens, then the question it has open, which is asked over
                // them: opened after its question, a screen would cover it and give it up.
                Follow(core, navigator)
                WearQuestions(core, navigator, LocalTextEntry.current)
            // What changes say, read by TalkBack as a polite live region. Not shown: on a
                // watch's screen it covered the rows beneath it, and the accessibility check found
                // a button only a third visible.
                Box(
                    Modifier.align(Alignment.Center).size(1.dp).semantics {
                        liveRegion = LiveRegionMode.Polite
                        // Out of the tree while there is nothing to say: an empty one is unlabelled.
                        said.let { if (it == null) hideFromAccessibility() else contentDescription = it.description }
                    },
                )
            }
        }
    }
}

/**
 * The screens the app opens itself — the place a command or a launch went to
 * ([went][dev.emassey0135.lumenna.app.ViewModel.went]), its block form, a proposal, a reminder list, quick add's
 * line (New task, a screen's action) — opened over whatever is shown while the app has one open;
 * each goes back when the app closes it.
 */
@Composable
private fun Follow(core: Core, navigator: Navigator) {
    val view by core.app.view.collectAsState()
    val form = view?.blockForm != null
    val proposal = view?.proposal != null
    val reminders = view?.reminders != null
    val line = view?.line != null
    val went = view?.went ?: 0u
    var followed by remember { mutableStateOf(went) }
    LaunchedEffect(went) {
        val place = view?.place?.takeIf { went != followed && !line } ?: return@LaunchedEffect
        followed = went
        val current = navigator.current()
        val shown = when (current) {
            is Screen.Day -> place == Place.Today
            is Screen.Tasks -> current.place isPlace place
            else -> current == placeScreen(place)
        }
        if (!shown) navigator.open(placeScreen(place))
    }
    LaunchedEffect(form) { if (form) navigator.open(Screen.BlockForm) }
    // Quick add opens the line itself as it is shown: only a line the app opened is followed.
    LaunchedEffect(line) { if (line && navigator.current() != Screen.AddTask) navigator.open(Screen.AddTask) }
    LaunchedEffect(proposal) { if (proposal) navigator.open(Screen.Proposal) }
    LaunchedEffect(reminders) { if (reminders) navigator.open(Screen.Reminders) }
}
