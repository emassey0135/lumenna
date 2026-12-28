// What is typed and asked while the worker is busy: every answer here comes late, as a slow
// device's do, so an answer for earlier typing arrives after later typing.

import { announced, expect, record, slowWorker, test } from "./fixtures";
import type { Page } from "./fixtures";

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

test("a setting typed while answers are on their way keeps every letter", async ({ page }) => {
  await slowWorker(page, 200);
  await open(page);
  await page.getByRole("button", { name: "Settings" }).click();
  await page.getByRole("tab", { name: "Planning" }).click();
  const field = page.getByRole("dialog").getByRole("textbox").first();
  await field.fill("");
  await field.pressSequentially("12345678", { delay: 90 });
  await expect(field).toHaveValue("12345678");
  await page.waitForTimeout(700);
  await expect(field).toHaveValue("12345678");
});

test("a block's check box and lines change as they are pressed and typed, before the app answers", async ({ page }) => {
  await slowWorker(page, 600);
  await open(page);
  await page.getByRole("navigation", { name: "Places" }).getByRole("row", { name: /^Today/ }).click();
  await page.getByRole("button", { name: "New block" }).click();
  const form = page.getByRole("dialog", { name: "New Block" });
  const takes = form.getByRole("checkbox", { name: "Takes tasks" });
  await expect(takes).toBeChecked();
  await page.waitForTimeout(1500);
  await takes.focus();
  await page.keyboard.press("Space");
  await expect(takes).not.toBeChecked({ timeout: 300 });
  const shortest = form.getByRole("textbox", { name: /^Shortest length/ });
  await shortest.pressSequentially("45", { delay: 50 });
  await expect(shortest).toHaveValue("45", { timeout: 200 });
});

test("Enter in the filter says what the line as typed found, not what was found before", async ({ page }) => {
  await record(page);
  await slowWorker(page, 250);
  await open(page);
  await add(page, "Buy milk");
  await add(page, "Call Sam");
  const filter = page.getByRole("combobox", { name: "Filter" });
  await filter.fill("search: milk");
  await page.keyboard.press("Enter");
  await expect(page.getByRole("main").getByRole("row", { name: /^Buy milk/ })).toBeFocused();
  await expect.poll(async () => (await announced(page)).join(" ")).toContain("1 task");
  expect((await announced(page)).join(" ")).not.toContain("2 tasks");
});

test("an answer refused is said, and the same one again is said again", async ({ page }) => {
  await record(page);
  await open(page);
  await page.getByRole("navigation", { name: "Places" }).getByRole("row", { name: /^Today/ }).click();
  await page.getByRole("button", { name: "Go to day" }).click();
  const dialog = page.getByRole("dialog", { name: /day/i });
  await dialog.getByRole("textbox").first().fill("nonsense");
  const times = async () => (await announced(page)).filter((said) => said.includes("nonsense")).length;
  await page.keyboard.press("Enter");
  await expect.poll(times).toBe(1);
  await page.keyboard.press("Enter");
  await expect.poll(times).toBe(2);
  await expect(dialog).toBeVisible();
});

test("the page's title says the running timer from any place", async ({ page }) => {
  await open(page);
  await add(page, "Write report");
  await page.getByRole("navigation", { name: "Places" }).getByRole("row", { name: /^Today/ }).click();
  await page.getByRole("button", { name: "Day actions" }).click();
  await page.getByRole("menuitem", { name: "What should I work on?" }).click();
  await expect(page).toHaveTitle("Lumenna");
  await page.getByRole("option", { name: /^Write report/ }).click();
  await page.getByRole("dialog").getByRole("button", { name: "Start", exact: true }).click();
  await page.getByRole("navigation", { name: "Places" }).getByRole("row", { name: /^Tasks/ }).click();
  await expect(page).toHaveTitle(/^Write report, .* – Lumenna$/, { timeout: 15_000 });
});

test("what is typed on while a completion is asked for is kept, and nothing is offered for the line before it", async ({ page }) => {
  await slowWorker(page, 400);
  await open(page);
  await add(page, "Call Sam @calls");
  for (const field of ["filter", "quick add"]) {
    if (field === "quick add") await page.getByRole("button", { name: "New task" }).click();
    const line = page.getByRole("combobox", { name: field === "filter" ? "Filter" : "Task" });
    await line.focus();
    await line.pressSequentially("@ca");
    await page.waitForTimeout(700);
    await page.keyboard.press("ArrowDown");
    await line.pressSequentially(" & milk");
    await page.waitForTimeout(1500);
    await expect(page.getByRole("listbox")).toHaveCount(0);
    await expect(line).toHaveValue("@ca & milk");
  }
});

test("a key pressed on a row acts on that row, though another is moved to before the answer comes", async ({ page }) => {
  await slowWorker(page, 300);
  await open(page);
  await add(page, "Buy milk");
  await add(page, "Water the plants");
  const row = (name: RegExp) => page.getByRole("main").getByRole("row", { name });
  await row(/^Buy milk/).focus();
  await page.waitForTimeout(700);
  // At once, as fast hands do.
  await page.keyboard.press("Space");
  await row(/^Water the plants/).focus();
  await expect(row(/^Buy milk/)).toHaveCount(0);
  await page.waitForTimeout(700);
  await expect(row(/^Water the plants/)).toBeVisible();
});
