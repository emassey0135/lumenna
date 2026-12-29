// Playwright's test, with WebKit given a persistent context for each test: an ephemeral WebKit
// context is a private window, which refuses the origin private file system the store lives in
// ("An error occurred while getting the directory handle"), as Safari's own private windows do.
// WebKit's persistent contexts share one origin's storage whatever folder each is given, so
// each test starts by emptying it, and WebKit's tests run one at a time (`--workers=1`).
// Chromium and Firefox keep Playwright's ephemeral contexts.

import { test as base } from "@playwright/test";
import type { Browser, BrowserContext, Page } from "@playwright/test";
import { mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

export { expect } from "@playwright/test";
export type { Page } from "@playwright/test";

type Fixtures = {
  /** Opens another browser context, as another browser on another device would be. */
  freshContext: () => Promise<BrowserContext>;
};

/** A persistent WebKit context with this origin's storage emptied, as a new browser has it. */
async function emptyWebKit(
  playwright: { webkit: { launchPersistentContext: (dir: string, options: object) => Promise<BrowserContext> } },
  baseURL: string | undefined,
  viewport: { width: number; height: number } | null,
): Promise<{ context: BrowserContext; directory: string }> {
  const directory = mkdtempSync(join(tmpdir(), "lumenna-webkit-"));
  const context = await playwright.webkit.launchPersistentContext(directory, { baseURL, viewport });
  const page = context.pages()[0] ?? (await context.newPage());
  // A file of the origin that is not the app, so nothing holds the store while it goes.
  await page.goto("/manifest.webmanifest");
  await page.evaluate(async () => {
    const root = await navigator.storage.getDirectory();
    for await (const name of (root as unknown as { keys(): AsyncIterable<string> }).keys()) {
      await root.removeEntry(name, { recursive: true });
    }
    for (const database of await indexedDB.databases()) {
      if (database.name) indexedDB.deleteDatabase(database.name);
    }
    localStorage.clear();
    sessionStorage.clear();
  });
  await page.close();
  return { context, directory };
}

/** Has everything the worker answers come `ms` late, in order, as from a busy one. */
export async function slowWorker(page: Page, ms: number): Promise<void> {
  await page.route(/\/src\/worker\.ts/, async (route) => {
    const response = await route.fetch({ maxRetries: 3 });
    const shim =
      `for(const to of [self,MessagePort.prototype]){const post=to.postMessage;` +
      `to.postMessage=function(...a){setTimeout(()=>post.apply(this,a),${ms})};}\n`;
    await route.fulfill({ response, body: shim + (await response.text()) });
  });
}

/** Records everything the live region is given, since the announcer clears it again. */
export async function record(page: Page): Promise<void> {
  await page.addInitScript(() => {
    const announced: string[] = [];
    (window as unknown as { announced: string[] }).announced = announced;
    new MutationObserver((changes) => {
      for (const change of changes) {
        if ((change.target as Element).closest?.("[aria-live]")) {
          for (const node of change.addedNodes) if (node.textContent) announced.push(node.textContent);
        }
      }
    }).observe(document, { childList: true, subtree: true });
  });
}

/** What `record` has heard so far. */
export function announced(page: Page): Promise<string[]> {
  return page.evaluate(() => (window as unknown as { announced: string[] }).announced);
}

/**
 * Has the folder picker give folders of this origin's private storage, each made with the backups
 * `holding` names and a file of the person's own: the first of `folders`, then the next each time.
 * Kept across a reload, as a folder a person chose is: Playwright's Chromium crashes reading such
 * a handle back from IndexedDB, so it is kept there by its name.
 */
export async function pickFolders(page: Page, folders: string[], holding: string[] = []): Promise<void> {
  await page.addInitScript(
    ([folders, holding]) => {
      const made = new Map<string, FileSystemDirectoryHandle>();
      const making = navigator.storage.getDirectory().then(async (root) => {
        for (const name of folders) {
          const there = await root.getDirectoryHandle(name).catch(() => undefined);
          const folder = there ?? (await root.getDirectoryHandle(name, { create: true }));
          made.set(name, folder);
          for (const file of there ? [] : [...holding, "notes.txt"]) {
            const writing = await (await folder.getFileHandle(file, { create: true })).createWritable();
            await writing.write("something");
            await writing.close();
          }
        }
      });
      let next = 0;
      (window as unknown as { showDirectoryPicker: () => Promise<FileSystemDirectoryHandle> }).showDirectoryPicker = async () => {
        await making;
        return made.get(folders[Math.min(next++, folders.length - 1)])!;
      };
      const each = (value: unknown, change: (value: unknown) => unknown): unknown => {
        const changed = change(value);
        if (changed !== value) return changed;
        if (Array.isArray(value)) return value.map((one) => each(one, change));
        if (value && Object.getPrototypeOf(value) === Object.prototype) {
          return Object.fromEntries(Object.entries(value).map(([key, one]) => [key, each(one, change)]));
        }
        return value;
      };
      const put = IDBObjectStore.prototype.put;
      IDBObjectStore.prototype.put = function (value: unknown, key?: IDBValidKey) {
        return put.call(this, each(value, (one) => (one instanceof FileSystemDirectoryHandle ? `folder:${one.name}` : one)), key);
      };
      const result = Object.getOwnPropertyDescriptor(IDBRequest.prototype, "result")!.get!;
      Object.defineProperty(IDBRequest.prototype, "result", {
        get(this: IDBRequest) {
          return each(result.call(this), (one) => (typeof one === "string" && one.startsWith("folder:") ? made.get(one.slice(7)) : one));
        },
      });
    },
    [folders, holding] as const,
  );
}

/** The files in the folder `path` of this origin's private storage, in order; a folder within it
 * by its name. */
export function filesIn(page: Page, ...path: string[]): Promise<string[]> {
  return page.evaluate(async (path) => {
    let folder = await navigator.storage.getDirectory();
    for (const name of path) folder = await folder.getDirectoryHandle(name);
    const found: string[] = [];
    for await (const name of (folder as unknown as { keys(): AsyncIterable<string> }).keys()) found.push(name);
    return found.sort();
  }, path);
}

export const test = base.extend<Fixtures>({
  context: async ({ browserName, context, playwright, baseURL, viewport }, use) => {
    if (browserName !== "webkit") return use(context);
    const { context: persistent, directory } = await emptyWebKit(playwright, baseURL, viewport);
    await use(persistent);
    await persistent.close();
    rmSync(directory, { recursive: true, force: true });
  },
  freshContext: async ({ browserName, browser, playwright, baseURL, viewport }, use) => {
    const opened: { close(): Promise<void> }[] = [];
    await use(async () => {
      if (browserName !== "webkit") return opened[opened.push(await (browser as Browser).newContext()) - 1] as BrowserContext;
      // Two at once share one storage in WebKit: the second is only another tab of the first.
      const { context } = await emptyWebKit(playwright, baseURL, viewport);
      opened.push(context);
      return context;
    });
    for (const context of opened) await context.close();
  },
});
