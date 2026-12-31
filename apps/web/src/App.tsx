// The web client's window: places, the list for the place chosen, and the chosen
// task's details, as the desktop apps have them — here as landmarks, navigation, main and
// complementary, which screen readers move between with their own keys.

import { useEffect, useRef, useState } from "react";
import * as Comlink from "comlink";
import { Button } from "react-aria-components";
import { Questions } from "./Questions";
import { Proposals } from "./Proposal";
import { BlockForms } from "./BlockForm";
import { Blocks } from "./Blocks";
import { core } from "./core";
import type { Place } from "./core";
import { ActionKind } from "./core";
import { Day } from "./Day";
import { KeyboardShortcuts, asksForKeys, commandFor } from "./Keys";
import { defer, movePane, runCommand, useCommand } from "./commands";
import { Details } from "./Details";
import type { DetailsHandle } from "./Details";
import { Drawn, Stopped } from "./Drawn";
import { QuickAdd } from "./QuickAdd";
import { ReminderLists, RemindersDue, useDelivery } from "./Reminders";
import { say, useSaid } from "./say";
import { onStopped, refresh, send, settled, start, useScreen } from "./session";
import { PairingQuestion } from "./Devices";
import { Settings } from "./Settings";
import { Sidebar } from "./Sidebar";
import { TaskList } from "./TaskList";
import { useFolderBackups } from "./backups";
import { profile } from "./profile";
import { keyOn, keyPressed } from "./actions";
import { commandTitle, loadWords, words } from "./words";
import type { Words } from "./words";

/** A launch shortcut the page was opened with (the manifest's `/?launch=<id>`), or a link into Lumenna
 * (its `protocol_handlers`, whole in the same place), taken from the
 * address so a reload or a bookmark does not do it again, and handed to the app, which does it. */
async function launchFromAddress(): Promise<void> {
  const address = new URL(location.href);
  const taken = ["launch", ...SHARED].map((name) => {
    const value = address.searchParams.get(name);
    address.searchParams.delete(name);
    return value;
  });
  if (taken.every((value) => value === null)) return;
  history.replaceState(history.state, "", address);
  const [launch, title, text, link] = taken;
  void send({ tag: "Launch", value0: launch ?? (await core.captureLink(title ?? "", text ?? "", link ?? "")) });
}

/** Hands the app each file the installed app is opened with (the manifest's `file_handlers`), where the
 * browser has them: every time, since a window already open may be given another. */
function openFiles(): void {
  const { launchQueue } = window as { launchQueue?: { setConsumer(consumer: (launched: { files: readonly FileSystemFileHandle[] }) => void): void } };
  launchQueue?.setConsumer(async ({ files }) => {
    for (const handle of files) {
      const file = await handle.getFile();
      void send({ tag: "OpenFile", name: file.name, bytes: new Uint8Array(await file.arrayBuffer()) });
    }
  });
}

/** What another app shared with this one, as the manifest's `share_target` names each. */
const SHARED = ["shared-title", "shared-text", "shared-url"];

/** The shared commands that are the app's whole, whatever place is shown: each goes to it as its key. */
const APPS_OWN = [
  "go-today",
  "go-upcoming",
  "go-tasks",
  "go-blocks",
  "go-trash",
  "go-history",
  "go-review",
  "go-report",
  "go-weeks",
  "go-ahead",
  "show-week",
  "show-month",
  "show-quarter",
  "show-year",
  "previous-day",
  "next-day",
  "go-to-now",
  "go-to-day",
  "time-left",
  "print",
  "energy-today",
  "sync-now",
];

/** The Task menu's commands, each run on the task the person is at. */
const TASKS = ["mark-done", "put-in-block", "move-to-project"];

export function App() {
  const [ready, setReady] = useState(false);
  const [failure, setFailure] = useState<string | undefined>();
  const [stopped, setStopped] = useState(false);
  // The page is not drawn, an error having taken it away: its keys would act unseen.
  const [undrawn, setUndrawn] = useState(false);
  const keyed = ready && !undrawn;
  const [notice, setNotice] = useState<string | undefined>();
  // The core's words once its module has loaded, which may be before the store opens or fails to.
  const [said, setSaid] = useState<Words | undefined>();
  const screen = useScreen();
  const place: Place = screen?.place ?? { tag: "Tasks" };
  const [settingsOpen, setSettingsOpen] = useState(false);
  const [keysOpen, setKeysOpen] = useState(false);
  // Quick add, asked for and not yet open in the app.
  const [opening, setOpening] = useState(false);
  const details = useRef<DetailsHandle>(null);
  useDelivery(ready);
  useFolderBackups(ready);

  useEffect(() => {
    // The words need the core's module, not the store, so even a tab waiting on another's says
    // the core's.
    onStopped(() => setStopped(true));
    const read = loadWords();
    void read.then(() => setSaid(words()), () => undefined);
    // In a local-first app the browser may hold changes that are nowhere else yet: storage it
    // may evict under pressure is data loss. Ask for it to be kept, at once; whether it was is
    // said once the core's words are read.
    const kept = navigator.storage?.persist?.() ?? Promise.resolve(true);
    // Open in another tab, it says so until that tab is closed, then opens here.
    core.open(profile, Comlink.proxy((why: string) => setFailure(why))).then(
      () =>
        Promise.all([start(), read]).then(() => {
          setFailure(undefined);
          setReady(true);
          void launchFromAddress();
          openFiles();
          void kept.then((kept) => !kept && setNotice(words().storageMayBeCleared), () => undefined);
        }),
      (error: Error) => setFailure(error.message),
    );
  }, []);


  // What is due, counted on the installed app's icon, as a phone's apps show it: by the tab that
  // has the store, since one waiting for it knows of none.
  const dueCount = screen?.due?.length ?? 0;
  useEffect(() => {
    if (!ready || !("setAppBadge" in navigator)) return;
    void (dueCount > 0 ? navigator.setAppBadge(dueCount) : navigator.clearAppBadge()).catch(() => undefined);
  }, [ready, dueCount]);

  // The timer running, in the page's title: seen and asked for from any place, and from another
  // tab, as a tray or a menu bar item shows it on a desktop.
  const [timer, setTimer] = useState<string | null>(null);
  useEffect(() => {
    if (!ready) return;
    const look = () => void core.timerLine().then(setTimer, () => undefined);
    look();
    const looking = setInterval(look, 10_000);
    return () => clearInterval(looking);
  }, [ready, screen?.landing]);
  useEffect(() => {
    if (said) document.title = timer ? `${timer} – ${said.metadata.name}` : said.metadata.name;
  }, [timer, said]);

  // The app takes in whatever moved — another tab, `lum`, a sync, a minute — and draws it. One
  // tick with the worker at a time: a clock that jumps (a laptop waking, a test's) fires a burst
  // of these, and queued in front of a slow worker they held up everything sent after them.
  useEffect(() => {
    if (!ready) return;
    let ticking = false;
    const timer = setInterval(() => {
      if (ticking) return;
      ticking = true;
      void refresh().finally(() => (ticking = false));
    }, 1000);
    return () => clearInterval(timer);
  }, [ready]);

  // The shared keys, as the screen's Undo and Redo buttons send them.
  const undo = (redo: boolean) => void send(keyPressed(redo ? "redo" : "undo"));

  // Ctrl+Z undoes and Ctrl+Shift+Z or Ctrl+Y redoes, from anywhere but a field, where they
  // undo typing as they do in the desktop apps' fields, or a dialog, whose question is not the
  // store's. Command for Ctrl on a Mac.
  useEffect(() => {
    if (!keyed) return;
    const keys = (event: KeyboardEvent) => {
      if (!(event.ctrlKey || event.metaKey) || event.altKey) return;
      const key = event.key.toLowerCase();
      const redo = (key === "z" && event.shiftKey) || (key === "y" && !event.shiftKey);
      if (key !== "z" && !redo) return;
      const target = event.target as HTMLElement | null;
      if (target?.closest("input, textarea, [contenteditable='true'], [role='dialog'], [role='alertdialog']")) return;
      event.preventDefault();
      void undo(redo);
    };
    window.addEventListener("keydown", keys);
    return () => window.removeEventListener("keydown", keys);
  }, [keyed]);

  // "?" opens the keyboard shortcuts from anywhere but a field or a dialog. Taken before a
  // list sees it, where it would find a row by typing.
  useEffect(() => {
    if (!keyed) return;
    const keys = (event: KeyboardEvent) => {
      if (!asksForKeys(event)) return;
      event.preventDefault();
      event.stopPropagation();
      setKeysOpen(true);
    };
    window.addEventListener("keydown", keys, true);
    return () => window.removeEventListener("keydown", keys, true);
  }, [keyed]);

  // The shared commands, on the web's keys (Keys.tsx), from anywhere but a dialog, whose keys
  // are its own. The screen shown answers first; what it cannot, the window does here.
  useEffect(() => {
    let commands: Promise<void> = Promise.resolve();
    if (!keyed) return;
    const keys = (event: KeyboardEvent) => {
      const id = commandFor(event);
      if (!id) return;
      const target = event.target as HTMLElement | null;
      if (target?.closest("[role='dialog'], [role='alertdialog']")) return;
      event.preventDefault();
      event.stopPropagation();
      // In the order pressed, each once what the one before it sent has been answered and drawn:
      // keys pressed together all waited on one settling, and ran on the screen before the first
      // had changed it.
      commands = commands.then(() => settled()).then(() => void runCommand(id));
    };
    window.addEventListener("keydown", keys, true);
    return () => window.removeEventListener("keydown", keys, true);
  }, [keyed]);

  // Goes to `to` first, where the screen there runs command `id`.
  const thenRun = (to: Place, id: string) => defer(id, send({ tag: "Open", value0: to }));

  // Asked for, quick add stays open until the screen drawn has its line, or the app's answer has
  // none: that answer can come before the turn that draws the line, and in Firefox quick add
  // closed between the two, focus going back to the row and its field left without it. What it
  // sends is the shared key, as the screen's New task button does (ScreenActions.tsx).
  const newTask = () => {
    setOpening(true);
    void send(keyPressed("new-task")).then(
      (turn) => turn.screen.line || setOpening(false),
      () => setOpening(false),
    );
  };
  const lineShown = screen?.line != null;
  useEffect(() => {
    if (lineShown) setOpening(false);
  }, [lineShown]);
  useCommand("new-task", newTask, -1);
  useCommand("new-block", () => thenRun({ tag: "Today" }, "new-block"), -1);
  const openSettings = () => {
    setSettingsOpen(true);
    void send({ tag: "Settings", value0: { tag: "Open" } });
  };
  useCommand("settings", openSettings, -1);
  // The keyboard help, which the core marks the shell's own to show.
  useCommand("keyboard-help", () => setKeysOpen(true), -1);
  useCommand("filter", () => thenRun({ tag: "Tasks" }, "filter"), -1);
  // The app's own, from anywhere: a place or a day gone to, where focus lands in its list
  // (`went`, session.ts), what the timer has left, the day's energy check-in, a sync.
  for (const id of APPS_OWN) {
    // eslint-disable-next-line react-hooks/rules-of-hooks -- a fixed list, called in the same order every time
    useCommand(id, () => void send(keyPressed(id)), -1);
  }
  useCommand("next-pane", () => movePane(1), -1);
  useCommand("previous-pane", () => movePane(-1), -1);
  // The Task menu's commands: on the details' task while focus is in the details, else on what the
  // app has in hand. What each runs there, or why it runs nothing, is the core's; with nothing in
  // hand anywhere, the details' own words say so.
  for (const id of TASKS) {
    // eslint-disable-next-line react-hooks/rules-of-hooks -- a fixed list, called in the same order every time
    useCommand(id, () => {
      const inDetails = screen?.details && document.activeElement?.closest(".app > aside");
      if (!screen?.details && !screen?.focus) say(words().details.none);
      else void send(inDetails ? keyOn({ tag: "Details" }, id) : keyPressed(id));
    }, -1);
  }
  useCommand("save-task", () => say(words().details.none), -1);

  // The core stopped: nothing typed from here on would be kept, so nothing is left to type in.
  if (stopped) return <Stopped onStartAgain={() => location.reload()} />;
  if (failure) {
    return (
      <main className="app">
        {said && <h1>{said.metadata.name}</h1>}
        <p role="alert">{failure}</p>
      </main>
    );
  }
  if (!ready || !screen) {
    return <p role="status">{said?.opening}</p>;
  }

  return (
    <Drawn onStopped={setUndrawn}>
      <div className="app">
        <header>
          <h1>{words().metadata.name}</h1>
          {/* The screen's own actions are the screen's, above its rows (ScreenActions.tsx). These two
              are the app's, which a desktop's menu bar holds and a page has no menu bar for: the
              core lists them only on Home, which a browser does not show. */}
          <Button onPress={openSettings}>{commandTitle("settings")}</Button>
          <Button onPress={() => setKeysOpen(true)}>{commandTitle("keyboard-help")}</Button>
          {/* In the banner, so landmark navigation does not skip it. */}
          {notice && (
            <p className="notice" role="note">
              {notice}
            </p>
          )}
          <RemindersDue due={screen.due ?? []} />
        </header>
        <nav aria-label={words().places}>
          <Sidebar entries={screen.sidebar} place={place} onPlace={(to) => void send({ tag: "Open", value0: to })} />
        </nav>
        <main aria-label={screen.title}>
          {place.tag === "Today" ? (
            <Day screen={screen} />
          ) : place.tag === "Blocks" ? (
            <Blocks screen={screen} />
          ) : (
            <TaskList screen={screen} />
          )}
        </main>
        <aside aria-label={words().details.title}>
          <Details ref={details} screen={screen} />
        </aside>
        <StatusLine />
        <Settings
          isOpen={settingsOpen}
          onClose={() => {
            setSettingsOpen(false);
            void send({ tag: "Settings", value0: { tag: "Close" } });
          }}
          settings={screen.settings}
          devices={screen.devices}
          held={screen.devicesHeld}
        />
        <KeyboardShortcuts isOpen={keysOpen} onClose={() => setKeysOpen(false)} />
        <ReminderLists list={screen.reminders} />
        <PairingQuestion devices={screen.devices} />
        <Questions
          asking={screen.asking}
          form={(action) => {
            // A task's form is its details, beside the list; a sitting's, its task's.
            const opened = action.kind === ActionKind.EditTask ? send({ tag: "Details", value0: { tag: "Show", value0: action.target } }) : Promise.resolve();
            void opened.then(() => requestAnimationFrame(() => details.current?.focus()));
          }}
        />
        <Proposals proposal={screen.proposal} />
        <BlockForms form={screen.blockForm} refusals={screen.refusals} />
        <QuickAdd line={screen.line} opening={opening} onClose={() => setOpening(false)} />
      </div>
    </Drawn>
  );
}

/**
 * What the app last said, at the foot of the page, as the desktop apps keep a status line: for
 * someone who reads rather than hears it. Not a live region, since the announcer has said it
 * already; a screen reader still reads it there, in the page's footer.
 */
function StatusLine() {
  const said = useSaid();
  return (
    <footer className="status-line">
      <p>{said}</p>
    </footer>
  );
}
