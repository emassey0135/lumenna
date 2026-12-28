// Automatic backups into a folder the person chooses, through the File System Access API
// (Chromium's), in a tab as much as installed: without it a browser takes no backups by itself.
// When one is due, which backups to remove, the file's name and what it says are the core's;
// this keeps the folder's handle, in IndexedDB, which can hold one, and writes there. The
// browser may ask again, after a restart, before writing: until it is allowed, nothing is.
//
// A real erasure, here or taken in from another device, begins another generation of the
// store's history, and every backup taken before it holds what was erased. Every other device's
// host deletes its own and takes one afresh; it cannot reach this folder, so this does the same
// here. Which generation a folder's backups were taken of, and which an erasure could not remove,
// are kept with that folder, though another is chosen or backing up is stopped: neither says
// anything of another folder's files. Each profile keeps its own, and backs up beside no other.

import { useEffect } from "react";
import { core } from "./core";
import { profile } from "./profile";
import { say } from "./say";

/** Whether this browser can be given a folder at all. */
export const supported = typeof window !== "undefined" && "showDirectoryPicker" in window;

// The parts of the API TypeScript's own types leave out.
interface Folder extends FileSystemDirectoryHandle {
  queryPermission(options: { mode: "readwrite" }): Promise<PermissionState>;
  requestPermission(options: { mode: "readwrite" }): Promise<PermissionState>;
}
type Picker = (options: { id: string; mode: "readwrite" }) => Promise<Folder>;

/** A folder given for backups, and what is known of the backups in it. */
interface Given {
  folder: Folder;
  /** Which generation of the store's history they were taken of (empty: the first). */
  of: string;
  /** Those an erasure left because removing them failed (a file another program held), which
   * every look tries again until they are gone. */
  left: string[];
  /** Whether it was left for another with an erasure still owed there, which could not be read. */
  owed?: boolean;
  /** Whether it has been said that it may still hold what was erased. */
  told?: boolean;
}

const DATABASE = "lumenna-backups";
/** What is kept is the profile's own, the default's under the names it has always had. */
const key = (name: string) => (profile === "default" ? name : `${name}:${profile}`);
const FOLDER = key("folder");
const OF = key("backed-up-of");
const LEFT = key("erasure-left");
const TOLD = key("erasure-told");
/** The folders given before the one chosen now. */
const BEFORE = key("folders-before");

/** The handles kept in this browser, for `work`, whose answer is given once all of it is kept. */
async function handles<T>(mode: IDBTransactionMode, work: (store: IDBObjectStore) => T): Promise<T> {
  const db = await new Promise<IDBDatabase>((done, failed) => {
    const opening = indexedDB.open(DATABASE, 1);
    opening.onupgradeneeded = () => opening.result.createObjectStore("handles");
    opening.onsuccess = () => done(opening.result);
    opening.onerror = () => failed(opening.error);
  });
  return new Promise((done, failed) => {
    const all = db.transaction("handles", mode);
    const answer = work(all.objectStore("handles"));
    all.oncomplete = () => {
      db.close();
      done(answer);
    };
    all.onerror = all.onabort = () => failed(all.error);
  });
}

/** The folder chosen, if one is, and those before it, as this page last kept or read them, so a
 * look every few seconds reads nothing. */
let held: { chosen?: Given; before: Given[] } | undefined;

async function given(): Promise<{ chosen?: Given; before: Given[] }> {
  if (held) return held;
  const [folder, of, left, told, before] = await handles("readonly", (store) => [FOLDER, OF, LEFT, TOLD, BEFORE].map((name) => store.get(name)));
  return (held ??= {
    // Backups taken before generations were kept are of the first, as the store's history was.
    chosen: folder.result && { folder: folder.result, of: of.result ?? "", left: left.result ?? [], told: told.result },
    before: before.result ?? [],
  });
}

/** Keeps `held` as it now is, whole or not at all. */
async function keep(): Promise<void> {
  const { chosen, before } = held ?? { before: [] };
  await handles("readwrite", (store) => {
    if (chosen) store.put(chosen.folder, FOLDER);
    else store.delete(FOLDER);
    store.put(chosen?.of ?? "", OF);
    store.put(chosen?.left ?? [], LEFT);
    store.put(chosen?.told ?? false, TOLD);
    store.put(before, BEFORE);
  });
}

const allowed = async (folder: Folder) => (await folder.queryPermission({ mode: "readwrite" })) === "granted";

/** Where in `folder` this profile's backups go: a profile of its own has a folder of its own there,
 * since a backup's name does not say whose it is, and an erasure or the number kept would take
 * another's. */
async function within(folder: Folder): Promise<FileSystemDirectoryHandle> {
  return profile === "default" ? folder : folder.getDirectoryHandle(`lumenna-${encodeURIComponent(profile)}`, { create: true });
}

/** The backups in `place`, and those of them that are empty: a file is made before it is written,
 * so one interrupted has a backup's name and nothing in it, and is none. */
async function backupsIn(place: FileSystemDirectoryHandle): Promise<{ whole: string[]; empty: string[] }> {
  const names: string[] = [];
  for await (const name of place.keys()) names.push(name);
  const found = { whole: [] as string[], empty: [] as string[] };
  for (const name of await core.folderBackups(names)) {
    const size = await place.getFileHandle(name).then((handle) => handle.getFile()).then((file) => file.size, () => 1);
    (size === 0 ? found.empty : found.whole).push(name);
  }
  return found;
}

/** Removes from `place` each of `names` still there: those that would not go. */
async function remove(place: FileSystemDirectoryHandle, names: string[]): Promise<string[]> {
  const failed: string[] = [];
  for (const name of names) {
    await place.removeEntry(name).catch((error: DOMException) => void (error.name !== "NotFoundError" && failed.push(name)));
  }
  return failed;
}

/** The folder backups go to, and whether this browser lets them be written there now. */
export async function folder(): Promise<{ name: string; allowed: boolean } | undefined> {
  if (!supported) return undefined;
  const chosen = (await given().catch(() => undefined))?.chosen;
  return chosen && { name: chosen.folder.name, allowed: await allowed(chosen.folder) };
}

/** Asks for a folder, and backs up there at once. Its name, or nothing when none was chosen. */
export async function choose(): Promise<string | undefined> {
  const picker = window as unknown as { showDirectoryPicker: Picker };
  const folder = await picker.showDirectoryPicker({ id: "lumenna-backups", mode: "readwrite" }).catch(() => undefined);
  if (!folder) return undefined;
  await inTurn(async () => {
    const now = await given();
    if (now.chosen && (await now.chosen.folder.isSameEntry(folder))) return;
    await leave(now);
    let again: Given | undefined;
    for (const one of now.before) if (await one.folder.isSameEntry(folder)) again = one;
    now.before = now.before.filter((one) => one !== again);
    // A folder new to this profile holds backups of the history as it is now: what is already
    // there may be another device's, and no erasure from before is about them. One gone back to
    // still holds what it did.
    now.chosen = { folder, of: again?.of ?? (await core.generation()), left: again?.left ?? [] };
    await keep();
  });
  await backUp(true);
  return folder.name;
}

/** Leaves the folder chosen now for another or for none, its backups staying: but not any that
 * an erasure not yet followed there is to take, which are still to go. */
async function leave(now: { chosen?: Given; before: Given[] }): Promise<void> {
  const { chosen } = now;
  if (!chosen) return;
  const generation = await core.generation();
  if (chosen.of !== generation && (await allowed(chosen.folder))) {
    // A folder that cannot be read (deleted, or on a drive taken out) is left all the same, still
    // known to hold the history from before.
    const there = await within(chosen.folder).then(backupsIn).catch(() => undefined);
    if (there) {
      chosen.left = there.whole;
      chosen.of = generation;
    }
  }
  chosen.owed = chosen.of !== generation;
  now.before.push(chosen);
  now.chosen = undefined;
}

/** Asks the browser again to write to the folder, as it may after a restart; a button's press. */
export async function allow(): Promise<boolean> {
  const { chosen } = await given();
  return (await chosen?.folder.requestPermission({ mode: "readwrite" })) === "granted";
}

/** Stops backing up to the folder; what is there stays. */
export function stop(): Promise<void> {
  return inTurn(async () => {
    await leave(await given());
    await keep();
  });
}

/** What is done to the folders, one after another. */
let going: Promise<unknown> = Promise.resolve();

function inTurn<T>(work: () => Promise<T>): Promise<T> {
  const turn = going.then(work);
  going = turn.catch(() => undefined);
  return turn;
}

/** Backs up into the folder if one is due there (or `now`), and removes the oldest beyond those
 * kept. After a real erasure every backup there goes first, and one is taken of the history
 * begun again. The file written, or nothing. */
export function backUp(now = false): Promise<string | undefined> {
  // One at a time: two at once after an erasure would each take a backup of the new history.
  return inTurn(() => backUpNow(now));
}

async function backUpNow(now: boolean): Promise<string | undefined> {
  if (!supported) return undefined;
  const { chosen, before } = await given();
  for (const one of before) {
    if (one.left.length === 0 || !(await allowed(one.folder))) continue;
    // One that cannot be reached now is no reason not to back up to the one chosen.
    const place = await within(one.folder).catch(() => undefined);
    if (place) one.left = await remove(place, one.left);
    if (one.left.length === 0) await keep();
  }
  if (!chosen || !(await allowed(chosen.folder))) return undefined;
  const place = await within(chosen.folder);
  const there = await backupsIn(place);
  const generation = await core.generation();
  const erased = generation !== chosen.of;
  // Every backup taken before an erasure holds what was erased: all of them go, and any whose
  // removal failed is tried again at every look, while backups go on being taken.
  const stale = erased ? there.whole : chosen.left;
  if (stale.length > 0) {
    chosen.left = await remove(place, stale);
    await keep();
  }
  const kept = there.whole.filter((name) => !stale.includes(name) || chosen.left.includes(name));
  if (!erased && !now && !(await core.backupDue(kept, Date.now()))) return undefined;
  const file = await core.backupFile();
  try {
    // A writable stream writes beside the file and puts it in place on close.
    const writing = await (await place.getFileHandle(file.name, { create: true })).createWritable();
    await writing.write(file.bytes as Uint8Array<ArrayBuffer>);
    await writing.close();
  } catch (error) {
    // The file made for it, which holds nothing.
    await remove(place, [file.name]);
    throw error;
  }
  if (erased) {
    chosen.of = generation;
    await keep();
  }
  await remove(place, [...(await core.backupsToRemove([...kept, file.name])), ...there.empty]);
  return file.name;
}

/** Replaces the folder's backups once the store has moved on to another generation: a look
 * every few seconds, so what was erased does not wait an hour in them. */
async function followErasure(): Promise<string | undefined> {
  const { chosen, before } = await given();
  const owed = [...(chosen ? [chosen] : []), ...before].some((one) => one.left.length > 0);
  if (owed || (chosen && (await core.generation()) !== chosen.of)) return backUp();
  return undefined;
}

const listening = new Set<() => void>();

/** Calls `then` whenever a folder comes to be known to hold what was erased, or no longer to. */
export function onErased(then: () => void): () => void {
  listening.add(then);
  return () => void listening.delete(then);
}

/** The folders said to hold, perhaps, backups of what was erased, by name. One no longer backed up
 * to can be forgotten, as one gone for good has to be: nothing there is looked for or said again. */
export async function holdingErased(): Promise<{ name: string; forget?: () => Promise<void> }[]> {
  const { chosen, before } = await given();
  const forget = (one: Given) => () =>
    inTurn(async () => {
      const now = await given();
      now.before = now.before.filter((other) => other !== one);
      await keep();
    });
  return [...(chosen ? [chosen] : []), ...before]
    .filter((one) => one.told)
    .map((one) => ({ name: one.folder.name, forget: one === chosen ? undefined : forget(one) }));
}

/** Says of each folder an erasure could not be followed in that it may still hold what was erased,
 * once, when that is found: nothing else would tell the person that it is there. */
function tellOfErased(): Promise<void> {
  return inTurn(async () => {
    const { chosen, before } = await given();
    const all = [...(chosen ? [chosen] : []), ...before];
    if (all.length === 0) return;
    const generation = await core.generation();
    const holds = (one: Given) => one.left.length > 0 || (one === chosen ? one.of !== generation : Boolean(one.owed));
    const changed = all.filter((one) => holds(one) !== Boolean(one.told));
    if (changed.length === 0) return;
    for (const one of changed) one.told = holds(one);
    await keep();
    for (const one of changed) if (one.told) say(await core.erasedMayBeIn(one.folder.name));
    for (const then of listening) then();
  });
}

/** Whether the last backup taken by itself failed, which is said once until one is taken. */
let failing = false;

/** Does `work`, a backup nobody asked for, saying so if it fails: one that fails unseen is found
 * out when it is needed. */
async function byItself(work: () => Promise<string | undefined>): Promise<void> {
  try {
    // Nothing due, or nothing to follow, says nothing of whether one could be taken.
    if (await work()) failing = false;
  } catch (error) {
    if (failing) return;
    failing = true;
    say(await core.backupFailed(error instanceof Error ? error.message : ""));
  } finally {
    await tellOfErased().catch(() => undefined);
  }
}

/** Backs up when one is due, as the app opens and every hour while it is open, and follows an
 * erasure as soon as it is seen. */
export function useFolderBackups(ready: boolean) {
  useEffect(() => {
    if (!ready || !supported) return;
    void byItself(backUp);
    const hourly = setInterval(() => void byItself(backUp), 60 * 60 * 1000);
    const following = setInterval(() => void byItself(followErasure), 5 * 1000);
    return () => {
      clearInterval(hourly);
      clearInterval(following);
    };
  }, [ready]);
}
