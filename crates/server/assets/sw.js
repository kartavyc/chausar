// This worker never stores requests, responses or keys. Open screens keep their
// current view in memory. A cold offline launch gets only a public recovery page.
self.addEventListener("install", (event) => event.waitUntil(self.skipWaiting()));
self.addEventListener("activate", (event) => {
  event.waitUntil((async () => {
    // The old worker kept private answers and arbitrary navigation responses.
    // Remove only our old caches, leaving other applications on this origin alone.
    await Promise.allSettled(["chausar-data-v1", "chausar-shell-v1"].map((key) => caches.delete(key)));
    await self.clients.claim();
  })());
});

self.addEventListener("fetch", (event) => {
  const req = event.request;
  if (req.method !== "GET" || req.mode !== "navigate") return;
  const url = new URL(req.url);
  if (url.origin !== self.location.origin || /^\/(api|rpc|health|assets|icons)(\/|$)/.test(url.pathname)) return;
  // Never substitute content for an error returned by the engine, especially a denial.
  event.respondWith(fetch(req).catch(() => offlinePage()));
});

function offlinePage() {
  const nonce = crypto.randomUUID();
  // No request values are copied into this document, including the current URL.
  const html = `<!doctype html><html lang="en"><head><meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>Chausar</title>
<style nonce="${nonce}">
:root {color-scheme:light dark;font:100%/1.6 system-ui,sans-serif}
body {margin:0;display:grid;min-height:100svh;place-items:center}
main {max-width:28rem;padding:1.5rem}
strong {font-size:1.1rem} h1 {font-size:1.6rem;line-height:1.3}
button {border:0;background:#16814b;color:white;border-radius:.7rem;padding:.7rem 1.3rem;font:inherit;cursor:pointer}
button:disabled {opacity:.65} small {display:block;margin-top:1rem}
</style></head><body><main><strong>Chausar</strong>
<h1 id="title"></h1><p id="help"></p><button id="retry"></button>
<small id="status" role="status"></small></main>
<script nonce="${nonce}">
const messages = {
 en: ["Waiting for a connection", "Check your network and make sure the computer running Chausar is awake. If you use a private network, reconnect to it.", "Try now", "Checking the connection…", "Still trying. This page will reopen automatically.", "This device is offline. Reconnect to open this page."],
 hi: ["कनेक्शन का इंतज़ार है", "अपना नेटवर्क जाँचें। जिस कंप्यूटर पर चौसर चल रहा है, उसे चालू रखें। निजी नेटवर्क इस्तेमाल करते हैं तो उससे फिर जुड़ें।", "अभी कोशिश करें", "कनेक्शन जाँच रहे हैं…", "कोशिश जारी है। यह पन्ना अपने आप फिर खुलेगा।", "यह डिवाइस ऑफ़लाइन है। पन्ना खोलने के लिए फिर जुड़ें।"]
};
let language = navigator.language.startsWith("hi") ? "hi" : "en";
try {
 const pref = JSON.parse(localStorage.getItem("chausar.prefs") || "{}").language;
 if (pref==="hi" || pref==="en") language=pref;
} catch {}
document.documentElement.lang = language;
const t = (n) => messages[language][n];
const el = (id) => document.getElementById(id);
el("title").textContent=t(0); el("help").textContent=t(1); el("retry").textContent=t(2);
let timer;
async function check() {
 if (el("retry").disabled || document.hidden) return;
 clearTimeout(timer);
 el("retry").disabled=true;
 el("status").textContent=t(3);
 const controller = new AbortController();
 const timeout = setTimeout(() => controller.abort(), 6000);
 try {
   const result = await fetch("/health", {cache:"no-store", credentials:"omit", redirect:"error", signal:controller.signal});
   if (result.ok && (await result.json()).ok === true) return location.reload();
 } catch {} finally { clearTimeout(timeout); }
 el("retry").disabled=false;
 el("status").textContent=t(navigator.onLine ? 4 : 5);
 timer=setTimeout(check, 10000);
}
el("retry").onclick=check;
addEventListener("online",check);
document.addEventListener("visibilitychange",check);
check();
</script></body></html>`;
  return new Response(html, { headers: {
    "Content-Type": "text/html; charset=utf-8",
    "Cache-Control": "no-store",
    "Referrer-Policy": "no-referrer",
    "Content-Security-Policy": `default-src 'none'; base-uri 'none'; frame-ancestors 'none'; script-src 'nonce-${nonce}'; style-src 'nonce-${nonce}'; connect-src 'self'`,
  }});
}

// Web push: the engine sends an empty, signed push; the page is told to refresh and a short
// notice is shown. Content stays on the engine.
self.addEventListener("push", (e) => {
  let data = {};
  try { data = e.data ? e.data.json() : {}; } catch (_) {}
  e.waitUntil(
    self.registration.showNotification(data.title || "Chausar needs you", {
      body: data.body || "Open Chausar to see what is waiting.",
      icon: "/icons/icon-192.png",
      data: { path: data.path || "/" },
    }),
  );
});
self.addEventListener("notificationclick", (e) => {
  e.notification.close();
  const target = e.notification.data && e.notification.data.path;
  let path = "/";
  if (typeof target === "string" && target.startsWith("/")) {
    try {
      const url = new URL(target, self.location.origin);
      if (url.origin === self.location.origin && !url.pathname.startsWith("//")) path = url.pathname;
    } catch {}
  }
  e.waitUntil(
    self.clients.matchAll({ type: "window" }).then((list) => {
      for (const c of list) { c.navigate(path); return c.focus(); }
      return self.clients.openWindow(path);
    }),
  );
});
