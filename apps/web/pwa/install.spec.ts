// The web client installed: it opens with no network, its store and all, and says what it is.

import { expect, test } from "@playwright/test";
import type { Page } from "@playwright/test";
import { execFileSync } from "node:child_process";
import { mkdtempSync, readFileSync, rmSync } from "node:fs";
import { createServer } from "node:http";
import type { AddressInfo } from "node:net";
import { tmpdir } from "node:os";
import { extname, join, normalize } from "node:path";

const KINDS: Record<string, string> = {
  ".html": "text/html",
  ".js": "text/javascript",
  ".css": "text/css",
  ".json": "application/json",
  ".svg": "image/svg+xml",
  ".png": "image/png",
  ".wasm": "application/wasm",
  ".webmanifest": "application/manifest+json",
};

/** A host serving the build in `folder`, which a new build can be put in place of. It asks the
 * browser to keep nothing, so what opens with no network is what the service worker kept. */
async function host(folder: string) {
  const serving = { folder, url: "", close: () => {} };
  const server = createServer((request, response) => {
    const path = normalize(new URL(request.url ?? "/", "http://host").pathname);
    try {
      const body = readFileSync(join(serving.folder, path === "/" ? "index.html" : path));
      response.writeHead(200, { "Content-Type": KINDS[extname(path)] ?? "text/html", "Cache-Control": "no-store" });
      response.end(body);
    } catch {
      response.writeHead(404).end();
    }
  });
  await new Promise<void>((listening) => server.listen(0, "localhost", listening));
  serving.url = `http://localhost:${(server.address() as AddressInfo).port}/`;
  serving.close = () => {
    server.closeAllConnections();
    server.close();
  };
  return serving;
}

const opened = (page: Page) => expect(page.getByRole("heading", { name: "Lumenna", level: 1 })).toBeVisible({ timeout: 30_000 });

/** Once the service worker of the page's own build is the one in charge. */
const kept = (page: Page) =>
  page.evaluate(async () => {
    const registration = await navigator.serviceWorker.ready;
    while (registration.installing || registration.waiting || registration.active?.state !== "activated") {
      await new Promise((look) => setTimeout(look, 50));
    }
  });

test("the app opens with no network once it has been opened, its tasks with it", async ({ page, context }) => {
  await page.goto("/");
  await expect(page.getByRole("heading", { name: "Lumenna", level: 1 })).toBeVisible({ timeout: 30_000 });
  // Once the service worker holds the page, everything the app loads has been kept.
  await page.evaluate(async () => {
    await navigator.serviceWorker.ready;
  });
  await page.reload();
  await expect(page.getByRole("heading", { name: "Lumenna", level: 1 })).toBeVisible({ timeout: 30_000 });
  await page.getByRole("button", { name: "New task" }).click();
  await page.getByRole("combobox", { name: "Task" }).fill("water the plants");
  await page.getByRole("button", { name: "Add", exact: true }).click();
  await expect(page.getByRole("dialog")).toBeHidden();

  await context.setOffline(true);
  await page.reload();
  await expect(page.getByRole("heading", { name: "Lumenna", level: 1 })).toBeVisible({ timeout: 30_000 });
  await page.getByRole("navigation", { name: "Places" }).getByRole("row", { name: /^Tasks/ }).click();
  await expect(page.getByRole("main").getByRole("row", { name: /^water the plants/ })).toBeVisible();
});

test("the app opens with no network after a first visit alone", async ({ page, context }) => {
  const served = await host("dist");
  try {
    await page.goto(served.url);
    await opened(page);
    await kept(page);
    await context.setOffline(true);
    await page.reload();
    await opened(page);
  } finally {
    served.close();
  }
});

test("the app opens with no network after a new build was opened once", async ({ page, context }) => {
  const next = mkdtempSync(join(tmpdir(), "lumenna-next-"));
  const served = await host("dist");
  try {
    execFileSync("npx", ["vite", "build", "--outDir", next, "--emptyOutDir"], { stdio: "ignore" });
    await page.goto(served.url);
    await opened(page);
    await kept(page);
    const [before] = await page.evaluate(() => caches.keys());

    served.folder = next;
    await page.goto(served.url);
    await opened(page);
    // The new build's worker has taken over, and the caches of the one before are gone.
    await expect.poll(async () => (await page.evaluate(() => caches.keys())).filter((name) => name !== before).length).toBe(1);
    await expect.poll(() => page.evaluate(() => caches.keys())).toHaveLength(1);
    await kept(page);
    await context.setOffline(true);
    await page.reload();
    await opened(page);
  } finally {
    served.close();
    rmSync(next, { recursive: true, force: true });
  }
});

test("a page of the build runs no script but its own, and breaks its own policy nowhere", async ({ page }) => {
  const refused: string[] = [];
  page.on("console", (message) => {
    if (message.text().includes("Content Security Policy")) refused.push(message.text());
  });
  await page.goto("/");
  await opened(page);
  await page.getByRole("button", { name: "Settings" }).click();
  await page.getByRole("tab", { name: "Backups" }).click();
  // A backup is a file the page makes and saves itself.
  const saving = page.waitForEvent("download");
  await page.getByRole("button", { name: /^Back up/ }).first().click();
  expect((await saving).suggestedFilename()).toMatch(/\.lumbak$/);
  expect(refused).toEqual([]);
  // Another script, put in the page, does not run.
  await page.evaluate(() => {
    const script = document.createElement("script");
    script.textContent = "window.ran = true";
    document.head.append(script);
  });
  expect(await page.evaluate(() => (window as unknown as { ran?: boolean }).ran)).toBeUndefined();
  expect(refused).toHaveLength(1);
});

test("a reminder's notification goes to the tab that has the store, not one waiting for it", async ({ page, context }) => {
  await page.goto("/");
  await opened(page);
  await kept(page);
  const waiting = await context.newPage();
  await waiting.goto("/");
  await expect(waiting.getByText(/another tab/i)).toBeVisible({ timeout: 30_000 });
  await waiting.bringToFront();
  const told = (tab: Page) =>
    tab.evaluate(() => {
      const heard: string[] = [];
      (window as unknown as { heard: string[] }).heard = heard;
      navigator.serviceWorker.addEventListener("message", (event) => event.data?.reminder && heard.push(event.data.reminder));
    });
  await told(page);
  await told(waiting);
  // No browser gives a test a click on the system's notification: the event it sends the worker.
  const worker = context.serviceWorkers()[0] ?? (await context.waitForEvent("serviceworker"));
  await worker.evaluate(() => {
    const click = Object.assign(new Event("notificationclick"), {
      notification: { tag: "reminder-1", close() {} },
      waitUntil: (done: Promise<unknown>) => void done.catch(() => undefined),
    });
    self.dispatchEvent(click);
  });
  const heard = (tab: Page) => tab.evaluate(() => (window as unknown as { heard: string[] }).heard);
  await expect.poll(() => heard(page)).toEqual(["reminder-1"]);
  expect(await heard(waiting)).toEqual([]);
});

test("the app says what it is to be installed", async ({ page }) => {
  await page.goto("/");
  const href = await page.locator('link[rel="manifest"]').getAttribute("href");
  expect(href).toBe("/manifest.webmanifest");
  const manifest = await (await page.request.get(href!)).json();
  expect(manifest.name).toBe("Lumenna");
  expect(manifest.display).toBe("standalone");
  for (const icon of manifest.icons) {
    expect((await page.request.get(icon.src)).ok(), icon.src).toBe(true);
  }
  expect(manifest.icons.map((icon: { sizes: string }) => icon.sizes)).toEqual(expect.arrayContaining(["192x192", "512x512"]));
});

test("a new build's service worker deletes the caches of the builds before it", async ({ page }) => {
  await page.goto("/");
  await expect(page.getByRole("heading", { name: "Lumenna", level: 1 })).toBeVisible({ timeout: 30_000 });
  await page.evaluate(async () => {
    await navigator.serviceWorker.ready;
  });
  const before = await page.evaluate(() => caches.keys());
  expect(before).toHaveLength(1);
  expect(before[0]).toMatch(/^lumenna-/);
  // The next build's worker, as its page registers it.
  await page.evaluate(async () => {
    const registration = await navigator.serviceWorker.register("/sw.js?build=next");
    const worker = registration.installing ?? registration.waiting ?? registration.active;
    await new Promise<void>((done) => {
      if (!worker || worker.state === "activated") return done();
      worker.addEventListener("statechange", () => worker.state === "activated" && done());
    });
  });
  await expect.poll(() => page.evaluate(() => caches.keys())).toEqual(["lumenna-next"]);
});
