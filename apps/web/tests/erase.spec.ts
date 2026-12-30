// Real erasure: a trashed task's Erase Permanently, a menu away and never a key's; Settings'
// Erase Everything Deleted; and the backups a folder holds, which hold what was erased, replaced
// afterwards — read back through the accessibility tree, as the other tests are.

import { announced, expect, filesIn, pickFolders, record, test } from "./fixtures";
import type { Page } from "./fixtures";
import AxeBuilder from "@axe-core/playwright";

async function open(page: Page) {
  await page.goto("/");
  await expect(page.getByRole("heading", { name: "Lumenna", level: 1 })).toBeVisible({ timeout: 30_000 });
}

/** Adds a task and moves it to the trash with Delete, as a person would. */
async function trashed(page: Page, title: string) {
  await page.getByRole("button", { name: "New task" }).click();
  await page.getByRole("combobox", { name: "Task" }).fill(title);
  await page.getByRole("button", { name: "Add", exact: true }).click();
  await expect(page.getByRole("dialog")).toBeHidden();
  const row = page.getByRole("main").getByRole("row", { name: new RegExp(`^${title}`) });
  await row.focus();
  await page.keyboard.press("Delete");
  await expect(row).toHaveCount(0);
}

async function place(page: Page, name: RegExp) {
  await page.getByRole("navigation", { name: "Places" }).getByRole("row", { name }).click();
}

async function axe(page: Page) {
  const results = await new AxeBuilder({ page }).analyze();
  expect(results.violations.map((v) => `${v.id}: ${v.nodes.map((n) => n.target).join(", ")}`)).toEqual([]);
}

/** Opens Settings at its Backups page. */
async function backups(page: Page) {
  await page.getByRole("button", { name: "Settings" }).click();
  await page.getByRole("tab", { name: "Backups" }).click();
}

/** Erases everything deleted from Settings, Export and import, answering the app's question, and goes
 * back to Backups. */
async function eraseEverything(page: Page) {
  await page.getByRole("tab", { name: "Export and import" }).click();
  await page.getByRole("button", { name: "Erase everything deleted", exact: true }).click();
  const question = page.getByRole("alertdialog", { name: /^Erase everything deleted permanently\?$/i });
  await question.getByRole("button", { name: /^Erase everything deleted$/i }).click();
  await expect(question).toBeHidden();
  await page.getByRole("tab", { name: "Backups" }).click();
}

test("a trashed task offers Erase permanently in its menu after Delete from trash, and Delete never runs it", async ({ page }) => {
  await open(page);
  await trashed(page, "Secret plan");
  await place(page, /^Trash/);
  const row = page.getByRole("main").getByRole("row", { name: /^Secret plan/ });
  await row.focus();
  await page.keyboard.press("Shift+F10");
  await expect(page.getByRole("menuitem")).toHaveText(["Restore", "Delete from trash", "Erase permanently"]);
  await axe(page);
  await page.keyboard.press("Escape");
  await expect(row).toBeFocused();

  // Delete asks Delete from Trash's question, not erasing's: the core's key, the same everywhere.
  await page.keyboard.press("Delete");
  const deleting = page.getByRole("alertdialog", { name: "Delete Secret plan from the trash?" });
  await expect(deleting).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(deleting).toBeHidden();
  await expect(row).toBeFocused();

  await page.keyboard.press("Shift+F10");
  await page.getByRole("menuitem", { name: "Erase permanently" }).click();
  const erasing = page.getByRole("alertdialog", { name: "Erase Secret plan permanently?" });
  await expect(erasing).toHaveAccessibleDescription(/^Permanently erase — rebuilds your database and re-syncs all devices\./);
  await expect(erasing.getByRole("button", { name: "Cancel" })).toBeFocused();
  await axe(page);
  await erasing.getByRole("button", { name: /^Erase permanently$/i }).click();
  await expect(erasing).toBeHidden();
  await expect(row).toHaveCount(0);
});

test("Settings offers Erase everything deleted beside the backups, described by its caption, asking first, and the trash is emptied", async ({ page }) => {
  await open(page);
  await trashed(page, "Old receipt");
  await backups(page);
  await page.getByRole("tab", { name: "Export and import" }).click();
  const erase = page.getByRole("button", { name: "Erase everything deleted", exact: true });
  await expect(erase).toHaveAccessibleDescription("Takes what was deleted out of the history every device keeps, so nothing can bring it back.");
  await axe(page);
  await erase.click();
  const question = page.getByRole("alertdialog", { name: /^Erase everything deleted permanently\?$/i });
  await expect(question).toHaveAccessibleDescription(/^Permanently erase — rebuilds your database and re-syncs all devices\./);
  await expect(question.getByRole("button", { name: "Cancel" })).toBeFocused();
  await axe(page);
  await question.getByRole("button", { name: "Cancel" }).click();
  await expect(question).toBeHidden();

  await eraseEverything(page);
  await page.getByRole("button", { name: "Close", exact: true }).click();
  await place(page, /^Trash/);
  await expect(page.getByRole("main").getByRole("heading", { level: 2 })).toHaveText("Trash");
  await expect(page.getByRole("main").getByRole("row", { name: /^Old receipt/ })).toHaveCount(0);
});

const OLD = ["lumenna-20260110T090000.000Z.lumbak", "lumenna-20260111T090000.000Z.lumbak"];
const onlyChromium = "only Chromium can be given a folder";

/** Chooses the next folder the picker gives, from Settings' Backups page. */
async function chooseFolder(page: Page, name: string, button = "Choose a folder for backups") {
  await page.getByRole("button", { name: button }).click();
  await expect(page.getByText(`Backing up to the folder ${name}.`)).toBeVisible();
}

const backupsIn = async (page: Page, ...folder: string[]) => (await filesIn(page, ...folder)).filter((name) => name.endsWith(".lumbak"));

test("a folder chosen after an erasure keeps the backups already in it", async ({ page, browserName }) => {
  test.skip(browserName !== "chromium", onlyChromium);
  await pickFolders(page, ["picked"], [OLD[0]]);
  await open(page);
  await trashed(page, "Bank details");
  await backups(page);
  await eraseEverything(page);
  // Another device's, or this one's from before: not what this browser's erasure is about.
  await chooseFolder(page, "picked");
  await expect.poll(() => backupsIn(page, "picked")).toHaveLength(2);
  // Nor at the look that follows an erasure, every five seconds.
  await page.waitForTimeout(6000);
  expect(await backupsIn(page, "picked")).toContain(OLD[0]);
});

test("after an erasure every backup in the chosen folder is replaced by one of the history begun again", async ({ page, browserName }) => {
  // The File System Access API's folder is Chromium's; elsewhere the page offers only downloads.
  test.skip(browserName !== "chromium", onlyChromium);
  await pickFolders(page, ["picked"], OLD);
  await open(page);
  await trashed(page, "Bank details");
  await backups(page);
  await chooseFolder(page, "picked");
  await expect.poll(() => backupsIn(page, "picked")).toHaveLength(3);
  const before = await backupsIn(page, "picked");

  await eraseEverything(page);
  // Each of the three held the task erased: gone, one taken afresh, and the person's file kept.
  await expect.poll(() => backupsIn(page, "picked"), { timeout: 20_000 }).toHaveLength(1);
  expect(before).not.toContain((await backupsIn(page, "picked"))[0]);
  expect(await filesIn(page, "picked")).toContain("notes.txt");
});

test("another profile opened after an erasure leaves the first one's backups, and has a place of its own in its folder", async ({ page, browserName }) => {
  test.skip(browserName !== "chromium", onlyChromium);
  await pickFolders(page, ["picked"], [OLD[0]]);
  await open(page);
  await trashed(page, "Bank details");
  await backups(page);
  await chooseFolder(page, "picked");
  await expect.poll(() => backupsIn(page, "picked")).toHaveLength(2);
  await eraseEverything(page);
  await expect.poll(() => backupsIn(page, "picked"), { timeout: 20_000 }).toHaveLength(1);
  const first = await backupsIn(page, "picked");

  await page.goto("/?profile=another");
  await expect(page.getByRole("heading", { name: "Lumenna", level: 1 })).toBeVisible({ timeout: 30_000 });
  // As it opens, and at the look that follows an erasure.
  await page.waitForTimeout(6500);
  expect(await backupsIn(page, "picked")).toEqual(first);
  // Given the same folder, neither profile's erasures nor its limit reach the other's backups.
  await trashed(page, "Card number");
  await backups(page);
  await chooseFolder(page, "picked");
  await eraseEverything(page);
  await page.waitForTimeout(6500);
  expect(await backupsIn(page, "picked")).toEqual(first);
  expect(await backupsIn(page, "picked", "lumenna-another")).toHaveLength(1);
});

test("a backup an erasure could not remove is tried again in its own folder, never in the one chosen since", async ({ page, browserName }) => {
  test.skip(browserName !== "chromium", onlyChromium);
  await pickFolders(page, ["picked", "other"], [OLD[0]]);
  // A file another program holds, until it lets go of it.
  await page.addInitScript(() => {
    const remove = FileSystemDirectoryHandle.prototype.removeEntry;
    FileSystemDirectoryHandle.prototype.removeEntry = function (name: string, options?: FileSystemRemoveOptions) {
      if ((window as unknown as { held?: boolean }).held && this.name === "picked") return Promise.reject(new DOMException("in use", "NoModificationAllowedError"));
      return remove.call(this, name, options);
    };
  });
  await open(page);
  await trashed(page, "Bank details");
  await backups(page);
  await chooseFolder(page, "picked");
  await expect.poll(() => backupsIn(page, "picked")).toHaveLength(2);
  const held = await backupsIn(page, "picked");
  await page.evaluate(() => ((window as unknown as { held: boolean }).held = true));
  await eraseEverything(page);
  await expect.poll(() => backupsIn(page, "picked"), { timeout: 20_000 }).toHaveLength(3);
  await chooseFolder(page, "other", "Choose another folder");
  await page.waitForTimeout(6000);
  expect(await backupsIn(page, "other")).toContain(OLD[0]);
  // Let go of, what holds the task erased goes from the folder it is in, though left behind.
  await page.evaluate(() => ((window as unknown as { held: boolean }).held = false));
  await expect.poll(async () => (await backupsIn(page, "picked")).filter((name) => held.includes(name)), { timeout: 20_000 }).toEqual([]);
  expect(await backupsIn(page, "other")).toContain(OLD[0]);
});

test("a folder gone back to after an erasure holds nothing erased", async ({ page, browserName }) => {
  test.skip(browserName !== "chromium", onlyChromium);
  await pickFolders(page, ["picked"], []);
  await open(page);
  await trashed(page, "Bank details");
  await backups(page);
  await chooseFolder(page, "picked");
  await expect.poll(() => backupsIn(page, "picked")).toHaveLength(1);
  const before = await backupsIn(page, "picked");
  await page.getByRole("button", { name: "Stop backing up", exact: false }).click();
  await eraseEverything(page);
  await page.waitForTimeout(6000);
  // Stopped, what is there stays.
  expect(await backupsIn(page, "picked")).toEqual(before);
  await chooseFolder(page, "picked");
  await expect.poll(() => backupsIn(page, "picked"), { timeout: 20_000 }).toHaveLength(1);
  expect(await backupsIn(page, "picked")).not.toEqual(before);
});

test("a backup that could not be written leaves no file, is said to have failed, and an empty one counts as none", async ({ page, browserName }) => {
  test.skip(browserName !== "chromium", onlyChromium);
  await record(page);
  await pickFolders(page, ["picked"]);
  await page.addInitScript(() => {
    const writable = FileSystemFileHandle.prototype.createWritable;
    FileSystemFileHandle.prototype.createWritable = function (options?: FileSystemCreateWritableOptions) {
      if (localStorage.getItem("full") && this.name.endsWith(".lumbak")) return Promise.reject(new DOMException("The disk is full.", "QuotaExceededError"));
      return writable.call(this, options);
    };
  });
  await open(page);
  await backups(page);
  await chooseFolder(page, "picked");
  await expect.poll(() => backupsIn(page, "picked")).toHaveLength(1);
  const [taken] = await backupsIn(page, "picked");
  // Interrupted as its file was made: there, by its name of today, and empty.
  await page.evaluate(async (name) => {
    const folder = await (await navigator.storage.getDirectory()).getDirectoryHandle("picked");
    await (await (await folder.getFileHandle(name)).createWritable()).close();
    localStorage.setItem("full", "yes");
  }, taken);
  await page.reload();
  await expect.poll(async () => (await announced(page)).join(" "), { timeout: 30_000 }).toContain("The disk is full.");
  expect(await backupsIn(page, "picked")).toEqual([taken]);
  await page.evaluate(() => localStorage.removeItem("full"));
  await page.reload();
  // Room again: one is due, though the empty one's name is today's, which goes.
  await expect.poll(async () => (await backupsIn(page, "picked")).filter((name) => name !== taken), { timeout: 30_000 }).toHaveLength(1);
  await expect.poll(() => backupsIn(page, "picked")).toHaveLength(1);
});

test("a folder deleted since it was chosen can be left for another, though an erasure was owed there", async ({ page, browserName }) => {
  test.skip(browserName !== "chromium", onlyChromium);
  await pickFolders(page, ["picked", "other"]);
  await open(page);
  await trashed(page, "Bank details");
  await backups(page);
  await chooseFolder(page, "picked");
  await expect.poll(() => backupsIn(page, "picked")).toHaveLength(1);
  await page.evaluate(async () => (await navigator.storage.getDirectory()).removeEntry("picked", { recursive: true }));
  await eraseEverything(page);
  await chooseFolder(page, "other", "Choose another folder");
  await expect.poll(() => backupsIn(page, "other")).toHaveLength(1);
});

test("a folder chosen that cannot be written to says so", async ({ page, browserName }) => {
  test.skip(browserName !== "chromium", onlyChromium);
  await record(page);
  await pickFolders(page, ["picked"]);
  await open(page);
  await page.evaluate(() => {
    FileSystemFileHandle.prototype.createWritable = () => Promise.reject(new DOMException("The disk is full.", "QuotaExceededError"));
  });
  await backups(page);
  await page.getByRole("button", { name: "Choose a folder for backups" }).click();
  await expect.poll(async () => (await announced(page)).join(" ")).toContain("The disk is full.");
  // It is the folder all the same, to try again.
  await expect(page.getByText("Backing up to the folder picked.")).toBeVisible();
  expect(await backupsIn(page, "picked")).toEqual([]);
});

test("backups that go on failing by themselves are said once, not every hour", async ({ page, browserName }) => {
  test.skip(browserName !== "chromium", onlyChromium);
  await record(page);
  await page.clock.install();
  await pickFolders(page, ["picked"]);
  await page.addInitScript(() => {
    const writable = FileSystemFileHandle.prototype.createWritable;
    FileSystemFileHandle.prototype.createWritable = function (options?: FileSystemCreateWritableOptions) {
      if (this.name.endsWith(".lumbak")) return Promise.reject(new DOMException("The disk is full.", "QuotaExceededError"));
      return writable.call(this, options);
    };
  });
  await open(page);
  await backups(page);
  await page.getByRole("button", { name: "Choose a folder for backups" }).click();
  const said = async () => (await announced(page)).filter((text) => text.includes("The disk is full.")).length;
  await expect.poll(said).toBe(1);
  await page.reload();
  await expect(page.getByRole("heading", { name: "Lumenna", level: 1 })).toBeVisible({ timeout: 30_000 });
  await expect.poll(said).toBe(1);
  // The look for an erasure has nothing to do every five seconds, and an hour on one is due again.
  for (const time of ["00:06", "30:00", "31:00"]) {
    await page.clock.fastForward(time);
    await page.waitForTimeout(500);
  }
  expect(await said()).toBe(1);
});

/** Has the browser refuse to write to the folder localStorage's `refused` names, as after a restart. */
async function refusing(page: Page) {
  await page.addInitScript(() => {
    const query = (FileSystemDirectoryHandle.prototype as unknown as { queryPermission: (options: object) => Promise<string> }).queryPermission;
    (FileSystemDirectoryHandle.prototype as unknown as { queryPermission: (options: object) => Promise<string> }).queryPermission = function (
      this: FileSystemDirectoryHandle,
      options: object,
    ) {
      return localStorage.getItem("refused") === this.name ? Promise.resolve("prompt") : query.call(this, options);
    };
  });
}
const refuse = (page: Page, folder: string) => page.evaluate((folder) => localStorage.setItem("refused", folder), folder);
const erasedMayBeIn = (folder: string) =>
  `The folder ${folder} may still hold backups of what was erased, which this browser could not remove. Choose that folder again, or delete them yourself.`;
/** What the Backups page shows of the folder, apart from what is said of it. */
const shownFor = (page: Page, folder: string) => page.getByRole("tabpanel", { name: "Backups" }).getByText(erasedMayBeIn(folder));

test("an erasure that cannot reach the folder's backups says so once, and shows it until they are gone", async ({ page, browserName }) => {
  test.skip(browserName !== "chromium", onlyChromium);
  await record(page);
  await refusing(page);
  await pickFolders(page, ["picked"], OLD);
  await open(page);
  await trashed(page, "Bank details");
  await backups(page);
  await chooseFolder(page, "picked");
  await expect.poll(() => backupsIn(page, "picked")).toHaveLength(3);
  const before = await backupsIn(page, "picked");
  await refuse(page, "picked");
  await eraseEverything(page);
  const told = shownFor(page, "picked");
  await expect(told).toBeVisible({ timeout: 20_000 });
  await axe(page);
  // Each look finds the same; it is said the once, a reload included, and still shown.
  await page.waitForTimeout(6000);
  const times = async () => (await announced(page)).filter((said) => said === erasedMayBeIn("picked")).length;
  expect(await times()).toBe(1);
  expect(await backupsIn(page, "picked")).toEqual(before);
  await page.reload();
  await expect(page.getByRole("heading", { name: "Lumenna", level: 1 })).toBeVisible({ timeout: 30_000 });
  await backups(page);
  await expect(told).toBeVisible();
  await page.waitForTimeout(6000);
  expect(await times()).toBe(0);

  // Allowed again, they go, and with them what was said.
  await page.evaluate(() => localStorage.removeItem("refused"));
  await expect(told).toBeHidden({ timeout: 20_000 });
  await expect.poll(async () => (await backupsIn(page, "picked")).filter((name) => before.includes(name))).toEqual([]);
});

test("a folder left before an erasure could be followed there is still said to hold what was erased, until it is chosen again", async ({ page, browserName }) => {
  test.skip(browserName !== "chromium", onlyChromium);
  await record(page);
  await refusing(page);
  await pickFolders(page, ["picked", "other", "picked"], [OLD[0]]);
  await open(page);
  await trashed(page, "Bank details");
  await backups(page);
  await chooseFolder(page, "picked");
  await expect.poll(() => backupsIn(page, "picked")).toHaveLength(2);
  const before = await backupsIn(page, "picked");
  await refuse(page, "picked");
  await eraseEverything(page);
  await chooseFolder(page, "other", "Choose another folder");
  await expect(shownFor(page, "picked")).toBeVisible({ timeout: 20_000 });
  await expect.poll(async () => (await announced(page)).filter((said) => said === erasedMayBeIn("picked")).length).toBe(1);
  expect(await backupsIn(page, "other")).toContain(OLD[0]);

  await page.evaluate(() => localStorage.removeItem("refused"));
  await chooseFolder(page, "picked", "Choose another folder");
  await expect(shownFor(page, "picked")).toBeHidden({ timeout: 20_000 });
  expect((await backupsIn(page, "picked")).filter((name) => before.includes(name))).toEqual([]);
});

test("a folder left with what was erased can be forgotten, its files left alone", async ({ page, browserName }) => {
  test.skip(browserName !== "chromium", onlyChromium);
  await record(page);
  await refusing(page);
  await pickFolders(page, ["picked"], [OLD[0]]);
  await open(page);
  await trashed(page, "Bank details");
  await backups(page);
  await chooseFolder(page, "picked");
  await expect.poll(() => backupsIn(page, "picked")).toHaveLength(2);
  await refuse(page, "picked");
  await eraseEverything(page);
  await expect(shownFor(page, "picked")).toBeVisible({ timeout: 20_000 });
  // The folder still backed up to is stopped first.
  const forget = page.getByRole("button", { name: "Forget the folder picked" });
  await expect(forget).toBeHidden();
  const before = await backupsIn(page, "picked");
  await page.getByRole("button", { name: "Stop backing up to a folder" }).click();
  await forget.click();
  await expect(shownFor(page, "picked")).toBeHidden();
  await expect.poll(() => announced(page)).toContain("Forgot the folder picked. Delete any backups left in it yourself.");
  await expect.poll(() => page.evaluate(() => Boolean(document.activeElement?.closest('[role="dialog"]')))).toBe(true);
  await page.reload();
  await expect(page.getByRole("heading", { name: "Lumenna", level: 1 })).toBeVisible({ timeout: 30_000 });
  await backups(page);
  await expect(page.getByRole("button", { name: "Choose a folder for backups" })).toBeVisible();
  await page.waitForTimeout(6_000);
  await expect(shownFor(page, "picked")).toBeHidden();
  expect(await backupsIn(page, "picked")).toEqual(before);
});
