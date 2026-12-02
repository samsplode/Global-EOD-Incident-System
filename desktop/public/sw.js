const CACHE_NAME = "global-eod-shell-v1";

self.addEventListener("install", (event) => {
  event.waitUntil((async () => {
    const cache = await caches.open(CACHE_NAME);
    const shellUrl = new URL("./", self.registration.scope);
    const response = await fetch(shellUrl);
    if (!response.ok) throw new Error(`App shell request failed with HTTP ${response.status}.`);
    const html = await response.clone().text();
    await cache.put(shellUrl, response);
    await cache.put(new URL("./index.html", self.registration.scope), new Response(html, {
      headers: { "content-type": "text/html; charset=utf-8" },
    }));
    await cache.add(new URL("./manifest.webmanifest", self.registration.scope));
    await cache.add(new URL("./app-icon.svg", self.registration.scope));

    const assetUrls = [...html.matchAll(/(?:src|href)="([^"]+)"/g)]
      .map((match) => new URL(match[1], shellUrl))
      .filter((url) => url.origin === self.location.origin && url.href.startsWith(self.registration.scope));
    await cache.addAll(assetUrls);
    await self.skipWaiting();
  })());
});

self.addEventListener("activate", (event) => {
  event.waitUntil((async () => {
    const keys = await caches.keys();
    await Promise.all(keys.filter((key) => key.startsWith("global-eod-shell-") && key !== CACHE_NAME)
      .map((key) => caches.delete(key)));
    await self.clients.claim();
  })());
});

self.addEventListener("fetch", (event) => {
  const request = event.request;
  const url = new URL(request.url);
  if (url.origin !== self.location.origin || !url.href.startsWith(self.registration.scope)) return;

  if (request.mode === "navigate") {
    event.respondWith((async () => {
      try {
        const response = await fetch(request);
        if (response.ok) {
          const cache = await caches.open(CACHE_NAME);
          await cache.put(new URL("./", self.registration.scope), response.clone());
        }
        return response;
      } catch {
        const cached = await caches.match(new URL("./", self.registration.scope));
        if (cached) return cached;
        throw new Error("The app shell is not available offline.");
      }
    })());
    return;
  }

  if (["script", "style", "image", "font"].includes(request.destination)) {
    event.respondWith((async () => {
      const cache = await caches.open(CACHE_NAME);
      const cached = await cache.match(request, { ignoreVary: true });
      if (cached) return cached;
      const response = await fetch(request);
      if (response.ok) await cache.put(request, response.clone());
      return response;
    })());
  }
});
