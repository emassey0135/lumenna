// Lumenna's service worker: the app opens with no network, as a local-first app should, its
// store being in this browser already (OPFS). The page itself is fetched afresh while online,
// so an update arrives at the next load, and so are the manifest and the icons, whose names
// carry no hash; every other file of this origin, the scripts and the core's WebAssembly, is
// taken from what was kept, their names carrying their contents' hash. Syncing (other origins:
// the relays) is never touched.
//
// Each build registers this worker under its own address (`?build=`, main.tsx), so a new build
// installs it afresh and keeps its files in a cache of its own: every one of them, from the list
// the build wrote (`/files.json`, vite.config.ts), before it takes over. What the page fetched
// is not enough: a first visit's page loads before any worker, and a new build's through the
// worker before it, into the cache deleted next. The caches of the builds before are deleted as
// it takes over, since what they hold shares the origin's storage with the store, and a browser
// short of space may evict the store with them.

const BUILD = new URL(self.location.href).searchParams.get("build") ?? "unbuilt";
const PREFIX = "lumenna";
const CACHE = `${PREFIX}-${BUILD}`;

self.addEventListener("install", (event) => {
  event.waitUntil(
    fetch("/files.json", { cache: "no-store" })
      .then((listed) => listed.json())
      // The page is asked for afresh, so it is this build's and names the files kept with it.
      .then((files) => caches.open(CACHE).then((cache) => cache.addAll(files.map((file) => (file === "/" ? new Request(file, { cache: "reload" }) : file)))))
      .then(() => self.skipWaiting()),
  );
});

self.addEventListener("activate", (event) => {
  event.waitUntil(
    caches
      .keys()
      .then((names) => Promise.all(names.filter((name) => name.startsWith(PREFIX) && name !== CACHE).map((name) => caches.delete(name))))
      .then(() => self.clients.claim()),
  );
});

/** `response`, kept under `key` when it is a whole one: until it is, the worker is not stopped. */
function keeping(event, key, response) {
  if (response.ok) {
    const kept = response.clone();
    event.waitUntil(caches.open(CACHE).then((cache) => cache.put(key, kept)));
  }
  return response;
}

/** The network's answer to `event`'s request, kept under `key` when it is a whole one; what was kept
 * when there is no network. */
function fresh(event, key) {
  return fetch(event.request)
    .then((response) => keeping(event, key, response))
    .catch(() => caches.match(key).then((kept) => kept ?? Response.error()));
}

self.addEventListener("fetch", (event) => {
  const request = event.request;
  const url = new URL(request.url);
  if (request.method !== "GET" || url.origin !== self.location.origin) return;
  // The page: the network's, kept for when there is none; an error page is never kept as it.
  if (request.mode === "navigate") {
    event.respondWith(fresh(event, "/"));
    return;
  }
  // Named without a hash, so a new one would never be fetched once kept.
  if (url.pathname === "/manifest.webmanifest" || url.pathname.startsWith("/icons/")) {
    event.respondWith(fresh(event, request));
    return;
  }
  event.respondWith(
    caches.match(request).then((kept) => kept ?? fetch(request).then((response) => keeping(event, request, response))),
  );
});

/** Which of `windows` has the store, asked of each: the others wait for it, and know of no
 * reminder. The first to say so, or none in half a second, a browser allowing a click only a
 * moment to bring a window forward. */
function holder(windows) {
  return new Promise((found) => {
    setTimeout(found, 500);
    const asked = windows.map(
      (open) =>
        new Promise((answered) => {
          const { port1, port2 } = new MessageChannel();
          port1.onmessage = (answer) => {
            if (answer.data) found(open);
            answered();
          };
          open.postMessage({ holding: true }, [port2]);
        }),
    );
    void Promise.all(asked).then(() => found());
  });
}

// A reminder's notification, clicked: back to the app, which shows the reminder due.
self.addEventListener("notificationclick", (event) => {
  event.notification.close();
  event.waitUntil(
    self.clients.matchAll({ type: "window", includeUncontrolled: true }).then(async (windows) => {
      const open = (await holder(windows)) ?? windows[0];
      if (open) {
        open.postMessage({ reminder: event.notification.tag });
        return open.focus();
      }
      return self.clients.openWindow("/");
    }),
  );
});
