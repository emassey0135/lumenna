// The app, as the page holds it: the screen the worker last drew, and the way in.
//
// What is in hand, what is folded, which question is open and what to say are the app's
// (crates/app), run in the worker beside the store. The page sends what the person did; every
// turn that comes back — the reply to an event, or one the network or a sync pushes later — is
// applied the one way (`apply`): drawn, focus moved where the app put it if the app moved it,
// then said. No screen moves focus or speaks for a turn itself.

import * as Comlink from "comlink";
import { useSyncExternalStore } from "react";
import { core, whenStopped } from "./core";
import type { HeldView, Notice, Said, Screen, ShellEvent } from "./core";
import { FilePurpose, Side } from "./core";
import { landOn, rowOf } from "./landing";
import { say } from "./say";

let screen: Screen | undefined;
let shownSeq = 0;
let landed = 0;
/** How many commands have gone to a place or a day (`ViewModel::went`), as last landed. */
let went = 0;
/** Whether one has, and focus is still to go to its list: a question it asked has focus first. */
let going = false;
/** How many answers have been refused (`ViewModel::refusals`), as last said. */
let refusals = 0;
/** Each side list's landing, as last landed. */
const landedSides = new Map<Side, number>();
const listeners = new Set<() => void>();

/** Draws `next`, unless a newer screen is already drawn: a reply and a push can reach the page
 * in either order. Whether it was drawn. */
function show(next: Screen, seq?: number): boolean {
  if (seq !== undefined) {
    if (seq < shownSeq) return false;
    shownSeq = seq;
  }
  screen = next;
  for (const listener of listeners) listener();
  waitingForTurns = waitingForTurns.filter((waiting) => waiting.seq > shownSeq || waiting.done());
  return true;
}

/** Those waiting for a turn to be drawn (`drawnTo`). */
let waitingForTurns: { seq: number; done: () => void }[] = [];

/** Once turn `seq` has been drawn, or a newer one: the answer to an event and the turns it left
 * come by two ways, and in Firefox the answer is often first. Never waited on for long, since a
 * page is no worse off for going on with the screen it has. */
function drawnTo(seq: number): Promise<void> {
  if (seq <= shownSeq) return Promise.resolve();
  return new Promise((done) => {
    waitingForTurns.push({ seq, done });
    setTimeout(done, 1000);
  });
}

/** The screen as the app last drew it, outside a component. */
export const shown = (): Screen | undefined => screen;

/** The screen as the app last drew it; undefined until the store is open. */
export function useScreen(): Screen | undefined {
  return useSyncExternalStore(
    (listener) => {
      listeners.add(listener);
      return () => listeners.delete(listener);
    },
    () => screen,
  );
}

/** Offers `data` as a file to save, called `name`. */
function download(name: string, data: BlobPart, type: string) {
  const url = URL.createObjectURL(new Blob([data], { type }));
  const link = document.createElement("a");
  link.href = url;
  link.download = name;
  link.click();
  setTimeout(() => URL.revokeObjectURL(url), 10_000);
}

/** Gives a file to somebody else through the system's own share sheet, where the browser has one and
 * lets such a file through; else it is downloaded, to be sent as the person likes. */
async function share(name: string, data: BlobPart, type: string) {
  // The bare type: a browser that allows one by its type knows it without its parameters.
  const files = [new File([data], name, { type: type.split(";")[0] })];
  if (navigator.canShare?.({ files })) {
    try {
      return await navigator.share({ files });
    } catch (error) {
      // Closed with nothing chosen: done with.
      if (error instanceof DOMException && error.name === "AbortError") return;
    }
  }
  download(name, data, type);
}

/** Opens the browser's print dialog on `page`, a document of the core's that runs nothing, in a frame of
 * its own that nobody sees or tabs to. It goes when the next one comes: a browser may still be printing
 * from it once the dialog has closed. */
function print(page: Uint8Array) {
  document.querySelector("iframe[data-print]")?.remove();
  const frame = document.createElement("iframe");
  frame.dataset.print = "";
  frame.setAttribute("aria-hidden", "true");
  frame.tabIndex = -1;
  // Laid out, or Safari and Firefox print nothing of it.
  frame.style.cssText = "position:fixed;left:-100vw;width:100vw;height:100vh;border:0;visibility:hidden";
  frame.onload = () => {
    // Printed by some browsers only while it has focus, which goes back to where the person was: a key
    // pressed after would go to a frame nobody sees.
    const before = document.activeElement;
    const back = () => document.activeElement === frame && before instanceof HTMLElement && before.focus();
    frame.contentWindow?.addEventListener("afterprint", back);
    frame.contentWindow?.focus();
    frame.contentWindow?.print();
    back();
  };
  frame.srcdoc = new TextDecoder().decode(page);
  document.body.append(frame);
}

/** A reminder due's own buttons: not its text, a button before them that opens what it is about. */
const DUE_BUTTON = "[data-button]";

/** The reminder `id` the page shows, its first button in focus: a notification's click. */
function showReminder(id: string) {
  window.focus();
  document.getElementById(`due-${id}`)?.querySelector<HTMLElement>(DUE_BUTTON)?.focus();
}

// A click on a notification the service worker showed comes back here (public/sw.js).
// It asks first which tab has the store, and so the reminders: one waiting for it has neither.
navigator.serviceWorker?.addEventListener("message", (event: MessageEvent<{ reminder?: string; holding?: true }>) => {
  if (event.data?.holding) event.ports[0]?.postMessage(screen !== undefined);
  if (event.data?.reminder) showReminder(event.data.reminder);
});

/** Shows a notification, where the browser allows: the page has the reminder either way.
 * Through the service worker where there is one, since an installed app on Android may
 * show none any other way. */
function notify(notice: Notice) {
  try {
    if (!("Notification" in window) || Notification.permission !== "granted") return;
    if (navigator.serviceWorker?.controller) {
      void navigator.serviceWorker.ready.then((worker) => worker.showNotification(notice.title, { body: notice.text, tag: notice.id }));
      return;
    }
    const shown = new Notification(notice.title, { body: notice.text, tag: notice.id });
    shown.onclick = () => {
      showReminder(notice.id);
      shown.close();
    };
  } catch {
    // A notification the browser will not show; the page has it.
  }
}

const frame = () => new Promise<void>((resolve) => requestAnimationFrame(() => resolve()));
const dialogOpen = () => document.querySelector('[role="dialog"], [role="alertdialog"]') !== null;

/** Whether the screen has a dialog of the app's open, which has focus and keeps it. */
function appDialog(s: Screen): boolean {
  return Boolean(s.asking || s.blockForm || s.proposal || s.reminders || s.line);
}

/** Where focus was when the last dialog opened: where React Aria gives it back as it closes. */
let opener: Element | null = null;

/** The last element focus was on outside every dialog. */
let outside: Element | null = null;

function noteOpeners() {
  document.addEventListener("focusin", (event) => {
    const target = event.target as Element | null;
    const into = target?.closest('[role="dialog"], [role="alertdialog"]');
    if (!into) {
      outside = target;
      return;
    }
    const from = event.relatedTarget as Element | null;
    if (from) {
      if (!from.closest('[role="dialog"], [role="alertdialog"]')) opener = from;
    } else if (outside?.isConnected && !outside.closest('[role="dialog"], [role="alertdialog"]')) {
      // Safari's engine leaves `relatedTarget` empty as a dialog takes focus: where focus last
      // was outside every dialog stands for it.
      opener = outside;
    }
  });
  // A dialog closing gives focus back where it was opened from, which React Aria does in
  // Chromium; in Safari's engine focus fell to the page's body instead. Watched for by the dialog
  // leaving the page, since there a dialog removed with focus inside it says nothing of focus.
  let open = false;
  new MutationObserver(() => {
    const now = Boolean(document.querySelector('[role="dialog"], [role="alertdialog"]'));
    if (now === open) return;
    open = now;
    if (now) return;
    const back = opener;
    // Only once focus has stayed lost for a while: React Aria gives it back, or a turn lands it
    // on a row the dialog made (`land`), within a few frames, and either comes first.
    let lostFor = 0;
    let frames = 0;
    const look = () => {
      if (document.querySelector('[role="dialog"], [role="alertdialog"]')) return;
      const lost = !document.activeElement || document.activeElement === document.body;
      lostFor = lost ? lostFor + 1 : 0;
      if (lostFor >= 10 && back instanceof HTMLElement && back.isConnected) return back.focus();
      if (++frames < 60) requestAnimationFrame(look);
    };
    requestAnimationFrame(look);
  }).observe(document.body, { childList: true, subtree: true });
}

/** How many moves to a row the person has made (`Focus`). */
let moves = 0;

const mainTree = () => document.querySelector<HTMLElement>(".app > main [role='treegrid']");

/**
 * Puts focus on the main list's row `key` if focus is still the list's to move, judged against
 * where it was when the turn arrived (`before`): on the same row of the list, lost (a row removed
 * under it), or given back by a dialog the turn closed, to where that dialog was opened from; or
 * from `anywhere`, for a command that went to the place or the day.
 * Focus the person has taken anywhere else since — another row, the details, the sidebar, a
 * dialog of the page's own — stays, whenever they took it, and so does a row chosen since, though
 * focus was on it already (a dialog closing gave it back there).
 */
async function land(key: string | undefined, anywhere: boolean, before: Element | null) {
  const inDialog = Boolean(before?.closest('[role="dialog"], [role="alertdialog"]'));
  const beforeRow = mainTree()?.contains(before) ? rowOf(before) ?? "" : undefined;
  const back = opener;
  const moved = moves;
  const free = () => {
    if (moves !== moved) return false;
    if (anywhere) return true;
    const now = document.activeElement;
    if (!now || now === document.body) return true;
    if (inDialog && (now === before || now === back || now.closest('[role="dialog"], [role="alertdialog"]'))) return true;
    const tree = mainTree();
    if (beforeRow === undefined || !tree?.contains(now)) return false;
    // The same row, the list itself, or wherever React Aria put focus when the row went.
    const gone = beforeRow !== "" && !tree.querySelector(`[role="row"][data-key="${CSS.escape(beforeRow)}"]`);
    return now === tree || gone || (rowOf(now) ?? "") === beforeRow;
  };
  // A dialog the turn closed leaves, and gives focus back where it was, first.
  for (let tries = 0; tries < 30 && dialogOpen(); tries++) await frame();
  if (dialogOpen() || !free()) return;
  // React Aria gives focus back a frame after the dialog has gone.
  if (inDialog) {
    await frame();
    await frame();
  }
  // The place may have changed: its list is drawn a frame or two later.
  for (let tries = 0; tries < 10 && !mainTree(); tries++) await frame();
  // The row in hand now: a move the person reported since is the app's latest word.
  await landOn(mainTree, screen?.focus ?? key, free);
}

/** Puts focus back on the row in hand once the page is drawn again after an error, or leaves it to
 * the dialog that is open. */
export function returnToList(): void {
  const free = () => !dialogOpen() && (!document.activeElement || document.activeElement === document.body);
  void landOn(mainTree, screen?.focus ?? undefined, free);
}

/** Puts focus on the main list's row in hand, for a click on what stands for it elsewhere. */
export const focusList = (): void => void landOn(mainTree, screen?.focus ?? undefined);

/** Each list beside the main one: its row in hand, the element it lives in, and its row by key
 * (with nothing in hand, what focus goes to instead: a reminder list's Add Reminder). */
function sides(s: Screen): [Side, HeldView, HTMLElement | null, (key: string | undefined) => HTMLElement | null][] {
  const sidebar = document.querySelector<HTMLElement>(".app nav [role='treegrid']");
  const reminders = document.querySelector<HTMLElement>("[data-list='reminders']");
  const devices = document.querySelector<HTMLElement>("[data-list='devices']");
  const due = document.querySelector<HTMLElement>("[data-list='due']");
  return [
    [Side.Sidebar, s.sidebarHeld, sidebar, (key) => (key ? sidebar?.querySelector<HTMLElement>(`[role="row"][data-key="${CSS.escape(key)}"]`) ?? null : null)],
    [
      Side.Reminders,
      s.remindersHeld,
      reminders,
      // A reminder's first button, or for one with none (a default) or none in hand, Add Reminder.
      (key) =>
        (key ? reminders?.querySelector<HTMLElement>(`[data-key="${CSS.escape(key)}"] button`) : null) ??
        reminders?.querySelector<HTMLElement>("[data-adding] button") ??
        null,
    ],
    [Side.Devices, s.devicesHeld, devices, (key) => (key ? devices?.querySelector<HTMLElement>(`[role="option"][data-key="${CSS.escape(key)}"]`) ?? null : null)],
    // A reminder due's first button.
    [Side.Due, s.dueHeld, due, (key) => (key ? due?.querySelector<HTMLElement>(`[data-key="${CSS.escape(key)}"] ${DUE_BUTTON}`) ?? null : null)],
  ];
}

/**
 * Puts focus on a side list's row in hand, if focus is still that list's to move: it was in the
 * list when the turn arrived, or lost, or in a dialog the turn closes (a confirmation asked from
 * a row), and has not been taken anywhere else since.
 */
async function landSide(within: () => HTMLElement | null, row: () => HTMLElement | null, before: Element | null) {
  const fromDialog = Boolean(before?.closest('[role="dialog"], [role="alertdialog"]')) && !within()?.contains(before);
  const free = () => {
    const now = document.activeElement;
    if (!now || now === document.body || now === before) return true;
    if (fromDialog && opener && now === opener) return true;
    return Boolean(within()?.contains(now));
  };
  if (!(before === null || before === document.body || within()?.contains(before) || fromDialog)) return;
  for (let tries = 0; tries < 30 && fromDialog && dialogOpen(); tries++) await frame();
  for (let tries = 0; tries < 20; tries++) {
    if (!free()) return;
    const found = row();
    if (found) {
      found.focus();
      return;
    }
    await frame();
  }
}

/** What was said last: each turn's words wait for those of the turn before. */
let speaking: Promise<void> = Promise.resolve();

/** Opens `address` beside this tab, which stays on the store; a number to call goes to whatever the
 * system calls with, which leaves the page where it is. Whether the browser let it: the press that
 * asked is a moment old by now, which browsers allow, but a setting may block it. */
function openOutside(address: string): boolean {
  if (!/^https?:/i.test(address)) {
    window.location.href = address;
    return true;
  }
  const tab = window.open(address, "_blank");
  // What it shows is not Lumenna's, so it is given no way back to this page.
  if (tab) tab.opener = null;
  return tab !== null;
}

/** Applies a turn: draws it, saves its files, shows its notifications, lands focus if the app
 * moved it, then says what it says, after focus so the move does not cut it off, and after what
 * the turn before says, which may still be landing. A turn older
 * than the screen drawn is dropped, but for one that came `early`, before the first screen was
 * drawn, whose screen that one already holds and whose files and words are still owed. */
function apply(turn: Said, early = false): Promise<void> {
  const drawn = show(turn.screen, turn.seq);
  if (!drawn && !early) return Promise.resolve();
  for (const file of turn.files) {
    const bytes = file.bytes as Uint8Array<ArrayBuffer>;
    if (file.purpose === FilePurpose.Share) void share(file.name, bytes, file.kind);
    else if (file.purpose === FilePurpose.Print) print(bytes);
    else download(file.name, bytes, file.kind);
  }
  for (const notice of turn.notices) notify(notice);
  const s = turn.screen;
  const said = [...turn.said];
  for (const opening of turn.opening) if (!opening.addresses.some(openOutside)) said.push(opening.unopened);
  if (drawn && s.refusals > refusals) {
    refusals = s.refusals;
    // Shown at its field, which a screen reader is told nothing of; a form's reason is an alert.
    if (s.asking?.refusal) said.push(s.asking.refusal);
  }
  const landing = drawn ? landTurn(s, document.activeElement) : Promise.resolve();
  speaking = Promise.all([speaking, landing.catch(() => undefined)]).then(() => said.forEach(say));
  return speaking;
}

/** Lands focus where a turn that drew `s` puts it, `before` being where it was as it came. */
async function landTurn(s: Screen, before: Element | null) {
  if (s.went > went) {
    went = s.went;
    // One of the screen's own buttons keeps focus, to be pressed again: Next day, Next day.
    if (!before?.closest("[data-screen-actions]")) going = true;
  }
  if ((s.landing > landed || going) && !appDialog(s)) {
    const anywhere = going;
    going = false;
    landed = s.landing;
    await land(s.focus ?? undefined, anywhere, before);
  }
  landed = Math.max(landed, s.landing);
  for (const [side, held] of sides(s)) {
    if (held.landing <= (landedSides.get(side) ?? 0)) continue;
    landedSides.set(side, held.landing);
    // The list and its row in hand as drawn by the time it lands: a later turn may have moved it.
    const now = () => sides(screen ?? s).find(([named]) => named === side)!;
    await landSide(() => now()[2], () => now()[3](now()[1].focus ?? undefined), before);
  }
}

/** Starts drawing, once the store is open, and listens for the turns the network brings. */
export async function start(): Promise<void> {
  noteOpeners();
  // Listening first, so no turn falls between the screen read and the listening; those that come
  // before the first screen is drawn wait for it.
  let early: Said[] | undefined = [];
  await core.listen(Comlink.proxy((turn: Said) => void (early ? early.push(turn) : apply(turn))));
  const first = await core.now();
  const s = first.screen;
  landed = s.landing;
  went = s.went;
  refusals = s.refusals;
  landedSides.set(Side.Sidebar, s.sidebarHeld.landing);
  landedSides.set(Side.Reminders, s.remindersHeld.landing);
  landedSides.set(Side.Devices, s.devicesHeld.landing);
  show(s, first.seq);
  const waiting = early;
  early = undefined;
  for (const turn of waiting) await apply(turn, true);
}

/** Told once the core has stopped (`onStopped`), the page's one way of hearing it. */
let stopped = () => {};

/** Calls `then` if the core stops: its module trapped, or its worker is gone. Nothing sent is
 * answered or saved from then on. */
export function onStopped(then: () => void) {
  stopped = then;
  whenStopped(then);
}

let inFlight = 0;
let whenSettled: (() => void)[] = [];

async function tracked(sending: Promise<Said>): Promise<Said> {
  inFlight++;
  try {
    // Every turn it left is applied as it comes, through the listener.
    const answer = await sending;
    await drawnTo(answer.seq);
    return answer;
  } catch (error) {
    // The app says itself what it refuses; an event that fails is the core gone.
    stopped();
    throw error;
  } finally {
    if (--inFlight === 0) {
      const waiting = whenSettled;
      whenSettled = [];
      for (const resolve of waiting) resolve();
    }
  }
}

/** Sends what the person did. Its turns are applied as every turn is; the screen once the app is
 * still is handed back too, for a form that keeps its own value while typing is on its way. */
export function send(event: ShellEvent): Promise<Said> {
  if (event.tag === "Focus") moves++;
  return tracked(core.send(event));
}

/** The quick-add line as typed, the cursor a UTF-16 offset. */
export function typed(text: string, cursor: number): Promise<Said> {
  return tracked(core.typed(text, cursor));
}

/**
 * Once nothing sent is still on its way, and the screen it left has been drawn: so a key pressed
 * straight after Go to Trash acts in the trash, as the person pressed them, not in the place the
 * page still showed.
 */
export function settled(): Promise<void> {
  if (inFlight === 0) return Promise.resolve();
  return new Promise<void>((resolve) => whenSettled.push(resolve)).then(frame);
}

/** Takes in what another tab or process wrote, or a new minute: what it leaves is applied as
 * every turn is. */
export function refresh(): Promise<void> {
  return core.tick().catch((error) => {
    stopped();
    throw error;
  });
}
