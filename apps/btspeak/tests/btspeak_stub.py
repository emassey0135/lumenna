"""Stands in for the device's `BTSpeak` package when the tests run anywhere else.

The app imports `BTSpeak.dialogs` at module load, and that package exists only on a BTSpeak
or BTBraille device. Off the device this installs a `dialogs` that plays a **script**: each
dialog the app opens takes the next step and answers as a person would — choose the row that
says this, type that, say yes. A step of the wrong kind fails the test at once, naming what
the app asked for instead, so a test reads as the conversation a person would have.

On the device the real package is found first and this does nothing.
"""

from __future__ import annotations

import contextlib
import inspect
import sys
import time
import types
from typing import NamedTuple


class Choice(NamedTuple):
    key: object
    label: str


class MenuCommand:
    """One entry of a context menu or an application main menu, as the device has it."""

    def __init__(self, name, label, action, key="", dependency=None, hidden=False, shortcut="",
                 on_delete_key=False):
        self.name = name
        self.label = label
        self.action = action
        self.key = key
        self.dependency = dependency
        self.on_delete_key = on_delete_key

    def get_label(self, dialog) -> str:
        label = self.label(dialog) if callable(self.label) else self.label
        return f"{label}, {self.key}" if self.key else label

    def applies(self, dialog) -> bool:
        return self.dependency is None or self.dependency(dialog)


class DynamicMenuItem:
    """Records what a `DynamicMenuItem` was built with, with the device's defaults."""

    def __init__(self, title="", shortcut=None, action=None, delete=None, left=None, right=None,
                 hotkeys=None, dependency=None, idle=None, idle_timeout=4.0, hint=None,
                 navigation_title=None, braille_title=None):
        self.title = title
        self.shortcut = shortcut
        self.action = action
        self.delete = delete
        self.left = left
        self.right = right
        self.hotkeys = hotkeys or {}
        self.dependency = dependency
        self.hint = hint
        self.braille_title = braille_title

    def get_title(self) -> str:
        return self.title() if callable(self.title) else self.title

    def get_braille_title(self) -> str:
        """The device's: the braille title where there is one, else the title."""
        if self.braille_title is None:
            return self.get_title()
        return self.braille_title() if callable(self.braille_title) else self.braille_title


class InputField:
    def __init__(self, key, prompt, field_type="text", required=False, default_text="",
                 validate=None, format_hint="", choices=None, **_ignored):
        self.key = key
        self.prompt = prompt
        self.field_type = field_type
        self.required = required
        self.default_text = default_text
        self.validate = validate
        self.format_hint = format_hint
        self.choices = choices or []


class ScriptError(AssertionError):
    pass


class Script:
    """What the person does, step by step, and everything the app said back."""

    def __init__(self, steps):
        self.steps = list(steps)
        self.said: list[str] = []
        self.titles: list[str] = []
        self.menus: list[dict] = []
        self.shown: list = []
        self.offered: list[list[str]] = []
        self.prompts: list[str] = []
        #: What each line asked for started with.
        self.defaults: list[str] = []
        self.forms: list[list] = []
        #: When a `("wait", condition)` step gives up, once it has begun.
        self.waiting_until: float | None = None
        #: Each confirmation asked, with the answer Enter gives.
        self.confirmations: list[tuple[str, bool]] = []

    def take(self, kind: str, asked: str):
        if not self.steps:
            raise ScriptError(f"the script ran out; the app opened a {kind}: {asked}")
        step = self.steps.pop(0)
        if step[0] != kind:
            raise ScriptError(f"expected the app to open a {step[0]} for {step[1:]}, but it opened a {kind}: {asked}")
        return step[1:]

    def finished(self) -> bool:
        return not self.steps


script: Script | None = None


def _call(fn, menu=None, item=None):
    """Calls a menu function the way the device does, passing `menu` and `item` if asked."""
    names = inspect.signature(fn).parameters
    kwargs = {}
    if "menu" in names:
        kwargs["menu"] = menu
    if "item" in names:
        kwargs["item"] = item
    return fn(**kwargs)


class _Menu:
    """What a menu's commands are handed as `menu`: the rows and where the cursor is."""

    def __init__(self, menu):
        self.closed = False
        self.menu = menu
        self.selection = 0

    def close(self):
        self.closed = True


class DynamicMenuDialog:
    """The device's menu dialog, as a subclass sees it: built with `dynamic_menu`'s arguments and
    run, the script playing it as it plays `dynamic_menu`. `("title",)` presses T-Chord."""

    #: The dialog being played, for `("title",)`.
    current = None

    def __init__(self, menu, title=None, **arguments):
        self.menu = menu
        self.title = title
        self.arguments = arguments
        self.message = None
        self.is_running = True
        self.selection = arguments.get("default", 0)

    def close(self):
        self.is_running = False

    def _run_menu_fn(self, fn):
        return _call(fn, _Menu(self.menu), None)

    def on_AppMenu(self) -> bool:
        return False

    def on_TitleRead(self) -> bool:
        host = sys.modules["BTSpeak.host"]
        host.say(self.title or "", immediate=True, as_ui=True)
        sys.modules["BTSpeak.brl"].push_message(self.title or "")
        return True

    def run(self):
        before, DynamicMenuDialog.current = DynamicMenuDialog.current, self
        try:
            return dynamic_menu(self.menu, title=self.title, dialog=self, **self.arguments)
        finally:
            DynamicMenuDialog.current = before


def dynamic_menu(menu, title=None, exit_condition=None, refresh_interval=0, default=0,
                 context_menu=(), app_menu=(), app_menu_title="", global_keys=None,
                 empty_message=None, dialog=None, **_ignored):
    """A menu, played from the script:

    - `("menu", text)` presses Enter on the visible row whose title contains `text`;
      `("menu", text, "delete")` presses the delete keys on it;
    - `("context", text, label)` opens that row's context menu (M-Chord with Dot 7) and
      chooses the entry whose label contains `label` — failing if it is not offered there;
    - `("app", label)` opens the main menu (M-Chord) and chooses from it;
    - `("key", text, letter)` presses a letter on that row;
    - `text` may be a row's place in the menu instead, where two rows say the same;
    - `("move", text)` moves the cursor to that row and does nothing there; `("do", function)` is
      something happening elsewhere while the menu is up, `function` called;
    - `("back",)` leaves; `("wait",)` stays until the exit condition fires, as the real menu
      would on its refresh.

    Over a dialog with a menu bar of its own (one answering M-Chord, `on_AppMenu`), `("app", label)`
    opens the bar and chooses `label` in its first menu; `("bar",)` opens it alone, for the steps
    after to play it, where `("tab",)` and `("shift-tab",)` move between its menus.
    """
    script.titles.append(title() if callable(title) else (title or ""))
    selection = default
    handle = _Menu(menu)
    script.menus.append({
        "context": context_menu, "app": app_menu, "keys": dict(global_keys or {}), "empty": empty_message,
        "rows": [item.get_title() for item in menu],
        # The row it opens on, and the rows themselves.
        "at": default, "items": menu,
        # What each row says after it, as the device says a row's hint: by the row's title.
        "hints": {item.get_title(): item.hint for item in menu if item.hint},
        "announced": _ignored.get("announce_title", True),
    })
    while True:
        if exit_condition and exit_condition():
            return Choice(selection, "")
        if not script.steps:
            raise ScriptError(f"the script ran out in the menu {title!r}")
        kind = script.steps[0][0]
        if kind == "back":
            script.steps.pop(0)
            return None
        if kind in ("tab", "shift-tab") and dialog is not None:
            script.steps.pop(0)
            (dialog.on_Tab if kind == "tab" else dialog.on_ShiftTab)()
            return None
        if kind in ("app", "bar") and dialog is not None and type(dialog).on_AppMenu is not DynamicMenuDialog.on_AppMenu:
            step = script.steps.pop(0)
            if kind == "app":
                script.steps.insert(0, ("menu", step[1]))
            selected = [i for i, it in enumerate(menu) if it.dependency is None or it.dependency()]
            # Over the row the cursor is on, as the device has it.
            handle.selection = selection if selection in selected else selected[0] if selected else 0
            dialog.selection = handle.selection
            dialog.on_AppMenu()
            if isinstance(dialog.message, str) and dialog.message:
                script.said.append(dialog.message)
            if exit_condition and exit_condition():
                return Choice(selection, "")
            continue
        if kind == "title":
            script.steps.pop(0)
            (DynamicMenuDialog.current or DynamicMenuDialog(menu, title)).on_TitleRead()
            continue
        if kind == "wait":
            # With a condition, the menu is waited on however often it is drawn again before that
            # holds: a tick's turn redraws it with nothing new.
            until = script.steps[0][1] if len(script.steps[0]) > 1 else None
            deadline = time.monotonic() + 60
            if until is not None:
                deadline = script.waiting_until = script.waiting_until or deadline
            while not (exit_condition and exit_condition()):
                if time.monotonic() > deadline:
                    raise ScriptError(f"the menu {title!r} never moved on: {[item.get_title() for item in menu]}")
                time.sleep(0.05)
            if until is None or until():
                script.steps.pop(0)
                script.waiting_until = None
            return Choice(selection, "")
        visible = [i for i, it in enumerate(menu) if it.dependency is None or it.dependency()]

        def row(text):
            if isinstance(text, int):
                handle.selection = text
                return menu[text]
            found = [i for i in visible if text in menu[i].get_title()]
            if not found:
                rows = [menu[i].get_title() for i in visible]
                raise ScriptError(f"no row says {text!r} in {title!r}: {rows}")
            handle.selection = found[0]
            return menu[found[0]]

        if kind in ("move", "do"):
            _, what = script.steps.pop(0)
            if kind == "do":
                what()
            else:
                row(what)
                selection = handle.selection
            continue

        def command(commands, label, where):
            offered = [c for c in commands if c.applies(handle)]
            for c in offered:
                if label in c.get_label(handle):
                    return c
            raise ScriptError(f"no {label!r} in the {where} of {title!r}: {[c.get_label(handle) for c in offered]}")

        if kind == "context":
            _, text, label = script.steps.pop(0)
            item = row(text)
            fn, = (command(context_menu, label, "context menu").action,)
        elif kind == "app":
            _, label = script.steps.pop(0)
            item = menu[handle.selection] if menu else None
            fn = command(app_menu, label, "main menu").action
        elif kind == "key":
            _, text, letter = script.steps.pop(0)
            item = row(text)
            if letter not in (global_keys or {}):
                raise ScriptError(f"{letter!r} does nothing in {title!r}: {sorted(global_keys or {})}")
            fn = global_keys[letter]
        else:
            text, *verb = script.take("menu", title)
            item = row(text)
            fn = getattr(item, verb[0] if verb else "action")
            if fn is None:
                raise ScriptError(f"{text!r} has no {verb or 'action'}")
        selection = handle.selection
        said = _call(fn, handle, item)
        if isinstance(said, str) and said:
            script.said.append(said)
        if handle.closed:
            return Choice(selection, item.get_title())


def request_choice(choices, prompt="", default=None, **_ignored):
    """`("choose", text)` picks the choice whose label contains `text`; `("choose", None)`
    cancels."""
    options = dict(choices) if isinstance(choices, dict) else {c: c for c in choices}
    script.offered.append(list(options.values()))
    script.prompts.append(prompt)
    (text,) = script.take("choose", f"{prompt}: {list(options.values())}")
    if text is None:
        return None
    for key, label in options.items():
        if text in label:
            return Choice(key, label)
    raise ScriptError(f"no choice says {text!r} for {prompt!r}: {list(options.values())}")


class _InputField:
    """What a hotkey is handed in place of the device's `InputDialog`: its field, in computer
    braille, its cursor within it, and its grade."""

    input_grade = 0

    def __init__(self, field):
        self.field = field
        self._cursor = len(field)
        self.selected = False

    def field_as_text(self, candidate=None):
        return self.field if candidate is None else candidate

    def cursor(self, offset=None, absolute=None):
        if offset:
            self._cursor += offset
        elif absolute is not None:
            self._cursor = absolute
        return self._cursor

    def update_content(self):
        pass


def request_input(prompt, default_text="", hotkeys=None, **_ignored):
    """`("input", text)` types `text`; None cancels; `...` accepts what was offered.
    `("key", key, typed)` types `typed`, then presses `key`, which a hotkey answers, and the
    dialog stays open with what it left there; `...` in the next `input` accepts that."""
    script.prompts.append(prompt)
    script.defaults.append(default_text)
    field = default_text
    while script.steps and script.steps[0][0] == "key":
        _, key, typed = script.steps.pop(0)
        dialog = _InputField(typed)
        function = (hotkeys or {}).get(key)
        if function is None:
            raise ScriptError(f"nothing answers {key!r} in {prompt!r}; it binds {list(hotkeys or {})}")
        # What it says the device speaks; the stub has no speech to hand it to.
        function(dialog)
        field = dialog.field
    (text,) = script.take("input", prompt)
    return field if text is Ellipsis else text


def request_form(fields, **_ignored):
    """`("form", {key: value})` fills those fields and leaves the rest as offered; None
    cancels the form."""
    script.forms.append(list(fields))
    (answers,) = script.take("form", [f.key for f in fields])
    if answers is None:
        return None
    result = {}
    for f in fields:
        if f.field_type == "choice":
            keys = list(f.choices) if isinstance(f.choices, dict) else f.choices
            result[f.key] = f.default_text if f.default_text in keys else keys[0]
        else:
            result[f.key] = f.default_text
    unknown = set(answers) - set(result)
    if unknown:
        raise ScriptError(f"the form has no {unknown}; it has {list(result)}")
    result.update(answers)
    return result


def request_confirmation(question, default=True, **_ignored):
    script.confirmations.append((question, default))
    (answer,) = script.take("confirm", question)
    return answer


def show_message(message, wait=True, **_ignored):
    script.said.append(message if isinstance(message, str) else " ".join(message))


def view_lines(lines, wrap=False, line=1):
    script.shown.append(list(lines) if not isinstance(lines, str) else [lines])


def view_file(file, use_markdown=False, help_dir=None, help_topic="", **_ignored):
    """The device's viewer: what it was handed is kept, to be checked."""
    script.shown.append([str(file)])


def request_file(start_dir, extensions=None, prompt="", **_ignored):
    (path,) = script.take("file", prompt)
    return path


def request_directory(start_dir, prompt="", **_ignored):
    (path,) = script.take("directory", prompt)
    return path


@contextlib.contextmanager
def activity(message=None, stdscr=None):
    yield


#: The device's settings, as `BTSpeak.settings.getValue` reads them; a test may change one.
device_settings = {"time-format": "24-hour"}

#: What the device was given to say, to braille and to play, in order, as `(kind, what)`.
given: list = []

#: The device's clipboard, as one string.
_clipboard = [""]


def install() -> None:
    try:
        import BTSpeak  # noqa: F401
        return
    except ImportError:
        pass
    host = types.ModuleType("BTSpeak.host")
    host.push_app_context = lambda *a, **k: None
    host.pop_app_context = lambda *a, **k: None
    host.get_help_topic = lambda: ""
    host.say = lambda text, *a, **k: given.append(("say", text))

    def say_brl(text, *a, **k):
        # As the device's: speech, then the display's message.
        given.append(("say", text))
        given.append(("braille", text))

    host.say_brl = say_brl
    host.getDataDirectory = lambda: "/BTSpeak/Data"
    brl = types.ModuleType("BTSpeak.brl")
    brl.push_message = lambda text, *a, **k: given.append(("braille", text))
    dialogs = types.ModuleType("BTSpeak.dialogs")
    for name, value in list(globals().items()):
        if name in {"Choice", "DynamicMenuItem", "DynamicMenuDialog", "MenuCommand", "InputField", "dynamic_menu", "request_choice",
                    "request_input", "request_form", "request_confirmation", "show_message",
                    "view_lines", "view_file", "request_file", "request_directory", "activity"}:
            setattr(dialogs, name, value)
    clipboard = types.ModuleType("BTSpeak.clipboard")
    clipboard.copy = lambda text, isbraille, append=False: _clipboard.__setitem__(0, text) or "copied"
    clipboard.paste = lambda isbraille, size, multiline=True: ("pasted", _clipboard[0][:size])
    settings = types.ModuleType("BTSpeak.settings")
    settings.getValue = lambda setting: device_settings.get(setting, "")
    web = types.ModuleType("BTSpeak.web")
    web.open_in_chosen_browser = lambda url, confirm=False: given.append(("opened", url))
    package = types.ModuleType("BTSpeak")
    package.web = web
    package.dialogs = dialogs
    package.host = host
    package.clipboard = clipboard
    package.settings = settings
    package.brl = brl
    sys.modules["BTSpeak"] = package
    sys.modules["BTSpeak.dialogs"] = dialogs
    sys.modules["BTSpeak.host"] = host
    sys.modules["BTSpeak.clipboard"] = clipboard
    sys.modules["BTSpeak.settings"] = settings
    sys.modules["BTSpeak.brl"] = brl
    sys.modules["BTSpeak.web"] = web


def play(steps) -> Script:
    """Starts a script; the dialogs play it from now on."""
    global script
    script = Script(steps)
    return script
