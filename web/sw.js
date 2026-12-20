// Exodus's service worker: keeps Exodus's own files so the page opens offline. Plain script.
// The generated list includes the example module. Try Example and the Guide
// download share its bytes. The raw project URL only caches on direct request.
const VERSION = "dev";
const FILES = [];
const NAME = "exodus-" + VERSION;

self.addEventListener("install", (event) => {
  // No skipWaiting: a new version takes over at the next launch.
  event.waitUntil(caches.open(NAME).then((cache) => cache.addAll(FILES)));
});

self.addEventListener("activate", (event) => {
  event.waitUntil(
    caches.keys().then((names) => Promise.all(names.filter((n) => n.startsWith("exodus-") && n !== NAME).map((n) => caches.delete(n)))),
  );
});

self.addEventListener("fetch", (event) => {
  const req = event.request;
  if (req.method !== "GET" || new URL(req.url).origin !== self.location.origin) return;
  event.respondWith(
    caches.open(NAME).then(async (cache) => {
      // Query strings and the launch's own parameters do not matter: the files are static.
      const hit = await cache.match(req, { ignoreSearch: true });
      if (hit) return hit;
      const res = await fetch(req);
      if (res.ok && res.type === "basic") cache.put(req, res.clone());
      return res;
    }),
  );
});
