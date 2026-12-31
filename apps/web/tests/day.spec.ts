// The day, blocks, and asking before deleting from the trash — read back through the browser's
// accessibility tree, as the other tests are.

import { expect, test } from "./fixtures";
import type { Page } from "./fixtures";
import AxeBuilder from "@axe-core/playwright";
import { addBlock, newBlock } from "./driving";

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

async function place(page: Page, name: RegExp) {
  await page.getByRole("navigation", { name: "Places" }).getByRole("row", { name }).click();
}

async function axe(page: Page) {
  const results = await new AxeBuilder({ page }).analyze();
  expect(results.violations.map((v) => `${v.id}: ${v.nodes.map((n) => n.target).join(", ")}`)).toEqual([]);
}

test("deleting from the trash asks first, with Cancel focused, and Cancel keeps the task", async ({ page }) => {
  await open(page);
  await add(page, "Old idea");
  const tasks = page.getByRole("main");
  await tasks.getByRole("row", { name: /^Old idea/ }).focus();
  await page.keyboard.press("Delete");
  // Gone from Tasks first, or the row focused next can be this list's, not the trash's.
  await expect(tasks.getByRole("row", { name: /^Old idea/ })).toHaveCount(0);
  await place(page, /^Trash/);
  await tasks.getByRole("row", { name: /^Old idea/ }).focus();
  await page.keyboard.press("Delete");
  const question = page.getByRole("alertdialog", { name: "Delete Old idea from the trash?" });
  await expect(question).toBeVisible();
  await expect(question).toHaveAccessibleDescription(/Undo can bring it back/);
  await expect(question.getByRole("button", { name: "Cancel" })).toBeFocused();
  await axe(page);
  await page.keyboard.press("Escape");
  await expect(question).toBeHidden();
  await expect(tasks.getByRole("row", { name: /^Old idea/ })).toBeFocused();
  await page.keyboard.press("Delete");
  await question.getByRole("button", { name: "Delete", exact: true }).click();
  await expect(tasks.getByRole("row", { name: /^Old idea/ })).toHaveCount(0);
});

test("on a Mac the Delete key, which a browser calls Backspace, deletes the row", async ({ page }) => {
  await page.addInitScript(() => Object.defineProperty(navigator, "platform", { get: () => "MacIntel" }));
  await open(page);
  await add(page, "Old news");
  const tasks = page.getByRole("main");
  await tasks.getByRole("row", { name: /^Old news/ }).focus();
  await page.keyboard.press("Backspace");
  await expect(tasks.getByRole("row", { name: /^Old news/ })).toHaveCount(0);
  await place(page, /^Trash/);
  await tasks.getByRole("row", { name: /^Old news/ }).focus();
  await page.keyboard.press("Meta+Backspace");
  await expect(page.getByRole("alertdialog", { name: "Delete Old news from the trash?" })).toBeVisible();
});

test("a command a trashed task does not offer is refused in the core's words, not as no task", async ({ page }) => {
  await page.addInitScript(() => Object.defineProperty(navigator, "platform", { get: () => "Linux x86_64" }));
  await open(page);
  await add(page, "Old idea");
  const tasks = page.getByRole("main");
  await tasks.getByRole("row", { name: /^Old idea/ }).focus();
  await page.keyboard.press("Delete");
  await expect(tasks.getByRole("row", { name: /^Old idea/ })).toHaveCount(0);
  await place(page, /^Trash/);
  await tasks.getByRole("row", { name: /^Old idea/ }).focus();
  await page.keyboard.press("Alt+Shift+KeyK");
  const live = page.locator('[aria-live="polite"]');
  await expect(live).toContainText("That does not apply here.");
  await expect(live).not.toContainText("No task selected");
});

test("the day opens with its summary, and a block added there is listed", async ({ page }) => {
  await open(page);
  await place(page, /^Today/);
  const day = page.getByRole("treegrid", { name: "The day" });
  await expect(day.getByRole("row").first()).toHaveAccessibleName(/^Today/);
  await addBlock(page, "Deep work", "9am");
  await expect(day.getByRole("row", { name: /Deep work, 1 hour, work block/ })).toBeVisible();
  await axe(page);
});

test("a task assigned from a block is a sitting beneath it, and Space times it", async ({ page }) => {
  await open(page);
  await add(page, "Write report");
  await place(page, /^Today/);
  await addBlock(page, "Deep work", "11:00pm");
  const day = page.getByRole("treegrid", { name: "The day" });
  const block = day.getByRole("row", { name: /Deep work/ });
  await block.focus();
  await page.keyboard.press("Shift+F10");
  await page.getByRole("menuitem", { name: "Assign a task" }).click();
  const picker = page.getByRole("dialog", { name: "Assign a task to Deep work" });
  await picker.getByRole("combobox", { name: "Assign a task to Deep work" }).fill("Write");
  await page.getByRole("option", { name: /^Write report/ }).click();
  await picker.getByRole("button", { name: "Assign" }).click();
  const minutes = page.getByRole("dialog", { name: "Planned length" });
  await minutes.getByRole("textbox", { name: "Planned length" }).fill("30m");
  await minutes.getByRole("button", { name: "Save" }).click();
  const sitting = day.getByRole("row", { name: /^Write report/ });
  await expect(sitting).toHaveAttribute("aria-level", "2");
  await expect(block).toHaveAccessibleName(/1 task assigned/);
  // Focus is back on the block the task was assigned from before the person moves on.
  await expect(block).toBeFocused();
  await sitting.focus();
  await page.keyboard.press("Space");
  await expect(sitting).toHaveAccessibleName(/in progress/);
  await expect(sitting).toBeFocused();
});

test("a sitting's planned length refuses what is not a length, and the dialog stays", async ({ page }) => {
  await open(page);
  await add(page, "Write report");
  await place(page, /^Today/);
  await addBlock(page, "Deep work", "11:00pm");
  const day = page.getByRole("treegrid", { name: "The day" });
  await day.getByRole("row", { name: /Deep work/ }).focus();
  await page.keyboard.press("Shift+F10");
  await page.getByRole("menuitem", { name: "Assign a task" }).click();
  await page.getByRole("combobox", { name: "Assign a task to Deep work" }).fill("Write");
  await page.getByRole("option", { name: /^Write report/ }).click();
  await page.getByRole("button", { name: "Assign" }).click();
  const field = page.getByRole("textbox", { name: "Planned length" });
  await field.fill("soon");
  await page.getByRole("button", { name: "Save" }).click();
  await expect(field).toHaveAttribute("aria-invalid", "true");
  await expect(field).toHaveAccessibleDescription(/could not read a duration/);
});

test("moving to the next day says it, and Go to now comes back to today", async ({ page }) => {
  await open(page);
  await place(page, /^Today/);
  await page.getByRole("button", { name: "Next day" }).click();
  await expect(page.getByRole("main").getByRole("heading", { level: 2 })).toHaveText("Tomorrow");
  await expect(page.locator('[aria-live="polite"]')).toContainText("Tomorrow");
  const now = page.getByRole("button", { name: "Go to now" });
  await now.click();
  await expect(page.getByRole("main").getByRole("heading", { level: 2 })).toHaveText("Today");
  // Pressed from its toolbar, focus stays on the button, so it can be pressed again.
  await expect(now).toBeFocused();
});

test("today's buttons are the core's own actions for it, in its order, then its menus", async ({ page }) => {
  await open(page);
  await place(page, /^Today/);
  const buttons = page.getByRole("main").getByRole("toolbar", { name: "Day" }).getByRole("button");
  const names = ["New block", "Previous day", "Next day", "Go to day", "Go to now", "Time left", "Print", "Undo", "Redo", "Day actions", "Actions"];
  await expect(buttons).toHaveCount(names.length);
  for (const [at, name] of names.entries()) await expect(buttons.nth(at)).toHaveAccessibleName(name);
  // One that asks something first says it opens a dialog, its ellipsis no part of its name.
  await expect(buttons.first()).toHaveAttribute("aria-haspopup", "dialog");
  await expect(buttons.nth(2)).not.toHaveAttribute("aria-haspopup", /.+/);
  await axe(page);
});

test("today's Time left says the timer as the core has it", async ({ page }) => {
  await open(page);
  await place(page, /^Today/);
  await page.getByRole("main").getByRole("toolbar", { name: "Day" }).getByRole("button", { name: "Time left" }).click();
  await expect(page.getByRole("contentinfo")).toContainText("No timer is running.");
});

test("enter on a trashed task restores it, as it does on every platform", async ({ page }) => {
  await open(page);
  await add(page, "Old idea");
  const tasks = page.getByRole("main");
  await tasks.getByRole("row", { name: /^Old idea/ }).focus();
  await page.keyboard.press("Delete");
  await expect(tasks.getByRole("row", { name: /^Old idea/ })).toHaveCount(0);
  await place(page, /^Trash/);
  await tasks.getByRole("row", { name: /^Old idea/ }).focus();
  await page.keyboard.press("Enter");
  await expect(tasks.getByRole("row", { name: /^Old idea/ })).toHaveCount(0);
  await place(page, /^Tasks/);
  await expect(tasks.getByRole("row", { name: /^Old idea/ })).toBeVisible();
});

test("a block longer than a day is refused in the core's words, and the form stays", async ({ page }) => {
  await open(page);
  await place(page, /^Today/);
  const form = await newBlock(page);
  await form.getByRole("textbox", { name: "Name", exact: true }).fill("Sabbath");
  await form.getByRole("textbox", { name: "Lasts, in minutes" }).fill("1500");
  await form.getByRole("button", { name: "Add", exact: true }).click();
  await expect(form.getByRole("alert")).toHaveText(/^a block can last at most 24 hours/i);
  await form.getByRole("textbox", { name: "Lasts, in minutes" }).fill("1440");
  await form.getByRole("button", { name: "Add", exact: true }).click();
  await expect(form).toBeHidden();
  await expect(page.getByRole("treegrid", { name: "The day" }).getByRole("row", { name: /Sabbath/ })).toBeVisible();
});

test("a block with no time of day asks how many days, and one of its own opens its meeting in another tab", async ({ page, context }) => {
  await open(page);
  await place(page, /^Today/);
  const form = await newBlock(page);
  await form.getByRole("textbox", { name: "Name", exact: true }).fill("Conference");
  await form.getByRole("checkbox", { name: "All day, at no set time" }).focus();
  await page.keyboard.press("Space");
  await expect(form.getByRole("textbox", { name: "Starts at" })).toHaveCount(0);
  await form.getByRole("textbox", { name: "Lasts, in days" }).fill("3");
  await form.getByRole("textbox", { name: "Place", exact: true }).fill("Smith Hall");
  await form.getByRole("textbox", { name: "Link to join" }).fill("meet.example.com/abc");
  await axe(page);
  await form.getByRole("button", { name: "Add", exact: true }).click();
  await expect(form).toBeHidden();
  const row = page.getByRole("treegrid", { name: "The day" }).getByRole("row", { name: /^All day, Conference, day 1 of 3, .*at Smith Hall/ });
  await expect(row).toBeVisible();
  await context.route(/meet\.example\.com|google\.com/, (route) => route.fulfill({ body: "opened" }));
  for (const [item, address] of [["Join meeting", "https://meet.example.com/abc"], ["Open in maps", /google\.com\/maps.*Smith%20Hall/]] as const) {
    await row.focus();
    await page.keyboard.press("Shift+F10");
    const opened = context.waitForEvent("page");
    await page.getByRole("menuitem", { name: item }).click();
    const tab = await opened;
    await expect(tab).toHaveURL(address);
    expect(await tab.evaluate(() => window.opener)).toBeNull();
    await tab.close();
  }
});

test("an event is given to the share sheet, and downloads where the browser has none", async ({ page }) => {
  // The system's own sheet is outside the page: this stands in for it, keeping what it was given.
  await page.addInitScript(() => {
    const given = window as unknown as { shared: string[] };
    given.shared = [];
    navigator.canShare = () => true;
    navigator.share = async ({ files } = {}) => {
      for (const file of files ?? []) given.shared.push(file.name, file.type, await file.text());
    };
  });
  await open(page);
  await place(page, /^Today/);
  const form = await newBlock(page);
  await form.getByRole("textbox", { name: "Name", exact: true }).fill("Dinner");
  await form.getByRole("button", { name: /Kind/ }).click();
  await page.getByRole("option", { name: "Event" }).click();
  await form.getByRole("button", { name: "Add", exact: true }).click();
  await expect(form).toBeHidden();
  const row = page.getByRole("treegrid", { name: "The day" }).getByRole("row", { name: /Dinner/ });
  const share = async () => {
    await row.focus();
    await page.keyboard.press("Shift+F10");
    await page.getByRole("menuitem", { name: "Share event" }).click();
  };
  await share();
  const shared = () => page.evaluate(() => (window as unknown as { shared: string[] }).shared);
  await expect.poll(shared).toEqual(["Dinner.ics", "text/calendar", expect.stringContaining("SUMMARY:Dinner")]);
  await page.evaluate(() => (navigator.canShare = () => false));
  const downloading = page.waitForEvent("download");
  await share();
  expect((await downloading).suggestedFilename()).toBe("Dinner.ics");
});

test("print asks what, opens the browser's dialog on the page alone, and downloads braille", async ({ page }) => {
  // The dialog is outside the page: this stands in for it, in the frame printed as in the page itself.
  await page.addInitScript(() => {
    window.print = () => {
      const top = window.top as unknown as { printed?: string[] };
      (top.printed ??= []).push(`${window === window.top ? "page" : "frame"} ${document.title}: ${document.querySelector("h1")?.textContent}`);
    };
  });
  await open(page);
  await place(page, /^Today/);
  await addBlock(page, "Standup", "11:30pm");
  await page.keyboard.press("ControlOrMeta+p");
  const what = page.getByRole("combobox", { name: "Print" });
  // What is shown is offered first.
  await expect(what).toBeFocused();
  const pick = async (option: RegExp) => {
    await what.press("ArrowDown");
    await page.getByRole("option", { name: option }).first().click();
    await page.getByRole("dialog").getByRole("button", { name: "Print", exact: true }).click();
    await expect(what).toBeHidden();
  };
  await pick(/day/i);
  const printed = () => page.evaluate(() => (window as unknown as { printed?: string[] }).printed ?? []);
  await expect.poll(printed).toEqual([expect.stringMatching(/^frame (.+ \d{4}): \1$/)]);
  await expect(page.locator("iframe[data-print]")).toHaveAttribute("aria-hidden", "true");
  // The person is where they were, never in the frame.
  await expect(page.locator("iframe[data-print]")).not.toBeFocused();
  await page.keyboard.press("ControlOrMeta+p");
  await expect(what).toBeFocused();
  const downloading = page.waitForEvent("download");
  await pick(/braille/i);
  expect((await downloading).suggestedFilename()).toMatch(/^Lumenna \d{4}-\d{2}-\d{2}\.brf$/);
});

test("a repeating block asks which occurrences a change is for", async ({ page }) => {
  await open(page);
  await place(page, /^Today/);
  await addBlock(page, "Standup", "11:30pm", { repeat: "every day" });
  const day = page.getByRole("treegrid", { name: "The day" });
  await day.getByRole("row", { name: /Standup/ }).focus();
  await page.keyboard.press("Enter");
  const which = page.getByRole("alertdialog", { name: "Change Standup" });
  await expect(which.getByRole("button", { name: "Cancel" })).toBeFocused();
  await which.getByRole("button", { name: "Today Only" }).click();
  const form = page.getByRole("dialog", { name: "Change Standup, this day only" });
  await expect(form.getByRole("textbox", { name: "Repeats", exact: true })).toHaveCount(0);
  await form.getByRole("textbox", { name: "Lasts, in minutes", exact: true }).fill("15");
  await form.getByRole("button", { name: "Save" }).click();
  await expect(day.getByRole("row", { name: /Standup, 15 minutes.*changed for this day/ })).toBeVisible();
});

test("the blocks list every series, and Delete asks before deleting one", async ({ page }) => {
  await open(page);
  await place(page, /^Blocks/);
  await addBlock(page, "Gym", "7am", { repeat: "every weekday" });
  const blocks = page.getByRole("treegrid", { name: "Blocks" });
  const gym = blocks.getByRole("row", { name: /^Gym/ });
  await expect(gym).toBeVisible();
  await axe(page);
  await gym.focus();
  await page.keyboard.press("Delete");
  await page.getByRole("alertdialog", { name: "Delete Gym?" }).getByRole("button", { name: "Delete block" }).click();
  await expect(gym).toHaveCount(0);
});

test("a task is put in a block from its own details", async ({ page }) => {
  await open(page);
  // Added from Tasks: New task is a list's own button, not the day's.
  await add(page, "Write report");
  await place(page, /^Today/);
  // Ending at midnight, so today's is never over yet whenever the test runs: the week's work
  // blocks leave out those already over.
  await addBlock(page, "Deep work", "11:00pm");
  await place(page, /^Tasks/);
  await page.getByRole("main").getByRole("row", { name: /^Write report/ }).click();
  await page.getByRole("complementary", { name: "Task details" }).getByRole("button", { name: "Put in a block" }).click();
  const picker = page.getByRole("dialog", { name: "Put Write report in a block" });
  await picker.getByRole("combobox", { name: "Put Write report in a block" }).fill("Deep");
  await page.getByRole("option", { name: /Deep work/ }).click();
  await picker.getByRole("button", { name: "Put it there" }).click();
  await page.getByRole("dialog", { name: "Planned length" }).getByRole("button", { name: "Save" }).click();
  await place(page, /^Today/);
  await expect(page.getByRole("treegrid", { name: "The day" }).getByRole("row", { name: /^Write report/ })).toBeVisible();
});

test("a task row's menu offers the core's actions, in order, and runs them after closing", async ({ page }) => {
  await open(page);
  await add(page, "Water plants");
  const row = page.getByRole("main").getByRole("row", { name: /^Water plants/ });
  await row.focus();
  await page.keyboard.press("Shift+F10");
  const items = page.getByRole("menuitem");
  await expect(items).toHaveText([
    "Mark done",
    "Edit details",
    "Put in a block",
    "Move to project",
    "Make subtask of",
    "Wait for",
    "Energy",
    "Reminders",
    "Duplicate",
    "Save as template",
    "Move to trash",
  ]);
  await axe(page);
  await page.getByRole("menuitem", { name: "Move to project" }).click();
  // Nothing else to move it to: the core says so, and nothing opens.
  await expect(page.locator('[aria-live="polite"]')).toContainText("There is no other project to move it to.");
  await expect(page.getByRole("dialog")).toHaveCount(0);
  await expect(row).toBeFocused();
  await page.keyboard.press("Shift+F10");
  await page.getByRole("menuitem", { name: "Move to trash" }).click();
  await expect(row).toHaveCount(0);
});

test("a new block starts at the next whole hour today, and when the day starts on a day typed", async ({ page }) => {
  await open(page);
  await place(page, /^Blocks/);
  // Today: the next whole hour, never before the day starts (08:00 unless changed), at most 23:00
  // — worked out before and after the form opens, in case the hour turns over in between.
  const next = () => `${String(Math.max(8, Math.min(new Date().getHours() + 1, 23))).padStart(2, "0")}:00`;
  const before = next();
  await page.getByRole("button", { name: "New block" }).click();
  const form = page.getByRole("dialog", { name: "New Block" });
  const starts = form.getByRole("textbox", { name: "Starts at" });
  await expect(starts).not.toHaveValue("");
  expect([before, next()]).toContain(await starts.inputValue());
  // Another day: when the day starts.
  await form.getByRole("textbox", { name: "Day", exact: true }).fill("tomorrow");
  await expect(starts).toHaveValue("08:00");
  // Once the start is the person's own, a new day leaves it.
  await starts.fill("18:15");
  await form.getByRole("textbox", { name: "Day", exact: true }).fill("today");
  await expect(starts).toHaveValue("18:15");
});

test("a block's day and start have the browser's pickers beside their lines, which fill them", async ({ page }) => {
  await open(page);
  await place(page, /^Blocks/);
  await page.getByRole("button", { name: "New block" }).click();
  const form = page.getByRole("dialog", { name: "New Block" });
  await form.getByLabel("Choose a day").fill("2030-01-15");
  await expect(form.getByRole("textbox", { name: "Day", exact: true })).toHaveValue("2030-01-15");
  await form.getByLabel("Choose a time").fill("14:30");
  await expect(form.getByRole("textbox", { name: "Starts at" })).toHaveValue("14:30");
  // The line still takes words, and the picker follows it when it holds a time.
  await form.getByRole("textbox", { name: "Starts at" }).fill("09:15");
  await expect(form.getByLabel("Choose a time")).toHaveValue("09:15");
  const audit = await new AxeBuilder({ page }).include("[role=dialog]").analyze();
  expect(audit.violations).toEqual([]);
});

test("go to day has a calendar beside its line, open on the day shown, which fills the line", async ({ page }) => {
  await open(page);
  await place(page, /^Today/);
  await page.getByRole("button", { name: "Go to day" }).click();
  const dialog = page.getByRole("dialog");
  const calendar = dialog.getByLabel("Choose a day");
  const today = await page.evaluate(() => {
    const now = new Date();
    return `${now.getFullYear()}-${String(now.getMonth() + 1).padStart(2, "0")}-${String(now.getDate()).padStart(2, "0")}`;
  });
  await expect(calendar).toHaveValue(today);
  await calendar.fill("2030-01-15");
  await expect(dialog.getByRole("textbox", { name: "Day", exact: true })).toHaveValue("2030-01-15");
  await dialog.getByRole("button", { name: "Go" }).click();
  await expect(page.getByRole("main").getByRole("heading", { level: 2 })).toContainText("2030");
});

test("a braille display is given each row short: states, lengths and kinds", async ({ page }) => {
  await open(page);
  await add(page, "pay the rent yesterday");
  await place(page, /^Tasks/);
  const rent = page.getByRole("main").getByRole("row", { name: /^pay the rent/ });
  await expect(rent).toHaveAccessibleName(/overdue/);
  await expect(rent).toHaveAttribute("aria-braillelabel", /ovd/);

  await place(page, /^Today/);
  await addBlock(page, "Evening", "9pm");
  const block = page.getByRole("main").getByRole("row", { name: /Evening/ });
  await expect(block).toHaveAccessibleName(/1 hour, work block/);
  await expect(block).toHaveAttribute("aria-braillelabel", /Evening, 1:00, wrk/);
  await axe(page);
});

test("the day is drawn beside its list, hidden from a screen reader, and a block dragged there is moved", async ({ page }) => {
  await open(page);
  await place(page, /^Today/);
  await page.getByRole("button", { name: "Next day" }).click();
  await addBlock(page, "Write", "9am");
  const main = page.getByRole("main");
  const row = main.getByRole("row", { name: /Write/ });
  await expect(row).toContainText(/9:00.AM to 10:00.AM/);
  await main.getByRole("row").first().focus();
  // Out of the accessibility tree, so found by its class.
  const drawing = main.locator(".timeline");
  await expect(drawing).toHaveAttribute("aria-hidden", "true");
  const block = drawing.locator(".block");
  await block.click();
  await expect(row).toBeFocused();
  await expect(block).toHaveClass(/held/);
  // Down by an hour and a half of its day, and let go of; the list says so.
  const day = (await drawing.locator(".space").boundingBox())!;
  const from = (await block.boundingBox())!;
  const drag = async (y: number, by: number) => {
    await page.mouse.move(from.x + 30, y);
    await page.mouse.down();
    await page.mouse.move(from.x + 30, y + by / 2);
    await page.mouse.move(from.x + 30, y + by);
  };
  await drag(from.y + 6, (day.height * 1.5) / 24);
  await expect(block).toContainText("10:30 AM to 11:30 AM");
  await page.keyboard.press("Escape");
  await expect(block).toContainText("9:00 AM to 10:00 AM");
  await page.mouse.up();
  await expect(row).toContainText(/9:00.AM to 10:00.AM/);
  await drag(from.y + 6, (day.height * 1.5) / 24);
  await page.mouse.up();
  await expect(row).toContainText(/10:30.AM to 11:30.AM/);
  // Its end, for another length.
  const now = (await block.boundingBox())!;
  await drag(now.y + now.height - 3, day.height / 48);
  await page.mouse.up();
  await expect(row).toContainText(/10:30.AM to 12:00.PM/);
  // A double click opens it, as Enter does.
  await block.dblclick();
  await expect(page.getByRole("dialog", { name: /Write/ })).toBeVisible();
});

test("a month is drawn as a grid whose days stand for the list's", async ({ page }) => {
  await open(page);
  await page.keyboard.press("Alt+Shift+Digit9");
  const main = page.getByRole("main");
  await main.getByRole("button", { name: "Month", exact: true }).click();
  await page.keyboard.press("Alt+Shift+PageDown");
  const cells = main.locator(".timeline .cell");
  await cells.nth(14).click();
  await expect(main.getByRole("row").nth(14)).toBeFocused();
  await cells.nth(14).dblclick();
  await expect(main.getByRole("button", { name: "Next day" })).toBeVisible();
});

test("a calendar's event opens on the first field that is the person's, whatever kind it is", async ({ page, context }) => {
  const day = new Date(Date.now() + 86_400_000).toISOString().slice(0, 10).replaceAll("-", "");
  await context.route("https://calendar.example/**", (route) =>
    route.fulfill({
      headers: { "access-control-allow-origin": "*" },
      contentType: "text/calendar",
      body: `BEGIN:VCALENDAR\r\nVERSION:2.0\r\nX-WR-CALNAME:Work\r\nBEGIN:VEVENT\r\nUID:a\r\nDTSTART:${day}T090000\r\nDTEND:${day}T093000\r\nRRULE:FREQ=DAILY\r\nSUMMARY:Standup\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n`,
    }),
  );
  await open(page);
  await page.getByRole("navigation", { name: "Places" }).getByRole("row", { name: /^Calendars/ }).focus();
  await page.keyboard.press("Shift+F10");
  await page.getByRole("menuitem", { name: "Add calendar", exact: true }).click();
  await page.getByRole("textbox", { name: "Address" }).fill("https://calendar.example/work.ics");
  await page.keyboard.press("Enter");
  // Followed, it is the place shown; Enter there shows the event on its day.
  const event = page.getByRole("main").getByRole("row", { name: /Standup/ }).first();
  await event.focus();
  await page.keyboard.press("Enter");
  await expect(page.getByRole("button", { name: "Next day" })).toBeVisible();
  await expect(event).toBeFocused();
  await page.keyboard.press("Enter");
  await page.getByRole("button", { name: "Every occurrence" }).click();
  const form = page.getByRole("dialog", { name: /Standup/ });
  await expect(form).toBeVisible();
  // Its name, start and length are the calendar's, so not here; the kind is a list of choices.
  await expect(form.getByRole("button", { name: /Kind/ })).toBeFocused();
});
