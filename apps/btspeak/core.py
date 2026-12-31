"""Lumenna's core, in this process: the store and the Crux app beside it, through BoltFFI.

The core is a CPython extension (`lumenna_app`) that `build-core.sh` builds from
`crates/ffi` and unpacks into `native/` beside this file, the same core Android runs. The
app holds everything a screen used to decide — which row is in hand, what is folded, which
question is open, what a form starts from and what saving sends, the proposals, pairing — and
words every line in this device's clock. A screen here draws what it shows and sends what the
person did.

Each change the app makes arrives as a turn, on a thread of the app's own: the view, its lines
and what to say. They queue here, and the menus, which block in the device's dialogs, take
them in when they wake (`Session`).
"""

from __future__ import annotations

import atexit
import functools
import locale
import os
import queue
import socket
import sys
import threading
import time
import weakref
from pathlib import Path

NATIVE = Path(__file__).resolve().parent / "native"
sys.path.insert(0, str(NATIVE))

try:
    import lumenna_app as core  # noqa: E402
except ImportError as error:  # pragma: no cover - a checkout not yet built
    core = None
    _missing = str(error)
else:
    _missing = ""


class LumennaError(Exception):
    """Something the core refused, or a core that is not there: its sentence, to be said."""

    def __init__(self, message: str) -> None:
        super().__init__(message)
        self.message = message


def refused(error: Exception) -> str:
    """The core's sentence for what it refused: a `LumennaError`'s `reason`, written to be said."""
    return getattr(error, "reason", None) or getattr(error, "message", None) or str(error)


def profile_directory() -> Path:
    """Where the store lives, by the same rule `lum` uses.

    `LUMENNA_PROFILE` first, then the platform data directory, which on Linux is
    `$XDG_DATA_HOME/lumenna`, or `~/.local/share/lumenna` when that is unset; as the
    `directories` crate does, a relative `XDG_DATA_HOME` is ignored. It has to match `lum`
    exactly: the daemon syncing this device opens the same store.
    """
    explicit = os.environ.get("LUMENNA_PROFILE")
    if explicit:
        return Path(explicit)
    data_home = os.environ.get("XDG_DATA_HOME", "")
    base = Path(data_home) if os.path.isabs(data_home) else Path.home() / ".local" / "share"
    return base / "lumenna"


def device_name() -> str:
    """What this device is called on others, as `lum` names it: the host's name without
    `.local`, else the core's name for a device with none."""
    module = native()
    return module.device_named(socket.gethostname(), module.ThisDevice.DEVICE)


@functools.cache
def words():
    """Every fixed word the app draws, the core's (`ShellWords`), in sentence case as a BTSpeak
    calls itself: asked for once, so no word is written here."""
    module = native()
    return module.shell_words(module.Capitals.SENTENCE, module.ThisDevice.DEVICE)


def could_not_start(reason: str) -> str:
    """What is said when Lumenna could not start: the core's words, unless the core itself is
    what is missing, which then says so alone."""
    return native().could_not_start(reason) if core is not None else reason


def native():
    """The core's module, or why it cannot be loaded."""
    if core is None:
        raise LumennaError(
            f"Lumenna's core is not built for this Python: run apps/btspeak/build-core.sh. ({_missing})"
        )
    return core


#: The apps open, and what they still hold of Python's: a thread of the app's own lets go of the
#: shell and the locale once the app is released.
_OPEN: weakref.WeakSet = weakref.WeakSet()
_HELD: weakref.WeakSet = weakref.WeakSet()


@atexit.register
def _let_go() -> None:
    """Releases every app still open as Python ends, and waits for its thread to let go of what
    it holds: one that did so once Python was gone brought the process down as it exited."""
    for core in list(_OPEN):
        core.close()
    deadline = time.monotonic() + 5
    while len(_HELD) and time.monotonic() < deadline:
        time.sleep(0.002)


class _Shell:
    """Where the app's turns arrive, on its own thread: queued for the menus."""

    def __init__(self, turns: queue.Queue, arrived: threading.Event) -> None:
        _HELD.add(self)
        self._turns = turns
        self._arrived = arrived

    def turn(self, turn) -> None:
        self._turns.put(turn)
        self._arrived.set()


def follow_locale() -> None:
    """Has dates and times read as the device's locale writes them: Python starts with only its
    characters following it (`LC_CTYPE`), so until this `nl_langinfo` gives the C locale's, which
    are the United States'. A locale the device names and lacks leaves them so."""
    try:
        locale.setlocale(locale.LC_TIME, "")
    except locale.Error:
        pass


class _Locale:
    """This device's clock and dates, for the lines the core words: the Time Format setting,
    and the day as a person says it. "Today" and when to give the year are the core's."""

    def __init__(self) -> None:
        _HELD.add(self)

    def time(self, hour: int, minute: int) -> str:
        import rows  # here: rows reads the device's settings

        return rows.clock(f"{hour:02d}:{minute:02d}")

    def date(self, year: int, month: int, day: int, with_year: bool) -> str:
        """The date as the device's locale writes one, its weekday and month named: the order of
        day, month and year is the locale's (`D_FMT`), "Sunday, November 15" in the United
        States and "Sunday 15 November" in Britain, as every platform's own formatter has it."""
        import datetime

        when = datetime.date(year, month, day)
        try:
            order = locale.nl_langinfo(locale.D_FMT)
        except (AttributeError, ValueError):
            order = "%d/%m/%Y"
        at = {code: order.find(code) for code in ("%d", "%m", "%b", "%e")}
        day_at = min((i for code, i in at.items() if code in ("%d", "%e") and i >= 0), default=0)
        month_at = min((i for code, i in at.items() if code in ("%m", "%b") and i >= 0), default=1)
        if month_at < day_at:
            said = f"{when:%A}, {when:%B} {when.day}"
            return f"{said}, {year}" if with_year else said
        said = f"{when:%A} {when.day} {when:%B}"
        return f"{said} {year}" if with_year else said


class HookHands:
    """What this device's hooks are given to act with (`HookHands`): a program, which the core runs, and
    a notification, which is given as a reminder is."""

    def abilities(self):
        module = native()
        return module.HookAbilities(runs=True, programs=module.HookPrograms.ANY, shortcuts=False, apps=False)

    def apps(self) -> list:
        return []

    def changed(self) -> None:
        """Always running, it looks of itself."""

    def notify(self, text: str) -> str | None:
        import reminders  # here: reminders imports this module

        reminders.chime()
        try:
            reminders.say(text)
        except Exception as error:  # noqa: BLE001 - kept with the hook, in the device's own words
            return str(error)
        return None

    # Never asked of a device that runs programs, and has no Shortcuts and no app to tell.
    def script(self, line: list[str], input: str) -> str | None:  # noqa: A002 - the core's name
        return None

    def shortcut(self, name: str, input: str) -> str | None:  # noqa: A002 - the core's name
        return None

    def message(self, package: str, message: str, told: list) -> str | None:
        return None


class Core:
    """One open store and the app over it."""

    #: What this device says it runs, in pairing.
    PLATFORM = "btspeak"

    def __init__(self, profile: Path | None = None) -> None:
        module = native()
        follow_locale()
        self.profile = Path(profile or profile_directory())
        self.profile.mkdir(parents=True, exist_ok=True)
        try:
            self.device = module.Device(str(self.profile))
        except Exception as error:  # noqa: BLE001 - the core's own refusal
            raise LumennaError(native().store_unopened(refused(error))) from error
        # Before the app starts, so its settings list them.
        self.device.run_hooks_with(HookHands())
        self.turns: queue.Queue = queue.Queue()
        self.arrived = threading.Event()
        self._locale = _Locale()
        self._shell = _Shell(self.turns, self.arrived)
        self.app = module.App(self.device, self.PLATFORM, self._locale, self._shell)
        _OPEN.add(self)

    def close(self) -> None:
        """Releases the app, whoever still holds it: nothing can be asked of it after."""
        # BoltFFI's objects are released as Python collects them, or here, whichever is first.
        self.app.__del__()
        self._shell = self._locale = None

    #: How often an automatic backup is looked for, in seconds: whether one is due is the
    #: core's, by the device's `backup-every`.
    BACKUP_EVERY = 3600

    def back_up_while_running(self, failed=lambda said: None) -> None:
        """Takes the automatic backups, as `lum` does before a command: one at start if one is
        due, then looked for every hour, off the menus' thread since a Pi takes a while. One that
        fails is said through `failed`, in the core's words, and tried again next hour."""

        def run() -> None:
            while True:
                try:
                    self.device.back_up_if_due()
                except Exception as error:  # noqa: BLE001 - the core's refusal
                    failed(native().backup_failed(refused(error)))
                time.sleep(self.BACKUP_EVERY)

        threading.Thread(target=run, name="lumenna-backups", daemon=True).start()

    #: How long the app may take over what was sent it, in seconds, before it is taken to have
    #: stopped: a large import, a restore or erasing everything deleted takes a Pi minutes, and
    #: giving up on one ends the app in the middle of it.
    STILL_FOR = 600

    def still(self, timeout: float = STILL_FOR) -> None:
        """Waits until the app has done everything sent it and handed every turn on. What
        reaches other devices — a sync, a pairing — is not waited for."""
        deadline = time.monotonic() + timeout
        while not self.app.is_still():
            if time.monotonic() > deadline:
                raise LumennaError(words().stopped_responding)
            time.sleep(0.002)
