// An error while drawing: what a person at the keyboard with a screen reader meets, and what is
// kept. The error is thrown in a component named by `window.breaks`, as a fault of the page's own
// would be; the core and the store know nothing of it.

import { expect, test } from "./fixtures";
import type { Page } from "./fixtures";
import AxeBuilder from "@axe-core/playwright";

/** Opens the page with each of these components throwing as it is drawn while `breaks` names it. */
async function open(page: Page) {
  await page.route(/\/src\/(App|Day|TaskList|QuickAdd)\.tsx/, async (route) => {
    // Tried again where the server had just closed the connection it would have gone over.
    const response = await route.fetch({ maxRetries: 3 });
    const body = (await response.text()).replace(/export function (App|Day|TaskList|QuickAdd)\([^)]*\) \{/, (found, name) => {
      return `${found} if (window.breaks === "${name}") throw new Error("cannot be drawn");`;
    });
    await route.fulfill({ response, body });
  });
  await page.goto("/");
  await expect(page.getByRole("heading", { name: "Lumenna", level: 1 })).toBeVisible({ timeout: 30_000 });
}

const breaks = (page: Page, component?: string) =>
  page.evaluate((component) => ((window as unknown as { breaks?: string }).breaks = component), component);

async function add(page: Page, line: string) {
  await page.getByRole("button", { name: "New task" }).click();
  await page.getByRole("combobox", { name: "Task" }).fill(line);
  await page.keyboard.press("Enter");
  await expect(page.getByRole("dialog")).toBeHidden();
  // Focus lands on the new row a frame or more after the dialog goes; a key before then is no row's.
  await expect(page.getByRole("main").getByRole("row", { name: line })).toBeFocused();
}

const row = (page: Page, name: RegExp) => page.getByRole("main").getByRole("row", { name });
const title = (page: Page) => page.getByRole("complementary", { name: "Task details" }).getByRole("textbox", { name: "Title" });

/** The page says it stopped, with Start again in focus and nothing else to press. */
async function stopped(page: Page) {
  await expect(page.getByRole("alert")).toHaveText("Lumenna stopped responding");
  await expect(page.getByRole("button", { name: "Start again" })).toBeFocused();
  await expect(page.getByRole("button")).toHaveCount(1);
}

test("an error while drawing says so, and Start again brings back what was shown and typed", async ({ page }) => {
  await open(page);
  await add(page, "Water plants");
  await add(page, "Buy milk");
  await row(page, /^Buy milk/).click();
  await title(page).fill("Buy oat mil");
  await breaks(page, "TaskList");
  await page.keyboard.type("k");
  await stopped(page);
  const results = await new AxeBuilder({ page }).analyze();
  expect(results.violations.map((v) => `${v.id}: ${v.nodes.map((n) => n.target).join(", ")}`)).toEqual([]);
  // A key of the page's, with nothing drawn to see it by, changes nothing.
  await page.keyboard.press("Control+z");

  await breaks(page);
  await page.keyboard.press("Enter");
  await expect(row(page, /^Buy milk/)).toBeFocused();
  await expect(title(page)).toHaveValue("Buy oat milk");
  await expect(row(page, /^Water plants/)).toBeVisible();
  await expect(page.getByRole("alert")).toHaveCount(0);
  // The page's keys are its own again.
  await page.keyboard.press("Space");
  await expect(row(page, /^Buy milk/)).toHaveCount(0);
});

test("an error in a dialog leaves nothing hidden behind it, and Start again opens it as it was typed", async ({ page }) => {
  await open(page);
  await page.getByRole("button", { name: "New task" }).click();
  await expect(page.getByRole("combobox", { name: "Task" })).toBeFocused();
  await page.keyboard.type("Call Sa");
  // Its answer drawn first: one still on its way would break the dialog before the last letter.
  await expect(page.locator("#quick-add-readback")).toContainText("Call Sa");
  await breaks(page, "QuickAdd");
  await page.keyboard.type("m");
  await stopped(page);
  await breaks(page);
  await page.keyboard.press("Enter");
  await expect(page.getByRole("combobox", { name: "Task" })).toBeFocused();
  await expect(page.getByRole("combobox", { name: "Task" })).toHaveValue("Call Sam");
  await page.keyboard.press("Enter");
  await expect(row(page, /^Call Sam/)).toBeVisible();
});

test("an error that comes straight back is said again, and Start again then leaves the place that cannot be drawn", async ({ page }) => {
  await open(page);
  await add(page, "Buy milk");
  await row(page, /^Buy milk/).click();
  await title(page).fill("Buy oat milk");
  await breaks(page, "Day");
  await page.getByRole("navigation", { name: "Places" }).getByRole("row", { name: /^Today/ }).click();
  await stopped(page);
  // Which alert it is: a new one is said, the same one left standing is not.
  await page.getByRole("alert").evaluate((alert) => (alert.id = "first"));
  await page.keyboard.press("Enter");
  await expect(page.locator("#first")).toHaveCount(0);
  await stopped(page);
  await page.keyboard.press("Enter");
  await expect(row(page, /^Buy milk/)).toBeFocused();
  // Not saved, and not lost.
  await expect(title(page)).toHaveValue("Buy oat milk");
});

test("an error that stays is never tried again by itself, and Start again ends in a new page", async ({ page }) => {
  await open(page);
  await add(page, "Buy milk");
  await page.evaluate(() => ((window as unknown as { same: boolean }).same = true));
  await breaks(page, "TaskList");
  await page.getByRole("navigation", { name: "Places" }).getByRole("row", { name: /^Trash/ }).click();
  for (let press = 0; press < 3; press++) {
    await stopped(page);
    await page.getByRole("alert").evaluate((alert) => (alert.id = "left"));
    await page.waitForTimeout(1500);
    await expect(page.locator("#left")).toHaveCount(1);
    await page.keyboard.press("Enter");
    if (press < 2) await expect(page.locator("#left")).toHaveCount(0);
  }
  await expect(row(page, /^Buy milk/)).toBeVisible({ timeout: 30_000 });
  expect(await page.evaluate(() => (window as unknown as { same?: boolean }).same)).toBeUndefined();
});

test("an error in the page's own frame is said too, and Start again draws it afresh", async ({ page }) => {
  await open(page);
  await add(page, "Buy milk");
  await breaks(page, "App");
  await page.keyboard.press("Space");
  await stopped(page);
  await breaks(page);
  await page.keyboard.press("Enter");
  await expect(page.getByRole("navigation", { name: "Places" })).toBeVisible();
  await expect(page.getByRole("alert")).toHaveCount(0);
});
