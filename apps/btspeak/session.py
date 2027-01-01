"""What every menu shares: the app, what it last showed, and what it said.

Kept apart from `menus.py` so that the menus for tasks, the day, organising and settings can
each use it without importing one another.
"""

from __future__ import annotations

import contextlib
import copy
import queue
import string
import subprocess
import time
from pathlib import Path

from BTSpeak import dialogs, host

from core import Core, LumennaError, native, profile_directory, words
import service


#: How often a menu wakes to notice that the app has something new to show.
#:
#: The app's turns arrive on a thread of its own and set a flag; this only decides how long a
#: stale list can sit on screen. One second is what the dialog library itself uses whenever any
#: item has an idle or hint handler, so it is the device's own normal.
REFRESH = 1

#: How often the store is asked whether another process wrote, or a minute turned: what the
#: daemon's sync brings in, `lum` from a shell, the day's "now".
TICK = 5.0


class Session:
    """The app, as every menu reaches it.

    `send` runs what the person did and waits until the app is still, then hands back what it
    said, for the menu to say; the view it left is `view()`, its lines `lines()`. A turn the
    app leaves at any other time — a sync's arrivals, a pairing's words — marks the screen
    restless, so the menu shown is rebuilt from it.
    """

    def __init__(self, core: Core) -> None:
        self.core = core
        self.app = core.app
        self.device = core.device
        self.lumenna = native()
        self._view = None
        #: Whether a menu is being drawn, all of it from one turn (`drawing`).
        self._drawing = False
        #: What the app last asked the background service to be, until it is done.
        self._background = None
        self._lines = None
        #: What the app says is on the screen (`Turn::described`): the dialog it has open.
        self._described = None
        #: Files the app made for the person to keep — an export — not yet saved.
        self.files: list = []
        #: Meetings and places the app asked to have opened (`Turn::opening`), not yet opened.
        self.opening: list = []
        self._shown = None
        #: What the app said that nothing has said yet.
        self._unsaid: list[str] = []
        #: Whether a reminder list is open, so an action run from it does not open it again.
        self.reminders_open = False
        #: Whether settings are shown, so what is run from them does not open them again.
        self.settings_open = False
        #: Whether the quick-add line is being asked, so it is not asked twice.
        self.typing = False
        #: Whether the person left the app from a menu (Quit): every screen closes.
        self.leaving = False
        #: Whether a command from the menu bar took the app to another place, or Home: every screen
        #: closes, and Home shows where the app is now.
        self.moved_on = False
        self._ticked = time.monotonic()
        import rows  # here: rows reads the device's settings

        self.send(
            self.lumenna.ShellEventClock(
                self.lumenna.TimeStyle.TWELVE_HOUR if rows.twelve_hour() else self.lumenna.TimeStyle.TWENTY_FOUR_HOUR
            ),
            # Every capital costs a braille cell, and the device's own menus are in sentence case.
            self.lumenna.ShellEventCapitals(self.lumenna.Capitals.SENTENCE),
            # What pairing's sentences call this device, which finds others on its network: words
            # said here, not the name others see, which is `device_name()`.
            self.lumenna.ShellEventPairingAs(words().this_device, True),
            # As a shell that never says, but that a service is signed in to in the device's browser.
            self.lumenna.ShellEventAbilities(
                self.lumenna.Abilities(
                    files=True,
                    backup_folder=True,
                    own_about=True,
                    links=False,
                    maps=self.lumenna.Maps.WEB,
                    claude_desktop=False,
                    calendars=False,
                    contacts=False,
                    reminders=False,
                    draws=False,
                    prints=False,
                    browser=self.lumenna.ComesBack.TO_A_PORT,
                    windows=False,
                )
            ),
            # Its background service, and whether it is on.
            self.background(),
            # A place to show from the start: the main menu shows none, and without one the
            # screen stood on every task, the whole list worked out and handed over for nothing
            # (two seconds of a Pi's start on 2,000 tasks). Today is the cheapest, and first used.
            self.lumenna.ShellEventOpen(self.lumenna.PlaceToday()),
        )

    # -- turns ------------------------------------------------------------------------

    def _take(self) -> None:
        """Takes in what has arrived since last asked: the view and lines it leaves, files to
        save, and what it said, kept until it is said."""
        while True:
            try:
                turn = self.core.turns.get_nowait()
            except queue.Empty:
                break
            self._view, self._lines, self._described = turn.view, turn.lines, turn.described
            self.files.extend(turn.files)
            self.opening.extend(turn.opening)
            self._unsaid.extend(turn.said)
            if turn.background is not None:
                self._background = turn.background

    def background(self):
        """What this device keeps running in the background, as the app is told it: the
        background service, on while its unit is linked in."""
        return self.lumenna.ShellEventBackground(
            self.lumenna.BackgroundEventOffered(self.lumenna.BackgroundKind.SERVICE, service.enabled(service.config()))
        )

    def _keep_background(self) -> bool:
        """Turns the background service on or off as the app asked, if it did, and tells the
        app how that went; whether there was anything to do."""
        wanted, self._background = self._background, None
        if wanted is None:
            return False
        try:
            if wanted:
                service.enable(profile_directory(), service.config())
            else:
                service.disable(service.config())
        except (OSError, subprocess.CalledProcessError) as error:
            reason = (getattr(error, "stderr", "") or str(error)).strip()
            self.app.send(self.lumenna.ShellEventBackground(self.lumenna.BackgroundEventFailed(reason)))
            return True
        self.app.send(self.background())
        return True

    def open_outside(self) -> str:
        """Opens the meetings and places the app asked for, the way the person chose in the device's
        settings (BT Web, or the desktop's browser); what to say where one could not be."""
        said = []
        while self.opening:
            opening = self.opening.pop(0)
            # The device has a browser and nothing that calls a number.
            address = next((a for a in opening.addresses if a.startswith(("https://", "http://"))), None)
            if address is None:
                said.append(opening.unopened)
                continue
            try:
                from BTSpeak import web  # here: a device not updated since November 2026 lacks it

                web.open_in_chosen_browser(address)
            except RuntimeError as error:
                said.append(str(error))  # the desktop did not start, in the device's words
            except (ImportError, OSError):
                said.append(opening.unopened)
        return self.lumenna.said_together(said)

    def _said_since(self, mark: int) -> str:
        """What the app said after `mark`, taken off what is left to say."""
        said = self._unsaid[mark:]
        del self._unsaid[mark:]
        return self.lumenna.said_together([part for part in said if part])

    def send(self, *events) -> str:
        """Runs `events` through the app in order, and says what it said, as one sentence each."""
        self._take()
        mark = len(self._unsaid)
        for event in events:
            self.app.send(event)
        self.core.still()
        self._take()
        # Keeping the background service is the shell's: done here, and the answer waited for.
        while self._keep_background():
            self.core.still()
            self._take()
        return self._said_since(mark)

    def wait_said(self, timeout: float) -> str:
        """Waits up to `timeout` seconds for the app to say something unprompted — what reaches
        other devices answers later than `send` waits — and says it."""
        deadline = time.monotonic() + timeout
        self._take()
        while not self._unsaid and time.monotonic() < deadline:
            time.sleep(0.05)
            self._take()
        return self._said_since(0)

    def view(self):
        """What the app shows now, as the last turn left it."""
        if not self._drawing:
            self._take()
        if self._view is None:
            # Before the first turn there are no rows: one that comes as these are asked for replaces them.
            self._view, self._lines, self._described = self.app.view(), self.app.lines(), self.app.screen_view()
        return self._view

    def lines(self):
        """The lines of the view last given (`view`), in this device's clock: never a later turn's,
        whose rows are others, or one task would be read out in another's place."""
        return self._lines

    def described(self):
        """What the app says is on the screen now (`ScreenView`)."""
        self.view()
        return self._described

    def ready(self) -> None:
        """Waits for the store to arrive: there is nothing to show until it has."""
        deadline = time.monotonic() + 30
        while not self.view().ready:
            if time.monotonic() > deadline:
                raise LumennaError(native().store_unopened(""))
            self.core.still()
            time.sleep(0.01)

    def tick(self) -> str:
        """Takes in what another process wrote, or a new minute, and says what it said."""
        self.app.tick()
        return self.send()

    def open(self, place, query: str | None = None) -> str | None:
        """Makes `place` the one the app shows, with `query` typed over it, unless it is; what the
        app says where its record has gone, None once it is shown."""
        wanted = (place_key(place), query)
        view = self.view()
        # Home leaves the place under it as it was, shown again only once opened.
        if self._shown == wanted and place_key(view.place) == wanted[0] and view.home is None:
            return None
        said = self.send(self.lumenna.ShellEventOpen(place))
        view = self.view()
        if place_key(view.place) != wanted[0] or view.home is not None:
            return said
        # A filter is always said, none being none: the app opens a place with the filter it was
        # left with, and here one is a list of its own, left with it.
        self.send(self.lumenna.ShellEventFilter(query or ""))
        self._shown = wanted
        return None

    def went_on(self) -> None:
        """The app went on to another place, or Home, itself (a place from the menu bar, a day
        shown from Upcoming): every screen closes for Home to show where it is now, and the
        screen shown for that place takes it as the app has it rather than opening it afresh,
        which would put a day shown back on today."""
        self.moved_on = True
        view = self.view()
        if view.home is None and view.place is not None:
            self._shown = (place_key(view.place), None)

    def show(self, place, query: str | None = None) -> bool:
        """`open`, for a screen of `place`'s opening, or coming back from one opened from it;
        whether it is shown. One deleted meanwhile, here or on another device, is not: the app has
        gone on from it, so its screens close for Home to show where the app is now, and it is said
        to have gone."""
        gone = self.open(place, query)
        if gone is None:
            return True
        self._unsaid.append(gone)
        self.went_on()
        return False

    def sentence(self, text: str) -> str:
        """Fixed text — a button, an answer — in sentence case, as the core writes it."""
        return self.lumenna.sentence_case(text) if text else text

    # -- the screen's freshness ----------------------------------------------------------

    def restless(self) -> bool:
        """Whether the app has shown something new since the screen was drawn."""
        if time.monotonic() - self._ticked > TICK:
            self._ticked = time.monotonic()
            self.app.tick()
        return self.core.arrived.is_set()

    def settle(self) -> bool:
        """Whether to rebuild, clearing the reason. What the app said unprompted meanwhile — a
        sync's report, a pairing's end — is said now."""
        changed = self.core.arrived.is_set()
        self.core.arrived.clear()
        self._take()
        self.say_unsaid()
        return changed

    @contextlib.contextmanager
    def drawing(self):
        """Everything asked of the app within is answered from one turn, or from what an event sent
        within left: a menu's rows, their lines and its commands, drawn together. A turn that comes
        meanwhile leaves the screen restless, for it to be drawn again."""
        self._take()
        self._drawing = True
        try:
            yield
        finally:
            self._drawing = False
            self.core.arrived.clear()
            if not self.core.turns.empty():
                self.core.arrived.set()

    def say_unsaid(self) -> None:
        """Says now what the app has said that nothing has, and opens what it asked for by itself: a
        service's page to sign in to, whose address comes once the network has it."""
        for text in self._unsaid:
            announce(text)
        self._unsaid.clear()
        if self.opening:
            announce(self.open_outside())


def place_key(place) -> str:
    """What `place` is known by, whatever its record is called now (`sidebar_key`): two places are
    compared by it, never whole, since a place holds its name too."""
    return native().sidebar_key(native().SidebarKindPlace(place)) if place is not None else ""


def announce(text: str) -> None:
    """Something the app said that no action of the person's asked for: spoken and brailled
    as the device's own services say things, without a dialog in the way."""
    if text:
        host.say_brl(text)


class Command:
    """Something that can be done: to the row under the cursor, offered on M-Chord with Dot 7,
    or to the whole screen, offered on M-Chord — the device's two menus.

    `key` is a lowercase letter that does the same from the list, as the device's own apps
    have them; the menus say it after the label. A capital letter, Dot 7 with the letter, still
    moves to the next row starting with it. `applies` says which rows a context command is for;
    `deletes` makes it what the delete keys do — Control-D and the D chord. A command `through`
    the app is pressed as the core's letter (`actions.letter`, the app deciding what it runs on
    the row and why it runs nothing there); one that is not runs `run` itself: this app's own,
    or a dialog of its own. A command that is not `listed` is only what its keys do, never an
    entry of the menu.
    """

    def __init__(self, label, run, key: str = "", applies=None, deletes: bool = False, through: bool = False,
                 listed: bool = True) -> None:
        self.label = label
        self.run = run
        self.key = key
        self.applies = applies or (lambda row: True)
        self.deletes = deletes
        self.through = through
        self.listed = listed

    def label_for(self, row) -> str:
        return self.label(row) if callable(self.label) else self.label


def row_of(item):
    """The data a menu row stands for, or None for a row that stands for nothing — the line
    an empty list shows in place of rows."""
    return getattr(item, "row", None)


def _menu(items, braille_title: str = "", bar=None, **arguments):
    """The device's menu, its T-Chord showing `braille_title` on the display where it is given:
    the dialog takes one title, said as the menu opens and drawn at the top of the screen, and
    T-Chord says it again and pushes it to the display, so the shorter braille needs the key
    answered here, as the device's file manager answers it. With `bar`, a function of the row
    under the cursor, M-Chord opens the menu bar it runs in place of the device's single menu,
    as the device's file manager opens a menu of its own; what it picked is run, as a context
    menu's entry is, and what that said is said."""
    if not braille_title and bar is None:
        return dialogs.dynamic_menu(items, **arguments)

    class ScreenMenu(dialogs.DynamicMenuDialog):
        def on_TitleRead(self) -> bool:
            if not braille_title:
                return super().on_TitleRead()
            host.say(self.title or "", immediate=True, as_ui=True)
            try:
                from BTSpeak import brl
                brl.push_message(braille_title)
            except Exception:  # noqa: BLE001 - no display, or a library without the call: said only
                pass
            return True

        def on_AppMenu(self) -> bool:
            if bar is None:
                return super().on_AppMenu()
            self.message = bar(selected_row(self))
            return True

    return ScreenMenu(menu=items, **arguments).run()


class _RingMenu(dialogs.DynamicMenuDialog):
    """One menu of the menu bar: Tab, and M-Chord pressed again, ask for the next menu, Shift-Tab
    for the previous, as in the device's editor (`menu_ring.c`)."""

    moved = 0

    def _move(self, step: int) -> bool:
        self.moved = step
        self.close()
        return True

    def on_Tab(self) -> bool:
        return self._move(1)

    def on_AppMenu(self) -> bool:
        return self._move(1)

    def on_ShiftTab(self) -> bool:
        return self._move(-1)


def menu_bar(menus) -> str | None:
    """The menu bar, as the device's editor has one: opened on its first menu, each a menu of its
    own said by its name as it opens, Tab and M-Chord on to the next and Shift-Tab back, round from
    either end; within one, a letter runs its item. `menus` are the core's (`LetteredMenu`). What
    was picked, as its id; None when the bar was left."""
    at = 0
    while menus:
        picked: list = []

        def pick(menu, lettered) -> None:
            picked.append(lettered.id)
            menu.close()

        # Not called `item`: the device hands a menu's action the row it is on by that name.
        rows = [
            dialogs.DynamicMenuItem(title=lettered.title, shortcut=lettered.letter or None,
                                    action=lambda menu, lettered=lettered: pick(menu, lettered))
            for lettered in menus[at].items
        ]
        dialog = _RingMenu(menu=rows, title=native().menu_of(menus[at].title))
        dialog.run()
        if picked:
            return picked[0]
        if not dialog.moved:
            return None
        at = (at + dialog.moved) % len(menus)
    return None


def live_menu(
    session: Session, build, title, default: int = 0, moved=None, *,
    main=None, context=(), app=(), empty=None, app_title: str = "", focus=None, until=None,
    braille_title=None, screen_first: bool = False, bar=None,
) -> None:
    """A menu rebuilt whenever the store moves, reopened where the cursor was.

    `build()` returns the rows (menu items carrying a `row`, `rows.items`), or a string to say instead of opening at all.
    `main(row)` is what Enter does on a row; `context` and `app` are `Command`s for the two
    menus, and `context` may be a function of the rows giving them, for commands that are the
    rows' own actions (`actions.commands`); `app` may be a function of nothing, read after
    `build`, for a screen's own actions that come with what it shows (the day's). `title` is a string or a function of nothing, read on each rebuild, and so is
    `braille_title`, what T-Chord shows on the display where it is shorter than what it says; and
    so is `empty`, what an empty list says: the listing's own `empty` (`Rows::empty`), read
    after `build`. `moved`, when
    given, is another reason to rebuild — the day changing under the planner — and is cleared
    here. Losing your place in a list when it refreshes is the sort of thing that makes a UI
    unusable without sight: a menu drawn again opens on the row the person was on, or on what took
    its place. `focus()`, when given, is the app's row in hand with its count of landings (the view
    for the main list, a `HeldView` for a side list): the menu opens on that row, and again whenever
    the app moved it (`landing` rose) — the same row after a change, else the one now in its place.
    The app knows nothing of a person's moving the cursor, so otherwise it is left alone. `until()`, when given,
    closes the menu once it holds: the app has put away what the menu shows. `screen_first` gives
    a letter to the screen's own commands before the row's, as Home has it (its places' and its
    own actions' first); elsewhere a row's action of a letter comes first. `bar`, for a place's
    screen or Home, is `(place, home)`: M-Chord is then the core's menu bar (`actions.menu_bar`),
    not a menu of `app` alone. A menu closes when the person left the app (`session.leaving`) or
    the app went on to another place (`session.moved_on`), for Home to show where it is now.
    """
    selection, on, landed = default, None, None
    while True:
        with session.drawing():
            items = build()
            if not isinstance(items, str):
                here = context([row_of(item) for item in items if row_of(item) is not None]) if callable(context) else context
                offered = app() if callable(app) else app
                heading = title() if callable(title) else title
                brailled = braille_title() if callable(braille_title) else braille_title
                said_empty = empty() if callable(empty) else (words().nothing_here if empty is None else empty)
                held = focus() if focus is not None else None
        session.say_unsaid()
        if isinstance(items, str):
            if items:
                dialogs.show_message(items)
            return
        wire(items, main, here, offered)
        keyed = {getattr(row_of(item), "key", None): at for at, item in enumerate(items)}
        # The app's row in hand where the app put it there, else the person's, else its place.
        landing = held is not None and held.landing != landed
        landed = held.landing if held is not None else None
        selection = next((keyed[key] for key in (held.focus if landing else None, on) if key is not None and key in keyed), selection)
        choice = _menu(
            items,
            braille_title=brailled if brailled and brailled != heading else "",
            title=heading,
            exit_condition=lambda: session.restless() or bool(moved and moved()) or bool(until and until())
            or session.leaving or session.moved_on,
            refresh_interval=REFRESH,
            default=min(selection, max(len(items) - 1, 0)),
            # On Home a letter is the screen's first: a row's action of one says no letter there.
            context_menu=context_commands(here, {c.key for c in offered if c.key} if screen_first else set()),
            app_menu=() if bar is not None else app_commands(offered, here, screen_first),
            bar=(lambda row: bar_run(session, bar, row)) if bar is not None else None,
            # A heading says more than a name (a list's readback after it), so the screen names
            # its menu; a title cut at its first comma broke a name like "Work, home".
            app_menu_title=app_title or native().menu_of(heading),
            global_keys=keys(session, here, offered, screen_first, every=bar is not None),
            empty_message=said_empty,
        )
        nudged = bool(moved and moved(clear=True))
        if session.leaving or session.moved_on:
            session.settle()
            return
        if until is not None and until():
            session.settle()
            return
        if not session.settle() and not nudged:
            # The menu closed because the user left it, not because anything moved.
            return
        if choice:
            selection = choice.key
            on = next((key for key, at in keyed.items() if at == selection), None)


def bar_run(session, bar, row) -> str:
    """M-Chord on a place's screen or Home: the menu bar, holding what applies now to the row under
    the cursor under the names it has there (`App::braille_menu_bar_on`), and what was picked run
    there."""
    import actions  # here: actions imports this module

    place, home = bar() if callable(bar) else bar
    if row is not None and getattr(row, "key", None):
        session.send(actions.held(row))
    else:
        session.send(native().ShellEventDetails(native().DetailsEventClose()))
    return actions.run_from_bar(session, menu_bar(session.app.braille_menu_bar_on(0, True)), row, place, home)


def wire(items, main, context, app) -> None:
    """Gives each row its Enter and its delete, from `main` and the deleting command."""
    deleting = [command for command in context if command.deletes]
    for item in items:
        row = row_of(item)
        if row is None:
            continue
        if main is not None and item.action is None:
            item.action = lambda row=row: main(row)
        for command in deleting:
            if command.applies(row):
                item.delete = lambda row=row, command=command: command.run(row)
                break


def context_commands(context, taken=frozenset()):
    """The `Command`s as the device's context menu takes them: each for the rows it applies to,
    saying its letter unless the screen's own take that letter first (`taken`, on Home)."""
    return [
        dialogs.MenuCommand(
            name=f"context-{index}",
            label=lambda dialog, command=command: command.label_for(selected_row(dialog)),
            action=lambda item, command=command: command.run(row_of(item)),
            key=key_label(command.key) if command.key not in taken else "",
            dependency=lambda dialog, command=command: (
                selected_row(dialog) is not None and command.applies(selected_row(dialog))
            ),
            on_delete_key=command.deletes,
        )
        for index, command in enumerate(context)
        if command.listed
    ]


def app_commands(app, context=(), screen_first: bool = False):
    """The screen's `Command`s as the device's main menu takes them, each saying its letter only
    where pressing it runs this: on the row under the cursor a letter is the row's action first
    (the core's `Event::Letter`), unless the screen's come first (`screen_first`, Home). Two of
    the screen's with one letter (the day's own What should I work on? and the screen's) say it
    on the first alone, which is the one it runs."""
    listed = [command for command in app if command.listed]
    made = []
    for index, command in enumerate(listed):
        earlier = any(other.key == command.key for other in listed[:index])
        made.append(_MenuCommand(
            name=f"app-{index}",
            label=command.label_for(None),
            action=lambda command=command: command.run(None),
            key=key_label(command.key) if command.key and not earlier else "",
            runs_here=None if screen_first or not command.key else (
                lambda dialog, key=command.key: not row_has_letter(context, selected_row(dialog), key)
            ),
        ))
    return made


def row_has_letter(context, row, key: str) -> bool:
    """Whether `row` offers an action of the letter `key`, which the letter then runs."""
    return row is not None and any(
        command.key == key and command.through and command.applies(row) for command in context
    )


class _MenuCommand:
    """The device's menu entry (`dialogs.MenuCommand`) whose letter is said only on the rows it
    runs on (`runs_here`, a function of the dialog)."""

    def __new__(cls, runs_here=None, **arguments):
        made = dialogs.MenuCommand(**arguments)
        if runs_here is None or not made.key:
            return made
        lettered = made.get_label

        def get_label(dialog) -> str:
            if runs_here(dialog):
                return lettered(dialog)
            bare = copy.copy(made)
            bare.key = ""
            return type(made).get_label(bare, dialog)

        made.get_label = get_label
        return made


def command_title(command: str) -> str:
    """A command of the shared table's name, as the core's menus give it: "Settings"."""
    return next((item.title for group in native().menus(True) for item in group.items if item.id == command), command)


def key_label(key: str) -> str:
    """The key as the menus announce it."""
    named = words()
    return {"/": named.slash, ",": named.comma, ".": named.period}.get(key, key)


def selected_row(dialog):
    if dialog is None:
        return None
    if 0 <= dialog.selection < len(dialog.menu):
        return row_of(dialog.menu[dialog.selection])
    return None


def keys(session, context, app, screen_first: bool = False, every: bool = False):
    """The letters this screen's commands use, each pressed as the core's letter (`actions.letter`):
    the app says what it runs on the row, or why it runs nothing there, the same on every braille
    device. What this app runs itself (`Command.through` unset: a menu of its own, or one of the
    screen's own actions the core marks `shell`) runs here: a row's first, then the screen's, but
    the row's own action of the letter comes before the screen's unless `screen_first`. With
    `every` (a place's screen, Home), every letter is pressed so, the app knowing what it does there:
    a sitting has letters from its task that no command here names (Mark Done's `c`)."""
    letters = {command.key for command in [*context, *app] if command.key} | set(string.ascii_lowercase if every else "")

    def run(key, item):
        import actions  # here: actions imports this module

        row = row_of(item)
        for command in context:
            if command.key == key and not command.through and row is not None and command.applies(row):
                return command.run(row)
        own = next((command for command in app if command.key == key and not command.through), None)
        if own is not None and (screen_first or not row_has_letter(context, row, key)):
            return own.run(None)
        if every or any(command.key == key and command.through for command in [*context, *app]):
            return actions.letter(session, key, row)
        return own.run(None) if own is not None else ""

    return {key: (lambda item, key=key: run(key, item)) for key in letters}


@contextlib.contextmanager
def screen(topic: str):
    """H-Chord's help, about the screen in front: the app's own topic for it, from `help/`."""
    host.push_app_context("lumenna", topic, help_dir=HELP)
    try:
        yield
    finally:
        host.pop_app_context()


#: The app's own help topics, which H-Chord finds ahead of the device's.
HELP = str(Path(__file__).resolve().parent / "help")


def choose(options: dict, prompt: str, default=None, hints=None):
    """One choice from `options`, key to label; the key, or None if cancelled.

    `hints`, key to text, is why a choice is offered ("Suggested because ..."): its
    description, never its name. A choice dialog has no description, so where any choice has
    one the choices are a menu instead, each row's hint said after it, as the device says a
    menu's hints."""
    if not options:
        return None
    hints = {key: hint for key, hint in (hints or {}).items() if hint and key in options}
    if hints:
        picked = []

        def pick(key):
            def run(menu) -> None:
                picked.append(key)
                menu.close()
            return run

        dialogs.dynamic_menu(
            [dialogs.DynamicMenuItem(title=label, action=pick(key), hint=hints.get(key)) for key, label in options.items()],
            title=prompt,
            default=list(options).index(default) if default in options else 0,
        )
        return picked[0] if picked else None
    choice = dialogs.request_choice(options, prompt, default=default)
    return None if choice is None else choice.key


def confirm(question: str) -> bool:
    """A yes or no whose default is no, for anything that cannot be taken back lightly."""
    return dialogs.request_confirmation(question, default=False)


def ask(prompt: str, default: str = "") -> str | None:
    """One line of text; None if cancelled or left empty."""
    text = dialogs.request_input(prompt, default_text=default)
    if text is None or not text.strip():
        return None
    return text.strip()


def heading(title: str, readback: str, shown: bool) -> str:
    """A list's heading: its title, then what the list says of itself (the core's readback:
    the query understood, the count, its notices), unless nothing is listed, which the empty
    list says instead, once. Joined by the core as it joins the list it describes
    (`list_heading`, `ListShown::heading`): taken from the title this screen gives the list, since
    a filter typed over the tasks is named here as the core's `query` word ("Query") while the app
    names its place Tasks."""
    if not shown:
        return title
    return native().list_heading(title, readback)


def empty_then(session: Session, said, adds: str):
    """What an empty list says: the list's own words (`said()`, the core's readback), then the key
    of the screen's own action `adds` (`new-task`, `new-block`) where the place offers it now, joined
    as the core joins parts of a prompt (`prompt_of`)."""

    def empty() -> str:
        adding = next((action for action in session.view().screen_actions if action.id == adds and action.enabled), None)
        return native().prompt_of([part for part in (said(), native().press_to_add(adding.letter) if adding else "") if part])

    return empty
