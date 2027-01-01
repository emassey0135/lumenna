package dev.emassey0135.lumenna

import android.os.Handler
import android.os.Looper
import dev.emassey0135.lumenna.app.ActingOn
import dev.emassey0135.lumenna.app.App
import dev.emassey0135.lumenna.app.Abilities
import dev.emassey0135.lumenna.app.Capitals
import dev.emassey0135.lumenna.app.ComesBack
import dev.emassey0135.lumenna.app.Maps
import dev.emassey0135.lumenna.app.DetailsEvent
import dev.emassey0135.lumenna.app.Lines
import dev.emassey0135.lumenna.app.Route
import dev.emassey0135.lumenna.app.Shell
import dev.emassey0135.lumenna.app.brailleOffTheRows
import dev.emassey0135.lumenna.app.ShellEvent
import dev.emassey0135.lumenna.app.Turn
import dev.emassey0135.lumenna.app.ViewModel
import dev.emassey0135.lumenna.app.SaveFile
import dev.emassey0135.lumenna.app.routeId
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.receiveAsFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.first

/**
 * The app itself (crates/app, through crates/ffi and BoltFFI), over this device's store:
 * what the screens draw, and where they send what the person does.
 *
 * What is in hand, what is folded, which question is open and what to say are the app's; a
 * screen draws [view] and sends events, and decides none of them. Every turn the app leaves
 * comes in on a thread of the app's own and is taken on the main thread, in order: drawn,
 * then said — held until the list has put focus where the app put it, when the app moved it
 * ([ViewModel.landing]), so the move does not cut what is said off.
 */
class AppModel(
    private val core: Core,
    /** What this device says it runs, in pairing. */
    platform: String,
    /** The app's first screen's, where this is of another window's beside it. */
    beside: AppModel? = null,
) {
    /** The screens drawn, by the app's number for each, and the turns handed over for any. */
    private class Screens {
        val drawn = java.util.concurrent.ConcurrentHashMap<UInt, AppModel>()
        val waiting = java.util.concurrent.atomic.AtomicInteger(0)

        /** Never used again, so a turn still on its way for a window that closed is drawn by none. */
        val numbers = java.util.concurrent.atomic.AtomicInteger(0)

        /** What the app was last told this device can do, which is every screen's. */
        var able: Abilities? = null

        /** Whether a window in front has said it. */
        var ableInFront = false
    }

    private val screens: Screens = beside?.screens ?: Screens()

    /** Which of the app's screens this is: 0, the first window's, or one opened beside it. */
    private val screen: UInt = screens.numbers.getAndIncrement().toUInt()

    /** Whether its window has gone: an event sent after that would open its screen again. */
    var closed = false
        private set

    private val main = Handler(Looper.getMainLooper())
    private val shown = MutableStateFlow<ViewModel?>(null)
    private var seq = 0u

    private val worded = MutableStateFlow<Lines?>(null)

    /** The view's lines, in this phone's clock: every row, the day, what a pick offers. */
    val lines: StateFlow<Lines?> = worded.asStateFlow()

    /** The clock the app was last told: the phone's 12- or 24-hour setting, which can change while it runs. */
    private var clock = Clock.style

    /**
     * Tells the app what this device can do that the core cannot know: whether it saves and picks
     * [files], and whether it shows an About of its own ([ownAbout]), else About is a settings
     * page; and whether [links] into Lumenna reach it. Whether it has calendars and contacts of its own
     * to hand over is what it finds ([Core.apps]). Every Android device keeps backups on a schedule, and opens a place in the maps the
     * person chose (`geo:`). One that [prints] gives a page to Android's own printing, and any other is
     * given it as a file to keep; one that [draws] shows a day beside its list, which no braille device does.
     * Where the page a calendar service is signed in to on comes back to is [browser]. One that can open
     * another window beside this one has [windows], told again as the room for one comes and goes, by the
     * window [inFront]: one on another display may have room where this has none, so one that is not counts only
     * until one that is has said. Told the same, the app is not told again.
     */
    fun able(
        files: Boolean, ownAbout: Boolean, links: Boolean, prints: Boolean = false, draws: Boolean = false, browser: ComesBack = ComesBack.NOWHERE,
        windows: Boolean = false, inFront: Boolean = true,
    ) {
        if (closed || (!inFront && screens.ableInFront)) return
        screens.ableInFront = screens.ableInFront || inFront
        val can = Abilities(
            files = files, backupFolder = true, ownAbout = ownAbout, links = links, maps = Maps.ANDROID, claudeDesktop = false,
            calendars = core.apps?.hasCalendars == true, contacts = core.apps?.hasContacts == true, reminders = false, draws = draws, prints = prints, browser = browser, windows = windows,
        )
        if (can == screens.able) return
        screens.able = can
        send(ShellEvent.Abilities(can))
    }

    // The app's minutes, what is now and what is due, and what another process wrote: only
    // while the app is in front, where they are shown. Away, a tick each minute made a turn
    // that woke everything following the store, for a screen nobody saw.
    private val ticking = object : Runnable {
        override fun run() {
            app.tick()
            main.postDelayed(this, 15_000)
        }
    }

    private val saving = Channel<SaveFile>(Channel.UNLIMITED)

    /**
     * Files the app made for the person to keep — a backup, an export — for the one screen that
     * saves them where they choose, each once. One made while Android has the screens closed waits.
     */
    val files: Flow<SaveFile> = saving.receiveAsFlow()

    private val asked = Channel<dev.emassey0135.lumenna.app.Opening>(Channel.UNLIMITED)

    /** Meetings and places the person asked to open, for the activity in front (`Outside`), each once. */
    val openings: Flow<dev.emassey0135.lumenna.app.Opening> = asked.receiveAsFlow()

    private val windowed = Channel<String>(Channel.UNLIMITED)

    /** What each window the person asked for shows (`Turn::windows`), for the activity to open, each once. */
    val windows: Flow<String> = windowed.receiveAsFlow()

    /** What to draw: the view model as the app last left it. */
    val view: StateFlow<ViewModel?> = shown.asStateFlow()

    /**
     * What a shell that speaks for itself is told of each turn, on the main thread, after its
     * view and lines are in place (`Turn::described`). A callback rather than a flow: a flow keeps
     * only the latest, and one turn's refusal must not be lost to the next.
     */
    var described: ((dev.emassey0135.lumenna.app.ScreenView) -> Unit)? = null

    /** What is on the first screen now, with no changes (`App::screen_view`): a device that speaks for itself has no other. */
    fun screenView(): dev.emassey0135.lumenna.app.ScreenView = app.screenView()

    /** The task form for the task the details show, as its controls (`App::task_form_on`); a shell drawing its own controls opens it. */
    fun taskForm(): dev.emassey0135.lumenna.app.DialogShown? = app.taskFormOn(screen)

    /** Settings page [page], as its controls (`App::settings_page_on`), while settings are open. */
    fun settingsPage(page: String): dev.emassey0135.lumenna.app.DialogShown? = app.settingsPageOn(screen, page)

    /** [device]'s key help over what is shown (`App::key_help_on`), in sentence case where [sentence]. */
    fun keyHelp(device: dev.emassey0135.lumenna.app.KeyDevice, sentence: Boolean): dev.emassey0135.lumenna.app.KeyHelp = app.keyHelpOn(screen, device, sentence)

    /**
     * A braille menu bar holding only what applies now to what the cursor is [on], by the names it
     * has now (`braille::offered_now`): to the task the details show where they are in front, and
     * nothing done to a row over one of the screen's own actions, listed among its rows (Home's, a
     * reminder list's).
     */
    fun offeredNow(bar: List<dev.emassey0135.lumenna.app.LetteredMenu>, on: ActingOn?): List<dev.emassey0135.lumenna.app.LetteredMenu> = when (on) {
        ActingOn.Details -> app.brailleOfferedInDetails(screen, bar)
        ActingOn.ScreenAction, ActingOn.Reminders -> brailleOffTheRows(app.brailleOfferedNow(screen, bar))
        else -> app.brailleOfferedNow(screen, bar)
    }

    /**
     * For a device that shows a task's details only while their form is open ([formOpen], or the
     * question that asks for it): put away once no row is in hand, or a command in a list left empty
     * would be done to the task shown last (`DetailsEvent::Close`).
     */
    fun putDetailsAway(formOpen: Boolean) {
        val now = shown.value ?: return
        if (!formOpen && now.asking == null && now.focus == null && now.details != null) send(ShellEvent.Details(DetailsEvent.Close))
    }

    private val quiet = MutableStateFlow(0u)
    private val opening = Opening()

    /**
     * The last landing that needs no move: going to a place puts its first row in hand, and on a
     * phone TalkBack says the new screen itself, so a list lands only on a count above this.
     */
    val opened: StateFlow<UInt> = quiet.asStateFlow()

    /** Sends what the person did. */
    fun send(event: ShellEvent) {
        if (closed) return
        if (event is ShellEvent.Open) opening.of(event.field0)
        app.sendOn(screen, event)
    }

    /** The first screen, for a window other than the one that had it: with nothing left open on it. */
    fun startOver() {
        app.closeScreen(screen)
        shown.value = app.viewOn(screen)
        worded.value = app.linesOn(screen)
    }

    /** Its window has gone, and its screen with whatever was open there. */
    fun close() {
        closed = true
        screens.drawn.remove(screen)
        app.closeScreen(screen)
    }

    /**
     * Opens [place] for the screen that draws it, unless the app shows it already with a question
     * open: that screen made again beneath the question's dialog, and opening it would close it.
     */
    fun open(place: dev.emassey0135.lumenna.app.Place) {
        val now = shown.value
        if (now?.asking == null || !(now.place isPlace place)) send(ShellEvent.Open(place))
    }

    /** What the screens open when Android closed the app are now (`App::reopened`), from what [routeId] made of each. */
    fun reopened(routes: List<String>): List<Route> = app.reopened(routes)

    /** Whether what [route] shows is gone for good, so that a screen of it has nothing to show and closes. */
    fun isGone(route: Route): Boolean = shown.value?.sidebar?.isNotEmpty() == true && reopened(listOf(routeId(route))).isEmpty()

    /** The last [ViewModel.went] a list has answered. */
    private var arrived = shown.value?.went ?: 0u

    /**
     * Whether a command that went to a place or a day ([went], the view's count) is still for a
     * list to answer with focus: once, by the list of the place it went to.
     */
    fun arrive(went: UInt): Boolean = (went > arrived).also { if (it) arrived = went }

    /** What could go at [cursor] (UTF-8 bytes) in a line of [syntax] outside the app's quick add: a filter. */
    fun complete(text: String, cursor: UInt, syntax: dev.emassey0135.lumenna.app.Syntax) = app.complete(text, cursor, syntax)

    /** What a widget, tile or complication shows for the next [hours], in this device's clock. */
    fun glance(hours: UInt) = app.glance(hours)

    /** Takes in a change made elsewhere, or a new minute. */
    fun tick() = app.tick()

    /**
     * The app came to the front or left it, on the main thread: syncing and the minutes run only
     * while it is in front. Coming back, the clock is told again if the person changed it away.
     */
    fun inFront(inFront: Boolean) {
        app.inFront(inFront)
        main.removeCallbacks(ticking)
        if (!inFront) return
        if (Clock.style != clock) {
            clock = Clock.style
            app.send(ShellEvent.Clock(clock))
        }
        main.post(ticking)
    }

    /** A round with every paired device now: the app says how it went. */
    fun syncNow() = send(ShellEvent.Key("sync-now"))

    private val drawn = MutableStateFlow(0L)

    /**
     * Waits until the app is still, at most [timeout] ms: looked at again after each turn is
     * drawn, and every so often, since the store's own work ends without one.
     */
    suspend fun settle(timeout: Long = 5_000) {
        kotlinx.coroutines.withTimeoutOrNull(timeout) {
            while (!still) {
                val at = drawn.value
                kotlinx.coroutines.withTimeoutOrNull(100) { drawn.first { it != at } }
            }
        }
    }

    /**
     * Whether the app is still: nothing with the store, and every turn drawn. The tests wait on
     * it before every look at the screen, as Compose waits for its own work.
     */
    val still: Boolean get() = screens.waiting.get() == 0 && app.isStill()

    private fun take(turn: Turn) {
        if (turn.seq <= seq) return
        seq = turn.seq
        val was = shown.value
        val before = was?.landing
        val opened = opening.turned(turn.view.place.takeIf { turn.view.sidebar.isNotEmpty() })
        if (opened && before != null && turn.view.landing > before) quiet.value = turn.view.landing
        shown.value = turn.view
        worded.value = turn.lines
        // What follows the store — reminders' alarms, the widgets — looks again if the store moved.
        core.turned()
        // Focus moves first, then this is said: the list that lands releases it — the main one,
        // or a list beside it that the change was made from.
        val sideLanded = was != null && (
            turn.view.sidebarHeld.landing > was.sidebarHeld.landing ||
                turn.view.remindersHeld.landing > was.remindersHeld.landing ||
                turn.view.devicesHeld.landing > was.devicesHeld.landing
            )
        if (sideLanded || (before != null && turn.view.landing > maxOf(before, quiet.value))) {
            core.hold()
            // No list showing to land: say it anyway, a moment on.
            main.postDelayed({ core.release() }, 1500)
        }
        turn.files.forEach { saving.trySend(it) }
        turn.opening.forEach { asked.trySend(it) }
        turn.windows.forEach { windowed.trySend(it) }
        turn.said.forEach(core::report)
        described?.invoke(turn.described)
        drawn.value += 1
    }

    // The app, and what it is told first, come last: its first turn is taken on the main thread, which
    // may not be the one making this, and may come at once, so all that takes one in is made already.
    private val app: App

    init {
        screens.drawn[screen] = this
        app = beside?.app ?: App(core.device, platform, Clock.locale, object : Shell {
            override fun turn(turn: Turn) {
                screens.waiting.incrementAndGet()
                main.post {
                    try {
                        screens.drawn[turn.screen]?.take(turn)
                    } finally {
                        screens.waiting.decrementAndGet()
                    }
                }
            }
        })
        // A screen opens with the first event on it, over the store as the others have it.
        if (beside == null) begin()
        val shows = core.opensOn ?: Launching.TODAY.takeIf { beside != null }
        if (shows != null) {
            show(shows)
        } else {
            shown.value = app.viewOn(screen)
            worded.value = app.linesOn(screen)
        }
    }

    /** Shows what the window drawing this was opened to show (`Turn::windows`), or a place, by its text. */
    fun show(shows: String) {
        send(ShellEvent.Window(shows))
        // Its place, opened as any is: the landing that comes with it needs no move.
        app.viewOn(screen).place?.let(opening::of)
        shown.value = app.viewOn(screen)
        worded.value = app.linesOn(screen)
    }

    /** What the app is told first, for every screen it will have. */
    private fun begin() {
        app.send(ShellEvent.Clock(clock))
        app.send(ShellEvent.Capitals(Capitals.SENTENCE))
        able(files = true, ownAbout = true, links = true, browser = ComesBack.TO_AN_ANDROID_APP, inFront = false)
    }
}

/**
 * The place a screen asked the app to open, until a turn shows it with the store read (before,
 * there are no places to list, and no row to land on): the landing that comes with it
 * is the place's own first row, which needs no move, and the next one is a change's. Waiting for a
 * landing instead, one empty place opened from another, which lands nowhere, took the first task
 * added there for its own. The place already shown opened again, as a list is on coming back from
 * a task's details, changes nothing and makes no turn, so the next is a change's: waiting for one
 * left focus behind on the first row done after coming back.
 */
class Opening {
    private var place: dev.emassey0135.lumenna.app.Place? = null

    /** The place the last turn showed, the store read. */
    private var last: dev.emassey0135.lumenna.app.Place? = null

    /** A screen opens [place]. */
    fun of(place: dev.emassey0135.lumenna.app.Place) {
        if (this.place != null || !(place isPlace last)) this.place = place
    }

    /** A turn showing [shown], null while the store is unread: whether it is the one the place opened came with. */
    fun turned(shown: dev.emassey0135.lumenna.app.Place?): Boolean {
        if (shown != null) last = shown
        val opened = place != null && place isPlace shown
        if (opened) place = null
        return opened
    }
}
