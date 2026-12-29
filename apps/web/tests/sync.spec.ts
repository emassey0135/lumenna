// Devices and sync. Those that pair for real — two browsers, two contexts and so two stores — go
// over Iroh's public relays, so they need the internet and run only when asked: LUMENNA_NETWORK=1
// npm test. What the page does as a pairing goes along is tested without one (`standIn`).

import { expect, test } from "./fixtures";
import type { Page } from "./fixtures";
import type { PairEvent, PairingView } from "../src/core";
import AxeBuilder from "@axe-core/playwright";

async function open(page: Page) {
  await page.goto("/");
  await expect(page.getByRole("heading", { name: "Lumenna", level: 1 })).toBeVisible({ timeout: 30_000 });
}

/** Settings' Devices page. */
async function devices(page: Page) {
  await page.getByRole("button", { name: "Settings" }).click();
  await page.getByRole("tab", { name: "Devices" }).click();
  return page.getByRole("tabpanel", { name: "Devices" });
}

test("the devices page says this browser is not paired, and refuses a code that is not one", async ({ page }) => {
  await open(page);
  const dialog = await devices(page);
  await expect(dialog.getByText(/^Not paired with any other device yet/)).toBeVisible();
  await expect(dialog.getByRole("button", { name: "Sync now" })).toBeDisabled();
  const results = await new AxeBuilder({ page }).analyze();
  expect(results.violations.map((v) => `${v.id}: ${v.nodes.map((n) => n.target).join(", ")}`)).toEqual([]);
  await dialog.getByRole("button", { name: "Pair a device" }).click();
  const pairing = dialog;
  await expect(pairing.getByRole("heading", { name: "Pair a device" })).toBeVisible();
  await expect(pairing.getByRole("textbox", { name: "Name for this browser" })).toBeFocused();
  await pairing.getByRole("textbox", { name: "Code from the other device" }).fill("not-a-code");
  await pairing.getByRole("button", { name: "Pair using this code" }).click();
  await expect(pairing.getByRole("alert")).toContainText("is not a pairing code");
  await pairing.getByRole("button", { name: "Cancel" }).click();
  await expect(dialog.getByRole("button", { name: "Sync now" })).toBeVisible();
});

test("an empty code field asks for the code, and never reads the clipboard", async ({ page, context, browserName }) => {
  // Reading it allowed, so a read would succeed and be seen: Chromium names the permission,
  // and WebKit asks no permission of a page.
  if (browserName === "chromium") await context.grantPermissions(["clipboard-read", "clipboard-write"]);
  await open(page);
  const pairing = await devices(page);
  await pairing.getByRole("button", { name: "Pair a device" }).click();
  const field = pairing.getByRole("textbox", { name: "Code from the other device" });
  await expect(field).toHaveAccessibleDescription("");
  await page.evaluate(() => navigator.clipboard.writeText("not-a-code"));
  await pairing.getByRole("button", { name: "Pair using this code" }).click();
  await expect(field).toHaveValue("");
  await expect(pairing.getByRole("alert")).toHaveText("Type or paste the code the other device shows.");
});

/** What the page is told of a pairing, whatever the network says: these fields over the app's own. */
type Told = Partial<PairingView>;

/**
 * Has the app's pairing say what the test tells it, since a real one needs a relay: the worker draws
 * each pairing with what was `told` over it, and what the page sends about one is kept, not sent
 * on. Everything else is the app's.
 */
async function standIn(page: Page) {
  await page.route(/\/src\/worker\.ts/, async (route) => {
    const response = await route.fetch({ maxRetries: 3 });
    const whole = await response.text();
    const body = whole
      .replace("send: async (event) =>", "send: async (event) => kept(event) ? turned(session().now()) :")
      .replace(/const devices = view\.devices && \{\s*\.\.\.view\.devices,/, "$& pairing: view.devices.pairing && { ...view.devices.pairing, ...told },");
    expect(body.match(/kept\(event\)|\.\.\.told/g), "the worker is written as the stand-in expects").toHaveLength(2);
    const shim = `
      let told = {};
      const events = [];
      const channel = new BroadcastChannel("pairing");
      const kept = (event) => {
        const pair = event.tag === "Devices" && event.value0.tag === "Pair" ? event.value0.value0 : undefined;
        if (pair && pair.tag !== "Open") channel.postMessage(events.push(pair) && events);
        return pair && ["Wait", "Find", "Join", "Answer", "Cancel"].includes(pair.tag);
      };
      channel.onmessage = ({ data }) => {
        told = data;
        void session().send({ tag: "Devices", value0: { tag: "Show" } });
      };
`;
    await route.fulfill({ response, body: body + shim });
  });
  await page.addInitScript(() => {
    const here = window as unknown as { sent: unknown[]; tell: (told: unknown) => void };
    const channel = new BroadcastChannel("pairing");
    here.sent = [];
    channel.onmessage = ({ data }) => (here.sent = data);
    here.tell = (told) => channel.postMessage(told);
  });
  return {
    tell: (told: Told) => page.evaluate((told) => (window as unknown as { tell: (told: unknown) => void }).tell(told), told),
    sent: () => page.evaluate(() => (window as unknown as { sent: PairEvent[] }).sent),
  };
}

const waitingWithCode: Told = { running: true, waiting: true, mine: "bcdf-ghjk", words: null, matching: null, status: "Waiting." };
const asked = (number: number, ...words: string[]): Told => ({ ...waitingWithCode, waiting: false, number, words, matching: `Compare them: ${words.join(", ")}.` });
const question = (page: Page) => page.getByRole("alertdialog", { name: "Do these words match?" });

test("an answer about the words names the question it was shown with, each question asked anew", async ({ page }) => {
  const { tell, sent } = await standIn(page);
  await open(page);
  await (await devices(page)).getByRole("button", { name: "Pair a device" }).click();
  await tell(asked(4, "aardvark", "bison", "cobra"));
  await expect(question(page)).toContainText("aardvark, bison, cobra");
  await question(page).getByRole("button", { name: "No, they differ" }).click();
  await expect.poll(sent).toEqual([{ tag: "Answer", number: 4, matched: false }]);

  // The same words again are another question, with Cancel in focus again.
  await question(page).getByRole("button", { name: "Yes, they match" }).focus();
  await tell(asked(5, "aardvark", "bison", "cobra"));
  await expect(question(page).getByRole("button", { name: "Cancel" })).toBeFocused();
  await question(page).getByRole("button", { name: "Yes, they match" }).click();
  await expect.poll(sent).toContainEqual({ tag: "Answer", number: 5, matched: true });
});

test("a question the other device takes back closes, and answers nothing", async ({ page }) => {
  const { tell, sent } = await standIn(page);
  await open(page);
  const pairing = await devices(page);
  await pairing.getByRole("button", { name: "Pair a device" }).click();
  await tell(asked(1, "aardvark", "bison", "cobra"));
  await expect(question(page)).toBeVisible();
  await tell({ ...waitingWithCode, number: 1, status: "The other device said the words differ. Still waiting." });
  await expect(question(page)).toBeHidden();
  await expect(pairing.getByText("The other device said the words differ. Still waiting.")).toBeVisible();
  await expect(pairing.getByRole("textbox", { name: "Code from the other device" })).toBeEnabled();
  expect(await sent()).toEqual([]);
});

test("another page of Settings gives up a pairing under way, and leaves one not begun as it was typed", async ({ page }) => {
  const { tell, sent } = await standIn(page);
  await open(page);
  const pairing = await devices(page);
  await pairing.getByRole("button", { name: "Pair a device" }).click();
  const code = pairing.getByRole("textbox", { name: "Code from the other device" });
  await code.fill("bcdf");
  await page.getByRole("tab", { name: "About" }).click();
  await page.getByRole("tab", { name: "Devices" }).click();
  await expect(code).toHaveValue("bcdf");
  const given = async () => (await sent()).filter((event) => event.tag === "Cancel").length;
  expect(await given()).toBe(0);

  await tell(waitingWithCode);
  await expect(pairing.getByRole("textbox", { name: "This device's code" })).toBeVisible();
  await page.getByRole("tab", { name: "About" }).click();
  await expect.poll(given).toBe(1);
});

test("a code entered while waiting gives up the wait, then tries the code", async ({ page }) => {
  test.skip(!process.env.LUMENNA_NETWORK, "needs the internet: LUMENNA_NETWORK=1");
  test.setTimeout(120_000);
  await open(page);
  const pairing = await devices(page);
  await pairing.getByRole("button", { name: "Pair a device" }).click();
  await pairing.getByRole("button", { name: "Wait with a code" }).click();
  await expect(pairing.getByRole("textbox", { name: "This device's code" })).toBeVisible({ timeout: 60_000 });
  // One pairing runs at a time; the code field stays open while waiting all the same.
  await pairing.getByRole("textbox", { name: "Code from the other device" }).fill("not-a-code");
  await pairing.getByRole("button", { name: "Pair using this code" }).click();
  await expect(pairing.getByRole("alert")).toContainText("is not a pairing code", { timeout: 30_000 });
  await expect(pairing.getByRole("button", { name: "Wait with a code" })).toBeEnabled();
});

test("two browsers pair by code over a relay, and a task added in one arrives in the other", async ({ browser }) => {
  test.skip(!process.env.LUMENNA_NETWORK, "needs the internet: LUMENNA_NETWORK=1");
  test.setTimeout(240_000);
  const a = await (await browser.newContext()).newPage();
  const b = await (await browser.newContext()).newPage();
  await open(a);
  await open(b);

  const start = async (page: Page, name: string) => {
    await (await devices(page)).getByRole("button", { name: "Pair a device" }).click();
    await page.getByRole("textbox", { name: "Name for this browser" }).fill(name);
  };

  await start(a, "Browser A");
  await a.getByRole("button", { name: "Wait with a code" }).click();
  const code = a.getByRole("textbox", { name: "This device's code" });
  await expect(code).toBeVisible({ timeout: 60_000 });
  await expect(code).toBeFocused();

  await start(b, "Browser B");
  await b.getByRole("textbox", { name: "Code from the other device" }).fill(await code.inputValue());
  await b.getByRole("button", { name: "Pair using this code" }).click();

  // Both show the same three words, and only a yes on both pairs them.
  const words = (page: Page) => page.getByRole("alertdialog", { name: "Do these words match?" });
  await expect(words(a)).toBeVisible({ timeout: 120_000 });
  await expect(words(b)).toBeVisible({ timeout: 120_000 });
  const said = async (page: Page) => (await words(page).locator("p").textContent()) ?? "";
  expect(await said(a)).toEqual(await said(b));
  await words(a).getByRole("button", { name: "Yes, they match" }).click();
  await words(b).getByRole("button", { name: "Yes, they match" }).click();

  await expect(a.getByRole("option", { name: /^Browser B/ })).toBeVisible({ timeout: 120_000 });
  await expect(b.getByRole("option", { name: /^Browser A/ })).toBeVisible({ timeout: 120_000 });
  await a.getByRole("button", { name: "Close" }).click();
  await b.getByRole("button", { name: "Close" }).click();

  // Syncing runs while each page is open: a task added in one arrives in the other.
  await b.getByRole("button", { name: "New task" }).click();
  await b.getByRole("combobox", { name: "Task" }).fill("Sent from the other browser");
  await b.getByRole("button", { name: "Add", exact: true }).click();
  await expect(a.getByRole("main").getByRole("row", { name: /^Sent from the other browser/ })).toBeVisible({
    timeout: 120_000,
  });
});

test("a browser and lum pair by code, and lum's sync brings its task to the browser", async ({ page }) => {
  const lum = process.env.LUMENNA_LUM;
  test.skip(!lum, "needs the internet and lum: LUMENNA_LUM=<path to lum>");
  test.setTimeout(240_000);
  const { spawn, execFileSync } = await import("node:child_process");
  const { mkdtempSync } = await import("node:fs");
  const { tmpdir } = await import("node:os");
  const { join } = await import("node:path");
  const home = mkdtempSync(join(tmpdir(), "lumenna-web-"));
  const env = { ...process.env, LUMENNA_PROFILE: join(home, "profile"), LUMENNA_BACKUP_DIR: join(home, "backups") };

  await open(page);
  await (await devices(page)).getByRole("button", { name: "Pair a device" }).click();
  await page.getByRole("button", { name: "Wait with a code" }).click();
  const code = page.getByRole("textbox", { name: "This device's code" });
  await expect(code).toBeVisible({ timeout: 60_000 });

  const pairing = spawn(lum!, ["pair", await code.inputValue()], { env });
  let heard = "";
  pairing.stderr.on("data", (chunk: Buffer) => (heard += chunk.toString()));
  const exited = new Promise<number | null>((resolve) => pairing.on("exit", resolve));

  const words = page.getByRole("alertdialog", { name: "Do these words match?" });
  await expect(words).toBeVisible({ timeout: 120_000 });
  await expect.poll(() => heard, { timeout: 60_000 }).toContain("Type yes or no");
  const theirs = /in the same order: (.*?)\./.exec(heard)?.[1];
  expect(await words.locator("p").textContent()).toContain(theirs);
  pairing.stdin.write("yes\n");
  await words.getByRole("button", { name: "Yes, they match" }).click();
  expect(await exited).toBe(0);
  const list = page.getByRole("tabpanel", { name: "Devices" });
  await expect(list.getByRole("option").nth(1)).toBeVisible({ timeout: 60_000 });
  await expect(list.getByText(/^Sync is running, with 1 other device/)).toBeVisible({ timeout: 60_000 });
  await page.getByRole("button", { name: "Close" }).click();

  // lum dials the browser, which answers while its page is open. A browser's endpoint is
  // reached through the relay it registered with, which can take a moment after it opens: a
  // round that misses it is tried again, as a daemon's loop would.
  execFileSync(lum!, ["task", "add", "Sent from lum"], { env });
  let report = "";
  for (let attempt = 0; attempt < 4 && !report.includes("Synced with 1 of 1"); attempt++) {
    report = execFileSync(lum!, ["sync"], { env, timeout: 120_000 }).toString();
  }
  expect(report).toContain("Synced with 1 of 1");
  await expect(page.getByRole("main").getByRole("row", { name: /^Sent from lum/ })).toBeVisible({ timeout: 60_000 });
});
