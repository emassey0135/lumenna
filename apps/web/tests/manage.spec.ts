// What the desktop apps offer beyond tasks and the day: projects, labels and saved filters,
// waiting for other tasks, settings, backups, every block setting, pausing timers, and undo
// from the keyboard — read back through the accessibility tree, as the other tests are.

import { expect, filesIn, pickFolders, test } from "./fixtures";
import type { Page } from "./fixtures";
import AxeBuilder from "@axe-core/playwright";

async function open(page: Page) {
  await page.goto("/");
  await expect(page.getByRole("heading", { name: "Lumenna", level: 1 })).toBeVisible({ timeout: 30_000 });
}

async function add(page: Page, line: string) {
  await page.getByRole("button", { name: "New task" }).click();
  await page.getByRole("combobox", { name: "Task" }).fill(line);
  await page.getByRole("button", { name: "Add", exact: true }).click();
  await expect(page.getByRole("dialog")).toBeHidden();
}

const places = (page: Page) => page.getByRole("navigation", { name: "Places" });
const heading = (page: Page) => page.getByRole("main").getByRole("heading", { level: 2 });

/** Opens a sidebar row's menu from the keyboard and chooses `item`. */
async function placeMenu(page: Page, row: RegExp, item: string) {
  await places(page).getByRole("row", { name: row }).focus();
  await page.keyboard.press("Shift+F10");
  await page.getByRole("menuitem", { name: item }).click();
}

/** Answers an ask dialog called `title`, by its button that says what answering does. */
async function answer(page: Page, title: string | RegExp, text: string, button = "Save") {
  const dialog = page.getByRole("dialog", { name: title });
  // A line, or one written in the filter language, which completes.
  await dialog.getByRole("textbox").or(dialog.getByRole("combobox")).first().fill(text);
  await dialog.getByRole("button", { name: button, exact: true }).click();
  await expect(dialog).toBeHidden();
}

async function axe(page: Page) {
  const results = await new AxeBuilder({ page }).analyze();
  expect(results.violations.map((v) => `${v.id}: ${v.nodes.map((n) => n.target).join(", ")}`)).toEqual([]);
}

test("a project is made, renamed, and deleted keeping its tasks, from the sidebar", async ({ page }) => {
  await open(page);
  await placeMenu(page, /^Projects/, "New project");
  await answer(page, "New project", "Garden", "Add");
  await expect(heading(page)).toHaveText("Garden");
  await add(page, "Plant beans");
  await placeMenu(page, /^Garden/, "Rename");
  await answer(page, "Rename Garden", "Allotment", "Rename");
  await expect(heading(page)).toHaveText("Allotment");
  // The sidebar's row in hand is the app's: the project, under its new name.
  await expect(places(page).getByRole("row", { name: /^Allotment/ })).toBeFocused();
  await page.keyboard.press("Delete");
  const question = page.getByRole("alertdialog", { name: "Delete Allotment?" });
  await expect(question.getByRole("button", { name: "Cancel" })).toBeFocused();
  await question.getByRole("button", { name: "Delete and keep its tasks" }).click();
  await expect(places(page).getByRole("row", { name: /^Allotment/ })).toHaveCount(0);
  await expect(places(page).getByRole("row", { name: /^Inbox, 1 open task/ })).toBeVisible();
  // Then the row now in its place, still in the sidebar.
  await expect
    .poll(() => page.evaluate(() => document.activeElement?.getAttribute("role") === "row" && !!document.activeElement.closest("nav")))
    .toBe(true);
});

/** The projects' ids of `twins`, made two years ago on two devices. */
const [FIRST, SECOND] = ["0190a000-0000-7000-8000-000000000001", "0190a000-0000-7000-8000-000000000002"];

/** Two projects called Work, as two devices each making one leave them once synced, each with a
 * task: taken in as an export. */
async function twins(page: Page) {
  const file = {
    format: "lumenna-export",
    version: 1,
    exported_at: "2026-12-28T20:03:04.458384Z",
    projects: [
      { id: FIRST, name: "Work", order: "V" },
      { id: SECOND, name: "Work", order: "k" },
    ],
  };
  await page.getByRole("button", { name: "Settings" }).click();
  await page.getByRole("tab", { name: "Export and import" }).click();
  const choosing = page.waitForEvent("filechooser");
  await page.getByRole("button", { name: "Import or restore" }).click();
  await (await choosing).setFiles({ name: "work.json", mimeType: "application/json", buffer: Buffer.from(JSON.stringify(file)) });
  await expect(page.locator('[aria-live="polite"]')).toContainText(/^Imported/, { timeout: 20_000 });
  await page.getByRole("button", { name: "Close" }).click();
  return [FIRST, SECOND].map((id) => places(page).locator(`[role="row"][data-key="place:project:${id}"]`));
}

test("two projects of one name are each opened, marked as shown and added to on their own, and made one by Merge into", async ({ page }) => {
  await open(page);
  const [first, second] = await twins(page);
  const row = (name: RegExp) => page.getByRole("main").getByRole("row", { name });
  // Typed after what the line starts with, which puts it in the project shown.
  const addHere = async (title: string) => {
    await page.getByRole("button", { name: "New task" }).click();
    await expect(page.getByRole("combobox", { name: "Task" })).toHaveValue(/Work/);
    await page.keyboard.type(title);
    await page.keyboard.press("Enter");
    await expect(page.getByRole("dialog")).toBeHidden();
  };
  await second.click();
  await expect(second).toHaveAttribute("aria-selected", "true");
  await expect(first).toHaveAttribute("aria-selected", "false");
  // A filter typed in one is not the other's.
  await page.getByRole("combobox", { name: "Filter" }).fill("search: bill");
  await first.click();
  await expect(first).toHaveAttribute("aria-selected", "true");
  await expect(second).toHaveAttribute("aria-selected", "false");
  await expect(page.getByRole("combobox", { name: "Filter" })).toHaveValue("#Work");
  await addHere("Ship it");
  await second.click();
  // Gone back to, it has the filter typed there; emptied, it is all of the project again.
  await expect(page.getByRole("combobox", { name: "Filter" })).toHaveValue("search: bill");
  await page.getByRole("combobox", { name: "Filter" }).fill("");
  await expect(row(/^Ship it/)).toHaveCount(0);
  await addHere("Bill it");
  await expect(row(/^Bill it/)).toBeVisible();
  await first.click();
  await expect(row(/^Bill it/)).toHaveCount(0);
  await expect(row(/^Ship it/)).toBeVisible();

  // Merge into is an action of each while they share the name, and asks which. The older of the
  // two is the one kept, whichever is chosen, and the page goes where the app went.
  await first.focus();
  await page.keyboard.press("Shift+F10");
  await page.getByRole("menuitem", { name: "Merge into" }).click();
  const pick = page.getByRole("dialog");
  await pick.getByRole("combobox").press("ArrowDown");
  await page.getByRole("option", { name: /^Work/ }).click();
  await pick.getByRole("button", { name: "Merge", exact: false }).click();
  await expect(second).toHaveCount(0);
  await expect(first).toHaveAttribute("aria-selected", "true");
  await expect(row(/^Ship it/)).toBeVisible();
  await expect(row(/^Bill it/)).toBeVisible();
});

test("a command acts on the details' task while focus is in the details, and on the list's row once focus is back there", async ({ page }) => {
  await open(page);
  await add(page, "Water plants");
  await add(page, "Buy milk");
  const main = page.getByRole("main");
  const details = page.getByRole("complementary", { name: "Task details" });
  await main.getByRole("row", { name: /^Water plants/ }).click();
  // By way of the places, whose row is then the last one held.
  await places(page).getByRole("row", { name: /^Tasks/ }).focus();
  await details.getByRole("button", { name: "Save", exact: true }).focus();
  await page.keyboard.press("Alt+Shift+KeyK");
  await expect(main.getByRole("row", { name: /^Water plants/ })).toHaveCount(0);

  // Back into the list, on the row in hand already.
  await places(page).getByRole("row", { name: /^Tasks/ }).focus();
  await page.keyboard.press("Alt+Shift+Period");
  await expect(main.getByRole("row", { name: /^Buy milk/ })).toBeFocused();
  await page.keyboard.press("Alt+Shift+KeyK");
  await expect(main.getByRole("row", { name: /^Buy milk/ })).toHaveCount(0);
});

test("an emoji is drawn beside a project's and a task's name, and never in what its row is called", async ({ page }) => {
  await open(page);
  await placeMenu(page, /^Projects/, "New project");
  await answer(page, "New project", "Garden", "Add");
  // Typed into a line, as the system's own emoji picker types it.
  await placeMenu(page, /^Garden/, "Emoji");
  await answer(page, "Emoji of Garden", "🌱");
  await expect(page.getByRole("contentinfo")).toContainText("Gave project Garden an emoji");
  const project = places(page).getByRole("row", { name: /^Garden/ });
  await expect(project).toHaveAccessibleName(/^Garden(,|$)/);
  await expect(project).not.toHaveAccessibleName(/🌱/u);
  await expect(project.locator(".emoji")).toHaveText("🌱");
  await expect(project.locator(".emoji")).toHaveAttribute("aria-hidden", "true");
  // Filling the line replaces the "#Garden " it opens with, so the line names the project again.
  await add(page, "Plant beans #Garden");
  const task = page.getByRole("main").getByRole("row", { name: /^Plant beans/ });
  await task.click();
  const details = page.getByRole("complementary", { name: "Task details" });
  await details.getByRole("textbox", { name: "Emoji" }).fill("🫘");
  await details.getByRole("button", { name: "Save", exact: true }).click();
  await expect(task.locator(".emoji")).toHaveText("🫘");
  await expect(task.locator(".emoji")).toHaveAttribute("aria-hidden", "true");
  await expect(task).not.toHaveAccessibleName(/🫘/u);
  await axe(page);
});

test("a field of one's own given to a task is a line of its form, and a block's of the block form", async ({ page }) => {
  await open(page);
  await add(page, "Send the bill");
  await page.getByRole("main").getByRole("row", { name: /^Send the bill/ }).click();
  const details = page.getByRole("complementary", { name: "Task details" });
  await details.getByRole("combobox", { name: "Another field" }).fill("Client=Acme");
  await details.getByRole("button", { name: "Save", exact: true }).click();
  await expect(page.getByRole("contentinfo")).toContainText("Set Client to Acme on Send the bill");
  const client = details.getByRole("textbox", { name: "Client" });
  await expect(client).toHaveValue("Acme");
  await expect(details.getByRole("combobox", { name: "Another field" })).toHaveValue("");
  await client.click();
  await client.pressSequentially(" Corp");
  await expect(client).toHaveValue("Acme Corp");
  await details.getByRole("button", { name: "Save", exact: true }).click();
  await expect(page.getByRole("contentinfo")).toContainText("Set Client to Acme Corp");
  await axe(page);
});

test("focus stays in the line of a field that stays, and goes to the one that adds one as its own is taken off", async ({ page }) => {
  await open(page);
  await add(page, "Send the bill");
  await page.getByRole("main").getByRole("row", { name: /^Send the bill/ }).click();
  const details = page.getByRole("complementary", { name: "Task details" });
  const another = details.getByRole("combobox", { name: "Another field" });
  await another.fill("Client=Acme");
  await another.press("Enter");
  const client = details.getByRole("textbox", { name: "Client" });
  await expect(client).toHaveValue("Acme");
  await expect(another).toBeFocused();
  // One before it by name, which leaves this line where it is.
  await another.fill("Budget=500");
  await another.press("Enter");
  await expect(details.getByRole("textbox", { name: "Budget" })).toHaveValue("500");
  await expect(another).toBeFocused();
  await client.fill("");
  await client.press("Enter");
  await expect(client).toHaveCount(0);
  await expect(another).toBeFocused();
});

test("a task's form offers its project's sections, and a section is a heading over its tasks", async ({ page }) => {
  await open(page);
  await placeMenu(page, /^Projects/, "New project");
  await answer(page, "New project", "Writing", "Add");
  await add(page, "Outline the essay #Writing");
  const main = page.getByRole("main");
  const details = page.getByRole("complementary", { name: "Task details" });
  await main.getByRole("row", { name: /^Outline the essay/ }).click();
  // A project with no sections: the app's form has no Section field.
  await expect(details.getByRole("button", { name: /Project/ })).toBeVisible();
  await expect(details.getByRole("button", { name: /Section/ })).toHaveCount(0);
  await main.getByRole("button", { name: "New section" }).click();
  await answer(page, /^New section/, "Drafts", "Add");
  // Now it has one, offered after No Section, and the field is there.
  await main.getByRole("row", { name: /^Outline the essay/ }).click();
  await details.getByRole("button", { name: /Section/ }).click();
  await expect(page.getByRole("option")).toHaveText([/^No section$/i, "Drafts"]);
  await page.getByRole("option", { name: "Drafts" }).click();
  await details.getByRole("button", { name: "Save", exact: true }).click();
  // The section's row is a heading, as the core marks it, below the list's own; its task is not.
  await expect(main.getByRole("heading", { name: /^Drafts/, level: 3 })).toBeVisible();
  await expect(main.getByRole("heading", { name: /^Outline the essay/ })).toHaveCount(0);
  await expect(main.getByRole("row", { name: /^Outline the essay/ })).toBeVisible();
  await axe(page);
});

test("a label and a saved filter are made and changed from the sidebar", async ({ page }) => {
  await open(page);
  await placeMenu(page, /^Labels/, "New label");
  await answer(page, "New label", "calls", "Add");
  await expect(heading(page)).toHaveText("calls");
  await placeMenu(page, /^calls/, "Colour");
  // A pick of the palette's colours, each said by its name.
  const colours = page.getByRole("dialog", { name: "Colour of calls" });
  await page.getByRole("option", { name: /^teal/ }).click();
  await colours.getByRole("button", { name: "Set colour" }).click();
  await expect(colours).toBeHidden();
  // Said in words beside the name; once it is, the change has landed and focus with it.
  await expect(places(page).getByRole("row", { name: /^calls, .*teal/ })).toBeVisible();
  await expect(page.getByRole("contentinfo")).toContainText("Coloured label calls teal");
  // Drawn beside the name too, out of the accessibility tree: teal's light value.
  const mark = places(page).getByRole("row", { name: /^calls, / }).locator(".swatch");
  await expect(mark).toHaveCSS("background-color", "rgb(0, 121, 107)");
  await expect(mark).toHaveAttribute("aria-hidden", "true");
  await placeMenu(page, /^Saved filters/, "New saved filter");
  // Two steps under one title: its name, then its query.
  const step = page.getByRole("dialog", { name: "New saved filter" });
  await step.getByRole("textbox", { name: "Name" }).fill("Urgent");
  await step.getByRole("button", { name: "Next" }).click();
  await step.getByRole("combobox", { name: "Query" }).fill("p1");
  await step.getByRole("button", { name: "Add", exact: true }).click();
  await expect(heading(page)).toHaveText("Urgent");
  await placeMenu(page, /^Urgent/, "Change query");
  await answer(page, "Query of Urgent", "p1 | today");
  await expect(page.getByRole("main").getByRole("combobox", { name: "Filter" })).toHaveValue("p1 | today");
  await axe(page);
});

test("the filter, a saved filter's query and a block's tasks complete on Down or Ctrl+Space, never by themselves", async ({ page }) => {
  await open(page);
  await placeMenu(page, /^Labels/, "New label");
  await answer(page, "New label", "calls", "Add");
  await page.getByRole("navigation", { name: "Places" }).getByRole("row", { name: /^Tasks/ }).click();
  await expect(heading(page)).toHaveText("Tasks");
  // The list of Tasks drawn, and the filter empty, before typing: typed while the place was
  // still arriving, the field was redrawn between keys and lost one ("@a").
  await expect(page.getByRole("main").getByRole("treegrid", { name: "Tasks" })).toBeVisible();
  const filter = page.getByRole("main").getByRole("combobox", { name: "Filter" });
  await expect(filter).toHaveValue("");
  await filter.focus();
  await page.keyboard.type("@ca");
  await expect(filter).toHaveValue("@ca");
  await expect(page.getByRole("listbox")).toHaveCount(0);
  await page.keyboard.press("ArrowDown");
  await expect(page.getByRole("option", { name: /calls/ })).toBeVisible();
  await page.keyboard.press("Enter");
  await expect(filter).toHaveValue("@calls");
  await placeMenu(page, /^Saved filters/, "New saved filter");
  const step = page.getByRole("dialog", { name: "New saved filter" });
  await step.getByRole("textbox", { name: "Name" }).fill("Calls");
  await step.getByRole("button", { name: "Next" }).click();
  const query = step.getByRole("combobox", { name: "Query" });
  await query.focus();
  await page.keyboard.type("@c");
  await page.keyboard.press("Control+Space");
  await expect(page.getByRole("option", { name: /calls/ })).toBeVisible();
  // The list closes on Escape and leaves the question open; the audit is of the question.
  await page.keyboard.press("Escape");
  await expect(page.getByRole("listbox")).toHaveCount(0);
  await expect(step).toBeVisible();
  await axe(page);
});

test("a task waits for another, and stops", async ({ page }) => {
  await open(page);
  await add(page, "Buy paint");
  await add(page, "Paint the fence");
  await page.getByRole("main").getByRole("row", { name: /^Paint the fence/ }).click();
  const details = page.getByRole("complementary", { name: "Task details" });
  await details.getByRole("button", { name: "Wait for" }).click();
  const picker = page.getByRole("dialog", { name: "What does Paint the fence wait for?" });
  await picker.getByRole("combobox", { name: "What does Paint the fence wait for?" }).fill("Buy");
  await page.getByRole("option", { name: /^Buy paint/ }).click();
  await picker.getByRole("button", { name: "Wait for it" }).click();
  const stop = details.getByRole("button", { name: "Stop waiting for Buy paint" });
  await expect(stop).toBeVisible();
  await stop.click();
  await expect(details.getByText("Nothing", { exact: true })).toBeVisible();
});

test("a planning setting applies when its field is left, and says so", async ({ page }) => {
  await open(page);
  await page.getByRole("button", { name: "Settings" }).click();
  const settings = page.getByRole("dialog", { name: "Settings" });
  await expect(settings.getByRole("tab", { name: "General" })).toHaveAttribute("aria-selected", "true");
  await settings.getByRole("tab", { name: "Planning" }).click();
  await axe(page);
  // Each setting as the core describes it: its name, its control, what it can be.
  await expect(settings.getByRole("checkbox", { name: "Completing a task completes its subtasks" })).toBeVisible();
  await expect(settings.getByRole("button", { name: /Announcements/ })).toContainText("Full sentences");
  await expect(settings.getByRole("button", { name: /Week starts on/ })).toBeVisible();
  // A device's own settings are not a browser's.
  await expect(settings.getByText("Backups go to")).toHaveCount(0);
  await settings.getByRole("textbox", { name: "Day ends" }).fill("21:30");
  await settings.getByRole("textbox", { name: "Day ends" }).press("Tab");
  await expect(page.locator('[aria-live="polite"]')).toContainText("21:30");
  await settings.getByRole("button", { name: "Close" }).click();
  await page.getByRole("button", { name: "Settings" }).click();
  await page.getByRole("tab", { name: "Planning" }).click();
  await expect(page.getByRole("textbox", { name: "Day ends" })).toHaveValue("21:30");
});

test("a time setting has the browser's clock beside it, in a group named for it, applied when picked", async ({ page }) => {
  await open(page);
  await page.getByRole("button", { name: "Settings" }).click();
  const settings = page.getByRole("dialog", { name: "Settings" });
  await settings.getByRole("tab", { name: "Planning" }).click();
  const dayEnds = settings.getByRole("group", { name: "Day ends" });
  await dayEnds.getByLabel("Choose a time").fill("20:45");
  await expect(dayEnds.getByRole("textbox", { name: "Day ends" })).toHaveValue("20:45");
  await expect(page.locator('[aria-live="polite"]')).toContainText("20:45");
  await settings.getByRole("button", { name: "Close" }).click();
  await page.getByRole("button", { name: "Settings" }).click();
  await page.getByRole("tab", { name: "Planning" }).click();
  await expect(page.getByRole("textbox", { name: "Day ends" })).toHaveValue("20:45");
});

test("a backup downloads, and restores into another browser", async ({ freshContext }) => {
  const here = await (await freshContext()).newPage();
  await open(here);
  await add(here, "Remember this");
  await here.getByRole("button", { name: "Settings" }).click();
  await here.getByRole("tab", { name: "Backups" }).click();
  const downloading = here.waitForEvent("download");
  await here.getByRole("button", { name: "Back up now" }).click();
  const file = await downloading;
  expect(file.suggestedFilename()).toMatch(/^lumenna-.*\.lumbak$/);
  const path = await file.path();

  const there = await (await freshContext()).newPage();
  await open(there);
  await there.getByRole("button", { name: "Settings" }).click();
  await there.getByRole("tab", { name: "Backups" }).click();
  const choosing = there.waitForEvent("filechooser");
  await there.getByRole("button", { name: "Restore from a Backup" }).click();
  await (await choosing).setFiles(path);
  // A restore merges every document in the worker, which takes a while beside other tests.
  await expect(there.locator('[aria-live="polite"]')).toContainText("Restored", { timeout: 20_000 });
  await there.getByRole("button", { name: "Close" }).click();
  await expect(there.getByRole("main").getByRole("row", { name: /^Remember this/ })).toBeVisible();
});

test("backups go into a folder chosen once, the oldest beyond those kept removed", async ({ page, browserName }) => {
  // The File System Access API's folder is Chromium's; elsewhere the page offers only downloads.
  test.skip(browserName !== "chromium", "only Chromium can be given a folder");
  // The folder picker stands in for the system's: a folder in this origin's private storage,
  // which answers as a folder the person chose does. Ten old backups are there already. (Read
  // back from IndexedDB, such a folder crashes Playwright's Chromium; a chosen one does not, so
  // keeping it across a reload is not tested here.)
  await pickFolders(page, ["picked"], Array.from({ length: 10 }, (_, day) => `lumenna-202601${10 + day}T090000.000Z.lumbak`));
  await open(page);
  await page.getByRole("button", { name: "Settings" }).click();
  await page.getByRole("tab", { name: "Backups" }).click();
  await expect(page.getByText("once a day into the folder you choose")).toBeVisible();
  await page.getByRole("button", { name: "Choose a folder for backups" }).click();
  await expect(page.getByText("Backing up to the folder picked.")).toBeVisible();
  const names = () => filesIn(page, "picked");
  // One taken at once, the oldest of the ten gone, and what else is there left alone.
  await expect.poll(names).toHaveLength(11);
  const now = await names();
  expect(now).toContain("notes.txt");
  expect(now).not.toContain("lumenna-20260110T090000.000Z.lumbak");
  expect(now.filter((name) => name.startsWith("lumenna-2026") && !name.startsWith("lumenna-202601"))).toHaveLength(1);
});

test("a block's flags follow its kind, and its settings are kept", async ({ page }) => {
  await open(page);
  await places(page).getByRole("row", { name: /^Blocks/ }).click();
  await page.getByRole("button", { name: "New block" }).click();
  const form = page.getByRole("dialog", { name: "New Block" });
  await form.getByRole("textbox", { name: "Name", exact: true }).fill("Commute");
  await form.getByRole("button", { name: /Kind/ }).click();
  await page.getByRole("option", { name: "Break" }).click();
  const takes = form.getByRole("checkbox", { name: "Takes tasks" });
  await expect(takes).not.toBeChecked();
  // Someone who works on the train.
  await takes.focus();
  await page.keyboard.press("Space");
  await expect(takes).toBeChecked();
  await form.getByRole("combobox", { name: "Tasks from" }).fill("#Inbox");
  await form.getByRole("button", { name: /Colour/ }).click();
  await page.getByRole("option", { name: /^teal/ }).click();
  await axe(page);
  await form.getByRole("button", { name: "Add", exact: true }).click();
  await expect(form).toBeHidden();
  await page.getByRole("treegrid", { name: "Blocks" }).getByRole("row", { name: /^Commute/ }).focus();
  await page.keyboard.press("Enter");
  const change = page.getByRole("dialog", { name: /^Change Commute/ });
  await expect(change.getByRole("checkbox", { name: "Takes tasks" })).toBeChecked();
  await expect(change.getByRole("combobox", { name: "Tasks from" })).toHaveValue("#Inbox");
  await expect(change.getByRole("button", { name: /Colour/ })).toContainText("teal");
});

test("space pauses a running timer, and the menu offers resume and stop", async ({ page }) => {
  await open(page);
  await add(page, "Write report");
  await places(page).getByRole("row", { name: /^Today/ }).click();
  await page.getByRole("button", { name: "New block" }).click();
  const form = page.getByRole("dialog", { name: "New Block" });
  await form.getByRole("textbox", { name: "Name", exact: true }).fill("Deep work");
  await form.getByRole("textbox", { name: "Starts at" }).fill("11:30pm");
  await form.getByRole("textbox", { name: "Lasts, in minutes", exact: true }).fill("25");
  await form.getByRole("button", { name: "Add", exact: true }).click();
  const day = page.getByRole("treegrid", { name: "The day" });
  await day.getByRole("row", { name: /Deep work/ }).focus();
  await page.keyboard.press("Shift+F10");
  await page.getByRole("menuitem", { name: "Assign a task" }).click();
  await page.getByRole("combobox", { name: "Assign a task to Deep work" }).fill("Write");
  await page.getByRole("option", { name: /^Write report/ }).click();
  await page.getByRole("button", { name: "Assign" }).click();
  await page.getByRole("dialog", { name: "Planned length" }).getByRole("button", { name: "Save" }).click();
  // Focus comes back to the block the task was assigned from, then moves to the sitting.
  await expect(day.getByRole("row", { name: /Deep work/ })).toBeFocused();
  const sitting = day.getByRole("row", { name: /^Write report/ });
  await sitting.focus();
  await page.keyboard.press("Space");
  await expect(sitting).toHaveAccessibleName(/in progress/);
  await page.keyboard.press("Space");
  await expect(sitting).toHaveAccessibleName(/paused/);
  await page.keyboard.press("Shift+F10");
  await expect(page.getByRole("menuitem", { name: "Resume timer" })).toBeVisible();
  await expect(page.getByRole("menuitem", { name: "Stop timer" })).toBeVisible();
  await expect(page.getByRole("menuitem", { name: "Pause timer" })).toHaveCount(0);
});

test("ctrl+z undoes from the list, and ctrl+y redoes", async ({ page }) => {
  await open(page);
  await add(page, "Buy milk");
  const row = page.getByRole("main").getByRole("row", { name: /^Buy milk/ });
  await row.focus();
  await page.keyboard.press("Control+z");
  await expect(row).toHaveCount(0);
  await page.getByRole("main").getByRole("treegrid").focus();
  await page.keyboard.press("Control+y");
  await expect(row).toBeVisible();
});

test("a weight that is not a number is refused at the field, not taken as inherit", async ({ page }) => {
  await open(page);
  await placeMenu(page, /^Projects/, "New project");
  await answer(page, "New project", "Garden", "Add");
  await placeMenu(page, /^Garden/, "Weight");
  const dialog = page.getByRole("dialog", { name: "Weight of Garden" });
  const field = dialog.getByRole("textbox", { name: "Weight" });
  await field.fill("1,5");
  await dialog.getByRole("button", { name: "Save" }).click();
  await expect(field).toHaveAttribute("aria-invalid", "true");
  await expect(field).toHaveAccessibleDescription(/is not a weight/);
  await field.fill("1.5");
  await dialog.getByRole("button", { name: "Save" }).click();
  await expect(dialog).toBeHidden();
  await expect(page.locator('[aria-live="polite"]')).toContainText("Garden");
});

test("a task's project is chosen from the projects, each saying its level, and Enter in the title saves", async ({ page }) => {
  await open(page);
  await placeMenu(page, /^Projects/, "New project");
  await answer(page, "New project", "Work", "Add");
  await placeMenu(page, /^Work/, "New project inside");
  await answer(page, "New project inside Work", "Reports", "Add");
  await places(page).getByRole("row", { name: /^Inbox/ }).click();
  await add(page, "File the summary");
  await page.getByRole("main").getByRole("row", { name: /^File the summary/ }).click();
  const details = page.getByRole("complementary", { name: "Task details" });
  await details.getByRole("button", { name: /Project/ }).click();
  const names = await page.getByRole("option").evaluateAll((options) =>
    options.map((option) => option.getAttribute("aria-label") ?? option.textContent),
  );
  expect(names).toEqual(["Inbox", "Work", "Reports, level 2"]);
  // Typing finds a project by its name.
  await page.keyboard.type("Rep");
  await page.keyboard.press("Enter");
  await expect(details.getByRole("button", { name: /Project/ })).toContainText("Reports");
  const title = details.getByRole("textbox", { name: "Title" });
  await title.fill("File the whole summary");
  await title.press("Enter");
  // Saved, it has left the Inbox for Reports, under its new title.
  await expect(page.getByRole("main").getByRole("row", { name: /^File the summary/ })).toHaveCount(0);
  await places(page).getByRole("row", { name: /^Reports/ }).click();
  await expect(page.getByRole("main").getByRole("row", { name: /^File the whole summary/ })).toBeVisible();
});

test("question mark lists the keys the web binds, grouped as the menus are", async ({ page }) => {
  await open(page);
  await places(page).getByRole("row", { name: /^Inbox/ }).focus();
  await page.keyboard.press("Shift+Slash");
  const dialog = page.getByRole("dialog", { name: "Keyboard shortcuts" });
  await expect(dialog).toBeVisible();
  await expect(dialog.getByRole("heading", { level: 3 })).toHaveText([
    "File", "Edit", "View", "Task", "Day", "In a list", "In a dialog", "Help",
  ]);
  const edit = dialog.getByRole("table", { name: "Edit" });
  await expect(edit.getByRole("row", { name: /Undo/ })).toBeVisible();
  await expect(edit.getByRole("columnheader")).toHaveText(["Key", "Command"]);
  // Every shared command, with the key the web uses where the browser keeps the shared one.
  const file = dialog.getByRole("table", { name: "File" });
  await expect(file.getByRole("row", { name: /New task/ }).getByRole("cell").first()).toHaveText(/Shift\+Q$/);
  await expect(dialog.getByRole("cell", { name: "Quit" })).toHaveCount(0);
  await expect(dialog.getByRole("table", { name: "Task" }).getByRole("row")).toHaveCount(5);
  await expect(dialog.getByRole("cell", { name: "?" })).toBeVisible();
  await axe(page);
  await page.keyboard.press("Escape");
  await expect(dialog).toBeHidden();
  // In a field, "?" is typed.
  await page.getByRole("button", { name: "Keyboard shortcuts" }).click();
  await expect(dialog).toBeVisible();
  await dialog.getByRole("button", { name: "Close" }).click();
  await page.getByRole("button", { name: "New task" }).click();
  await page.keyboard.press("Shift+Slash");
  await expect(page.getByRole("combobox", { name: "Task" })).toHaveValue("?");
});

test("every shared command works on the web's key", async ({ page }) => {
  // Not a Mac, whatever this machine is, so the keys are live in fields as well.
  await page.addInitScript(() => Object.defineProperty(navigator, "platform", { get: () => "Linux x86_64" }));
  await open(page);
  const main = page.getByRole("main");
  const live = page.locator('[aria-live="polite"]');
  const details = page.getByRole("complementary", { name: "Task details" });
  await add(page, "Water the plants");
  await places(page).getByRole("row", { name: /^Tasks/ }).focus();

  // File
  const tasksPlace = places(page).getByRole("row", { name: /^Tasks/ });
  await page.keyboard.press("Alt+Shift+KeyQ");
  await expect(page.getByRole("combobox", { name: "Task" })).toBeFocused();
  await page.keyboard.press("Escape");
  await expect(tasksPlace).toBeFocused();
  await page.keyboard.press("Alt+Shift+KeyE");
  await expect(page.getByRole("dialog", { name: "Settings" })).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(tasksPlace).toBeFocused();
  await page.keyboard.press("Alt+Shift+KeyY");
  await expect(live).toContainText(/Syncing|Sync is not running/);
  await page.keyboard.press("Alt+Shift+KeyC");
  await expect(heading(page)).toHaveText(/Today|day/);
  await expect(page.getByRole("dialog", { name: "New block" })).toBeVisible();
  await page.getByRole("dialog", { name: "New block" }).getByRole("button", { name: "Cancel" }).click();
  // Closed, the dialog gives focus back to where it was.
  await expect(places(page).getByRole("row", { name: /^Tasks/ })).toBeFocused();

  // View
  await page.keyboard.press("Alt+Shift+Digit2");
  await expect(heading(page)).toHaveText("Tasks");
  await expect(main.getByRole("row", { name: /^Water the plants/ })).toBeFocused();
  await page.keyboard.press("Alt+Shift+Digit3");
  await expect(heading(page)).toHaveText("Blocks");
  await page.keyboard.press("Alt+Shift+Digit4");
  await expect(heading(page)).toHaveText("Trash");
  await page.keyboard.press("Alt+Shift+Digit5");
  await expect(heading(page)).toHaveText("History");
  await page.keyboard.press("Alt+Shift+Digit6");
  await expect(heading(page)).toHaveText("Review");
  await page.keyboard.press("Alt+Shift+Digit7");
  await expect(heading(page)).toHaveText("Time report");
  await page.keyboard.press("Alt+Shift+Digit8");
  await expect(heading(page)).toHaveText("Upcoming");
  await page.keyboard.press("Alt+Shift+Digit1");
  await expect(main.getByRole("toolbar", { name: "Day" })).toBeVisible();
  await page.keyboard.press("Alt+Shift+Digit2");
  await expect(main.getByRole("row", { name: /^Water the plants/ })).toBeFocused();
  // The row in hand is the task the details show, from the moment the list opens.
  await expect(details.getByRole("textbox", { name: "Title" })).toHaveValue("Water the plants");
  await page.keyboard.press("Alt+Shift+Period");
  await expect(details.getByRole("textbox", { name: "Title" })).toBeFocused();
  await page.keyboard.press("Alt+Shift+Comma");
  await expect(main.getByRole("row", { name: /^Water the plants/ })).toBeFocused();
  await page.keyboard.press("Alt+Shift+Period");
  await expect(details.getByRole("textbox", { name: "Title" })).toBeFocused();
  await page.keyboard.press("Alt+Shift+Period");
  await expect(places(page).locator(":focus")).toHaveCount(1);
  await page.keyboard.press("Alt+Shift+Comma");
  await expect(details.locator(":focus")).toHaveCount(1);
  await page.keyboard.press("Alt+Shift+Comma");
  await expect(main.getByRole("row", { name: /^Water the plants/ })).toBeFocused();

  // Edit: Filter Tasks, from another place too.
  await page.keyboard.press("Alt+Shift+Digit3");
  await page.keyboard.press("Alt+Shift+KeyF");
  await expect(main.getByRole("combobox", { name: "Filter" })).toBeFocused();
  await page.keyboard.press("Escape");
  await page.keyboard.press("Alt+Shift+Digit2");

  // Task, on the task in hand; with none, as in the empty trash, it says so.
  await page.keyboard.press("Alt+Shift+Digit4");
  await page.keyboard.press("Alt+Shift+KeyP");
  await expect(live).toContainText("No task selected");
  await page.keyboard.press("Alt+Shift+Digit2");
  await page.keyboard.press("Alt+Shift+KeyP");
  await expect(live).toContainText("There is no other project to move it to.");
  await page.keyboard.press("Alt+Shift+KeyW");
  await expect(live).toContainText(/block/i);
  await details.getByRole("textbox", { name: "Title" }).fill("Water the ferns");
  await page.keyboard.press("Alt+Shift+KeyV");
  await expect(main.getByRole("row", { name: /^Water the ferns/ })).toBeVisible();
  await main.getByRole("row", { name: /^Water the ferns/ }).focus();
  await page.keyboard.press("Alt+Shift+KeyK");
  await expect(main.getByRole("row", { name: /^Water the ferns/ })).toHaveCount(0);

  // Day, from another place: each goes to the day first.
  await page.keyboard.press("Alt+Shift+Digit1");
  await expect(main.getByRole("toolbar", { name: "Day" })).toBeVisible();
  await expect(heading(page)).not.toHaveText("");
  const today = (await heading(page).textContent()) ?? "";
  await page.keyboard.press("Alt+Shift+Digit2");
  await expect(heading(page)).toHaveText("Tasks");
  await page.keyboard.press("Alt+Shift+PageDown");
  await expect(main.getByRole("toolbar", { name: "Day" })).toBeVisible();
  await expect(heading(page)).not.toHaveText(today);
  await expect(heading(page)).not.toHaveText("Tasks");
  const tomorrow = (await heading(page).textContent()) ?? "";
  await page.keyboard.press("Alt+Shift+PageUp");
  await expect(heading(page)).toHaveText(today);
  await page.keyboard.press("Alt+Shift+PageDown");
  await expect(heading(page)).toHaveText(tomorrow);
  await page.keyboard.press("Alt+Shift+KeyO");
  await expect(heading(page)).toHaveText(today);
  await expect(main.locator('[role="row"]:focus')).toHaveCount(1);
  await page.keyboard.press("Alt+Shift+KeyG");
  await expect(page.getByRole("dialog", { name: /day/i })).toBeVisible();
  await page.keyboard.press("Escape");
});

test("on a Mac, Option+Shift types its symbol in a field, but Save changes still saves there", async ({ page }) => {
  await page.addInitScript(() => Object.defineProperty(navigator, "platform", { get: () => "MacIntel" }));
  await open(page);
  await add(page, "Water the plants");
  const main = page.getByRole("main");
  const details = page.getByRole("complementary", { name: "Task details" });
  // Whatever keeps a key from typing calls preventDefault on it: record each that does.
  await page.evaluate(() => {
    const taken: string[] = ((window as unknown as { taken: string[] }).taken = []);
    const prevent = Event.prototype.preventDefault;
    Event.prototype.preventDefault = function (this: Event) {
      if (this instanceof KeyboardEvent) taken.push(this.code);
      return prevent.call(this);
    };
  });
  const filter = main.getByRole("combobox", { name: "Filter" });
  await filter.focus();
  await page.keyboard.press("Alt+Shift+KeyQ");
  await page.keyboard.press("Alt+Shift+Digit3");
  await expect(page.getByRole("dialog")).toHaveCount(0);
  await expect(heading(page)).toHaveText("Tasks");
  expect(await page.evaluate(() => (window as unknown as { taken: string[] }).taken)).toEqual([]);
  // Out of a field, the same key is the command.
  await main.getByRole("row", { name: /^Water the plants/ }).click();
  await page.keyboard.press("Alt+Shift+KeyQ");
  await expect(page.getByRole("combobox", { name: "Task" })).toBeFocused();
  await page.keyboard.press("Escape");
  // In the title, Save changes saves.
  const title = details.getByRole("textbox", { name: "Title" });
  await title.fill("Water the ferns");
  await page.keyboard.press("Alt+Shift+KeyV");
  await expect(main.getByRole("row", { name: /^Water the ferns/ })).toBeVisible();
  // The help says Option, as a Mac does.
  await page.getByRole("button", { name: "Keyboard shortcuts" }).click();
  await expect(page.getByRole("dialog", { name: "Keyboard shortcuts" }).getByRole("cell", { name: "Option+Shift+Q" })).toBeVisible();
});

test("about is a settings page here, its lines to read and its addresses links", async ({ page }) => {
  await open(page);
  await page.getByRole("button", { name: "Settings" }).click();
  const settings = page.getByRole("dialog", { name: "Settings" });
  await settings.getByRole("tab", { name: "About" }).click();
  await expect(settings.getByText(/^Version /)).toBeVisible();
  await expect(settings.getByRole("link", { name: /^https:\/\// }).first()).toBeVisible();
  // A browser keeps no backups of the core's folder settings: those settings are not offered.
  await settings.getByRole("tab", { name: "Backups" }).click();
  await expect(settings.getByRole("button", { name: /Back up now/i })).toBeVisible();
  await axe(page);
});
