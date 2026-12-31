// The web client as a screen reader user drives it, read back through the browser's
// accessibility tree — Playwright's role queries — as the Windows UI tests read UI Automation.

import { expect, test } from "./fixtures";
import type { Page } from "./fixtures";
import AxeBuilder from "@axe-core/playwright";

async function open(page: Page) {
  await page.goto("/");
  await expect(page.getByRole("heading", { name: "Lumenna", level: 1 })).toBeVisible({ timeout: 30_000 });
}

async function add(page: Page, line: string) {
  await page.getByRole("button", { name: "New task" }).click();
  const field = page.getByRole("combobox", { name: "Task" });
  await expect(field).toBeFocused();
  await field.fill(line);
  await page.getByRole("button", { name: "Add" }).click();
  await expect(page.getByRole("dialog")).toBeHidden();
}

test("the store opens in the browser and the places are a tree", async ({ page }) => {
  await open(page);
  const places = page.getByRole("navigation", { name: "Places" });
  await expect(places.getByRole("row", { name: /^Tasks/ })).toBeVisible();
  await expect(places.getByRole("row", { name: /^Inbox/ })).toBeVisible();
});

test("a second tab says the store is open in the first, and opens it once the first is closed", async ({ context }) => {
  const first = await context.newPage();
  await open(first);
  const second = await context.newPage();
  await second.goto("/");
  await expect(second.getByRole("alert")).toHaveText("Lumenna is open in another tab. Close it there to use it here.", {
    timeout: 30_000,
  });
  await first.close();
  await expect(second.getByRole("navigation", { name: "Places" }).getByRole("row", { name: /^Tasks/ })).toBeVisible({ timeout: 30_000 });
  await expect(second.getByRole("alert")).toHaveCount(0);
});

test("the accounts page says what this browser signs in with, and hides a token as it is typed", async ({ page }) => {
  await open(page);
  await page.getByRole("button", { name: "Settings" }).click();
  await page.getByRole("tab", { name: "Accounts" }).click();
  await expect(page.getByRole("tabpanel")).toContainText("This device signs in with nothing.");
  await page.getByRole("button", { name: "Import from Todoist" }).click();
  const asked = page.getByRole("dialog", { name: "Import from Todoist" });
  const token = asked.getByLabel("API token");
  await expect(token).toBeFocused();
  await expect(token).toHaveAttribute("type", "password");
  await expect(token).toHaveAccessibleDescription(/Integrations/);
  await page.keyboard.press("Escape");
  await expect(asked).toBeHidden();
  await expect(page.getByRole("tab", { name: "Accounts" })).toBeVisible();
});

test("the key a browser's accounts are sealed with is kept wrapped, and the same after a reload", async ({ page }) => {
  await open(page);
  const kept = () =>
    page.evaluate(async () => {
      const done = <T>(asked: IDBRequest<T>) =>
        new Promise<T>((answer, failed) => {
          asked.onsuccess = () => answer(asked.result);
          asked.onerror = () => failed(asked.error);
        });
      const db = await done(indexedDB.open("lumenna-accounts"));
      const held = await done(db.transaction("keys").objectStore("keys").get("wrapped"));
      db.close();
      const key = await crypto.subtle.decrypt({ name: "AES-GCM", iv: held.nonce }, held.wrapper, held.key);
      // Its bytes are not said by a failure: a digest tells two apart as well.
      const digest = new Uint8Array(await crypto.subtle.digest("SHA-256", key)).join();
      return { extractable: held.wrapper.extractable, bytes: key.byteLength, digest };
    });
  const first = await kept();
  expect(first).toMatchObject({ extractable: false, bytes: 32 });
  await page.reload();
  await expect(page.getByRole("heading", { name: "Lumenna", level: 1 })).toBeVisible({ timeout: 30_000 });
  expect(await kept()).toEqual(first);
});

test("two tabs that make the key at once have one", async ({ page }) => {
  await page.goto("/");
  const made = await page.evaluate(async () => {
    const source = "/src/accountsKey.ts";
    const { accountsKey } = (await import(source)) as { accountsKey: () => Promise<Uint8Array> };
    await new Promise((done, failed) => {
      const clearing = indexedDB.open("lumenna-accounts", 1);
      clearing.onupgradeneeded = () => clearing.result.createObjectStore("keys");
      clearing.onerror = failed;
      clearing.onsuccess = () => {
        const all = clearing.result.transaction("keys", "readwrite");
        all.objectStore("keys").clear();
        all.oncomplete = () => done(clearing.result.close());
      };
    });
    const keys = await Promise.all(Array.from({ length: 6 }, () => accountsKey()));
    return new Set(keys.map((key) => key.join())).size;
  });
  expect(made).toBe(1);
});

test("a link into Lumenna, or what another app shares, opens quick add on it for the person to add", async ({ page }) => {
  const field = page.getByRole("combobox", { name: "Task" });
  const link = (text: string) => `/?launch=${encodeURIComponent(text)}`;
  for (const [address, line] of [
    [link("web+lumenna://open/new-task?text=Call%20mum"), "Call mum"],
    // Any page can open this address: nothing is added that the person did not add.
    [link("web+lumenna://add?text=Buy%20milk"), "Buy milk"],
    ["/?shared-title=A+page&shared-text=https%3A%2F%2Fexample.com%2Fa", "A page https://example.com/a"],
  ]) {
    await page.goto(address);
    await expect(field).toHaveValue(line, { timeout: 30_000 });
    await expect(page).toHaveURL((url) => url.search === "");
  }
});

test("a calendar file the installed app is opened with is read back, and added once the person says so", async ({ page }) => {
  await page.addInitScript(() => {
    const invite =
      "BEGIN:VCALENDAR\r\nBEGIN:VEVENT\r\nUID:a@b\r\nSUMMARY:Review\r\nDTSTART:20990108T150000\r\nDURATION:PT1H\r\nEND:VEVENT\r\nEND:VCALENDAR";
    let given = false;
    Object.defineProperty(window, "launchQueue", {
      value: {
        setConsumer(consumer: (launched: unknown) => void) {
          if (given) return;
          given = true;
          consumer({ files: [{ getFile: async () => new File([invite], "invite.ics") }] });
        },
      },
    });
  });
  await page.goto("/");
  const asked = page.getByRole("alertdialog", { name: "Add Review?" });
  await expect(asked).toContainText("8 January 2099", { timeout: 30_000 });
  await asked.getByRole("button", { name: "Add block" }).click();
  await expect(page.getByRole("main").getByRole("heading", { level: 2 })).toContainText("January 8, 2099");
  await expect(page.getByRole("main")).toContainText("Review");
});

test("a launch shortcut in the address does what it says once, and leaves the address", async ({ page }) => {
  await page.goto("/?launch=new-task");
  const field = page.getByRole("combobox", { name: "Task" });
  await expect(field).toBeFocused({ timeout: 30_000 });
  await expect(page).toHaveURL((url) => !url.searchParams.has("launch"));
  await page.keyboard.press("Escape");
  await expect(page.getByRole("dialog")).toBeHidden();

  await page.goto("/?launch=today");
  await expect(page.getByRole("main").getByRole("heading", { level: 2 })).toHaveText("Today", { timeout: 30_000 });
  await expect(page).toHaveURL((url) => !url.searchParams.has("launch"));
  // Reloaded, the address no longer asks for anything: quick add stays closed.
  await page.reload();
  await expect(page.getByRole("heading", { name: "Lumenna", level: 1 })).toBeVisible({ timeout: 30_000 });
  await expect(page.getByRole("dialog")).toBeHidden();
});

test("quick add reads back what it will add, and adds it", async ({ page }) => {
  await open(page);
  await page.getByRole("button", { name: "New task" }).click();
  await page.getByRole("combobox", { name: "Task" }).fill("Call Sam tomorrow p1");
  await expect(page.getByRole("status").or(page.locator("output"))).toContainText("Call Sam");
  await expect(page.locator("output")).toContainText("priority 1");
  await page.getByRole("button", { name: "Add" }).click();
  await expect(page.getByRole("main").getByRole("row", { name: /^Call Sam/ })).toBeVisible();
});

test("what the app says is shown on the status line, for someone who reads it", async ({ page }) => {
  await open(page);
  await add(page, "Buy milk");
  const tasks = page.getByRole("main");
  await tasks.getByRole("row", { name: /^Buy milk/ }).focus();
  await page.keyboard.press("Space");
  await expect(page.getByRole("contentinfo")).toContainText("Buy milk");
  const audit = await new AxeBuilder({ page }).analyze();
  expect(audit.violations).toEqual([]);
});

test("history lists a task done today, said as when it was done, beside the trash", async ({ page }) => {
  await open(page);
  await add(page, "Buy milk");
  await page.getByRole("main").getByRole("row", { name: /^Buy milk/ }).focus();
  await page.keyboard.press("Space");
  await page.getByRole("navigation", { name: "Places" }).getByRole("row", { name: /^History, 1 task done/ }).click();
  await expect(page.getByRole("main", { name: "History" })).toBeVisible();
  await expect(page.getByRole("main").getByRole("row", { name: /^Buy milk, completed today/ })).toBeVisible();
  const audit = await new AxeBuilder({ page }).analyze();
  expect(audit.violations).toEqual([]);
});

test("the time report is a place after history, saying when nothing was logged", async ({ page }) => {
  await open(page);
  await page.getByRole("navigation", { name: "Places" }).getByRole("row", { name: /^Time report/ }).click();
  await expect(page.getByRole("main", { name: "Time report" })).toBeVisible();
  await expect(page.getByRole("main")).toContainText("Nothing logged in the last 4 weeks.");
  const audit = await new AxeBuilder({ page }).analyze();
  expect(audit.violations).toEqual([]);
});

test("a task due at a time says it in the browser's clock, then its priority", async ({ page }) => {
  await open(page);
  await add(page, "Call the bank tomorrow at 3pm p1");
  // The browser's locale words the time; Playwright's default is en-US, and Intl may put a
  // narrow no-break space before PM.
  await expect(page.getByRole("main").getByRole("row", { name: /^Call the bank, due tomorrow at 3:00\sPM, priority 1/ }))
    .toBeVisible();
});

test("space checks a task off and focus moves to the one that took its place", async ({ page }) => {
  await open(page);
  await add(page, "Buy milk");
  await add(page, "Call Sam");
  const tasks = page.getByRole("main");
  await tasks.getByRole("row", { name: /^Buy milk/ }).focus();
  await page.keyboard.press("Space");
  await expect(tasks.getByRole("row", { name: /^Buy milk/ })).toHaveCount(0);
  await expect(tasks.getByRole("row", { name: /^Call Sam/ })).toBeFocused();
});

test("completion offers what fits at the cursor, and puts it in that span", async ({ page }) => {
  await open(page);
  await page.getByRole("button", { name: "New task" }).click();
  const field = page.getByRole("combobox", { name: "Task" });
  await field.fill("Call #Inb tomorrow");
  // The cursor after "#Inb", mid-line.
  await field.evaluate((input: HTMLInputElement) => input.setSelectionRange(9, 9));
  await field.press("ArrowRight");
  await field.press("ArrowLeft");
  await field.press("ArrowDown");
  const option = page.getByRole("option", { name: "Inbox, project" });
  await expect(option).toBeVisible();
  await page.keyboard.press("Enter");
  await expect(field).toHaveValue("Call #Inbox tomorrow");
});

test("the details save only what changed", async ({ page }) => {
  await open(page);
  await add(page, "Write report");
  await page.getByRole("main").getByRole("row", { name: /^Write report/ }).click();
  const details = page.getByRole("complementary", { name: "Task details" });
  const title = details.getByRole("textbox", { name: "Title" });
  await details.getByRole("button", { name: /Priority/ }).click();
  await expect(page.getByRole("option")).toHaveText(["Priority 1, highest", "Priority 2", "Priority 3", "Priority 4, none"]);
  await page.keyboard.press("Escape");
  await title.fill("Write the report");
  await details.getByRole("button", { name: "Save", exact: true }).click();
  await expect(page.getByRole("main").getByRole("row", { name: /^Write the report/ })).toBeVisible();
});

test("a list's buttons are the core's own actions for it, and the banner keeps only Settings and the keys", async ({ page }) => {
  await open(page);
  await expect(page.getByRole("banner").getByRole("button")).toHaveText(["Settings", "Keyboard shortcuts"]);
  const main = page.getByRole("main");
  const buttons = main.getByRole("button");
  const names = ["New task", "Filter tasks", "Undo", "Redo", "Actions"];
  await expect(buttons).toHaveCount(names.length);
  for (const [at, name] of names.entries()) await expect(buttons.nth(at)).toHaveAccessibleName(name);
  // The filter is the page's own to run: its field takes focus.
  await main.getByRole("button", { name: "Filter tasks" }).click();
  await expect(main.getByRole("combobox", { name: "Filter" })).toBeFocused();
  // Undo is sent to the app, which takes back what was added.
  await add(page, "Buy milk");
  await expect(main.getByRole("row", { name: /^Buy milk/ })).toBeVisible();
  await main.getByRole("button", { name: "Undo" }).click();
  await expect(main.getByRole("row", { name: /^Buy milk/ })).toHaveCount(0);
  await main.getByRole("button", { name: "Redo" }).click();
  await expect(main.getByRole("row", { name: /^Buy milk/ })).toBeVisible();
});

test("nothing on the page breaks axe's accessibility rules", async ({ page }) => {
  await open(page);
  await add(page, "Buy milk");
  await page.getByRole("main").getByRole("row", { name: /^Buy milk/ }).click();
  const results = await new AxeBuilder({ page }).analyze();
  expect(results.violations.map((v) => `${v.id}: ${v.nodes.map((n) => n.target).join(", ")}`)).toEqual([]);
});

test("a row's check box marks it done at a click, and is no part of what a screen reader hears", async ({ page }) => {
  await open(page);
  await add(page, "Buy milk");
  await add(page, "Call Sam");
  const tasks = page.getByRole("main");
  const row = tasks.getByRole("row", { name: /^Buy milk/ });
  // Hidden from assistive technology: the row's name is its line alone, and no control is added.
  await expect(row).toHaveAccessibleName(/^Buy milk/);
  await expect(row.getByRole("checkbox")).toHaveCount(0);
  await expect(row.getByRole("button")).toHaveCount(0);
  await row.locator(".done-box").click();
  await expect(tasks.getByRole("row", { name: /^Buy milk/ })).toHaveCount(0);
  // As after Space: the task now in its place is the one in hand, not the one marked done.
  await expect(tasks.getByRole("row", { name: /^Call Sam/ })).toBeFocused();
});

test("Escape from Go to day leaves focus where it goes next: a later save stays in the details", async ({ page }) => {
  await open(page);
  await add(page, "Buy milk");
  await page.getByRole("main").getByRole("row", { name: /^Buy milk/ }).focus();
  await page.keyboard.press("Alt+Shift+KeyG");
  await expect(page.getByRole("dialog", { name: /day/i })).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(page.getByRole("dialog")).toBeHidden();
  const title = page.getByRole("complementary", { name: "Task details" }).getByRole("textbox", { name: "Title" });
  await title.fill("Buy oat milk");
  await page.keyboard.press("Enter");
  await expect(page.getByRole("main").getByRole("row", { name: /^Buy oat milk/ })).toBeVisible();
  await page.waitForTimeout(500);
  await expect(title).toBeFocused();
});

test("a core that stops says so, with a button that starts it again", async ({ page }) => {
  // The module trapping in the middle of a task: the call never returns, and only the worker
  // hears of it.
  await page.route(/\/src\/worker\.ts/, async (route) => {
    const response = await route.fetch({ maxRetries: 3 });
    const shim =
      `self.addEventListener("message",(event)=>{if(JSON.stringify(event.data??null).includes("trap")){` +
      `event.stopImmediatePropagation();void Promise.reject(new WebAssembly.RuntimeError("unreachable"));}});\n`;
    await route.fulfill({ response, body: shim + (await response.text()) });
  });
  await open(page);
  await add(page, "Buy milk");
  await page.getByRole("combobox", { name: "Filter" }).fill("trap");
  await expect(page.getByRole("alert")).toHaveText("Lumenna stopped responding");
  const again = page.getByRole("button", { name: "Start again" });
  await expect(again).toBeFocused();
  await again.click();
  await expect(page.getByRole("main").getByRole("row", { name: /^Buy milk/ })).toBeVisible({ timeout: 30_000 });
});

test("the row in hand is not said to be selected again each time the screen is drawn", async ({ page }) => {
  await open(page);
  await page.getByRole("navigation", { name: "Places" }).getByRole("row", { name: /^Blocks/ }).click();
  await page.getByRole("button", { name: "New block" }).click();
  const form = page.getByRole("dialog", { name: "New Block" });
  await form.getByRole("textbox", { name: "Name", exact: true }).fill("Deep work");
  await form.getByRole("textbox", { name: "Starts at" }).fill("9am");
  await form.getByRole("button", { name: "Add", exact: true }).click();
  await expect(form).toBeHidden();
  const row = page.getByRole("treegrid", { name: "Blocks" }).getByRole("row", { name: /^Deep work/ });
  await row.focus();
  // Each change, and each look at what the row offers, draws the screen again.
  for (let i = 0; i < 3; i++) {
    await page.keyboard.press("Shift+F10");
    await page.keyboard.press("Escape");
  }
  await page.waitForTimeout(1000);
  const said = (await page.locator("[data-live-announcer]").textContent()) ?? "";
  expect(said.split("selected").length - 1).toBeLessThanOrEqual(1);
});

test("a sidebar heading folds with Left and opens with Right, through the app", async ({ page }) => {
  await open(page);
  const places = page.getByRole("navigation", { name: "Places" });
  const projects = places.getByRole("row", { name: /^Projects/ });
  await projects.focus();
  await page.keyboard.press("ArrowLeft");
  await expect(places.getByRole("row", { name: /^Inbox/ })).toHaveCount(0);
  await expect(projects).toHaveAttribute("aria-expanded", "false");
  await expect(page.locator('[aria-live="polite"]')).toContainText("Collapsed");
  await page.keyboard.press("ArrowRight");
  await expect(places.getByRole("row", { name: /^Inbox/ })).toBeVisible();
});

test("Weeks and months moves by the day's keys, and Enter goes down from a year to a day", async ({ page }) => {
  await open(page);
  await page.keyboard.press("Alt+Shift+Digit9");
  const main = page.getByRole("main");
  await expect(main.getByRole("row", { name: /^Today/ })).toBeFocused();
  await main.getByRole("button", { name: "Year", exact: true }).click();
  const year = new Date().getFullYear();
  await expect(main).toContainText(`${year}, nothing planned`);
  await expect(main.getByRole("button", { name: "Previous year" })).toBeVisible();
  await main.getByRole("row", { name: /^January/ }).click();
  // Two on, whose first day is never near enough to be "tomorrow".
  await page.keyboard.press("Alt+Shift+PageDown");
  await expect(main).toContainText(`${year + 1}, nothing planned`);
  await page.keyboard.press("Alt+Shift+PageDown");
  await expect(main).toContainText(`${year + 2}, nothing planned`);
  const january = main.getByRole("row", { name: /^January/ });
  await expect(january).toBeFocused();
  await page.keyboard.press("Enter");
  await expect(main).toContainText(`January ${year + 2}, nothing planned`);
  await expect(main.getByRole("row", { name: /January 1,/ }).first()).toBeFocused();
  await page.keyboard.press("Enter");
  await expect(main).toContainText("January 1,");
  await expect(main.getByRole("button", { name: "Next day" })).toBeVisible();
});

test("a task on two days of Upcoming is two rows, each its own to put in hand and act on", async ({ page }) => {
  const complaints: string[] = [];
  page.on("console", (message) => ["error", "warning"].includes(message.type()) && complaints.push(message.text()));
  page.on("pageerror", (error) => complaints.push(error.message));
  await open(page);
  await add(page, "Essay in 3 days");
  await add(page, "Email in 3 days");
  const main = page.getByRole("main");
  await main.getByRole("row", { name: /^Essay/ }).click();
  const starts = page.getByRole("complementary", { name: "Task details" }).getByRole("textbox", { name: "Starts" });
  await starts.fill("tomorrow");
  await page.keyboard.press("Enter");
  await page.waitForTimeout(500);
  await page.getByRole("navigation", { name: "Places" }).getByRole("row", { name: /^Upcoming/ }).click();
  const essays = main.getByRole("row", { name: /^Essay/ });
  await expect(essays).toHaveCount(2);
  const second = essays.nth(1);
  await second.click();
  await expect(second).toBeFocused();
  await expect(second).toHaveAttribute("aria-selected", "true");
  await expect(essays.first()).toHaveAttribute("aria-selected", "false");
  // Its own menu, and a change made from it lands on it, not on the task's earlier row.
  await page.keyboard.press("Shift+F10");
  await page.getByRole("menuitem", { name: /^Energy/ }).click();
  const asked = page.getByRole("alertdialog", { name: "How much energy does Essay take?" });
  await asked.getByRole("button", { name: "High" }).click();
  await expect(asked).toBeHidden();
  await expect(second).toBeFocused();
  // Done from its later row, it leaves both days, and focus is on the row the app has in hand.
  await page.keyboard.press("Space");
  await expect(essays).toHaveCount(0);
  const inHand = main.locator('[role="row"][aria-selected="true"]');
  await expect(inHand).toHaveCount(1);
  await expect(inHand).toBeFocused();
  expect(complaints).toEqual([]);
});

for (const [name, key] of [["Trash", "Digit4"], ["History", "Digit5"], ["Time report", "Digit7"]] as const) {
  test(`Filter tasks from ${name} opens Tasks with its filter in focus, once`, async ({ page }) => {
    await open(page);
    await add(page, "Buy milk");
    await page.keyboard.press(`Alt+Shift+${key}`);
    const heading = page.getByRole("main").getByRole("heading", { level: 2 });
    await expect(heading).toHaveText(name);
    await page.keyboard.press("Alt+Shift+KeyF");
    await expect(heading).toHaveText("Tasks");
    const filter = page.getByRole("combobox", { name: "Filter" });
    await expect(filter).toBeFocused();
    // Asked once: a visit after another place opens on its row, not in the filter.
    await page.getByRole("navigation", { name: "Places" }).getByRole("row", { name: /^Today/ }).click();
    await expect(heading).not.toHaveText("Tasks");
    await page.keyboard.press("Alt+Shift+Digit2");
    await expect(page.getByRole("main").getByRole("row", { name: /^Buy milk/ })).toBeFocused();
    await page.waitForTimeout(500);
    await expect(filter).not.toBeFocused();
  });
}

test("a tab waiting for the store leaves the icon's count to the tab that has it", async ({ page, context }) => {
  await context.addInitScript(() => {
    const counted: string[] = [];
    (window as unknown as { counted: string[] }).counted = counted;
    Object.defineProperty(navigator, "setAppBadge", { value: async (count: number) => void counted.push(`set ${count}`) });
    Object.defineProperty(navigator, "clearAppBadge", { value: async () => void counted.push("clear") });
  });
  const counted = (tab: typeof page) => tab.evaluate(() => (window as unknown as { counted: string[] }).counted);
  await open(page);
  await expect.poll(() => counted(page)).toContain("clear");
  const waiting = await context.newPage();
  await waiting.goto("/");
  await expect(waiting.getByText(/another tab/i)).toBeVisible({ timeout: 30_000 });
  expect(await counted(waiting)).toEqual([]);
});
