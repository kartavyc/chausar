// Runs at document start. Chrome itself always denies geolocation, including in
// child frames. Only a top page can ask the live view for a device reading.
(() => {
  if (self !== top || !isSecureContext || !navigator.geolocation ||
      !document.featurePolicy?.allowsFeature("geolocation")) return;
  const report = window.__chausarLocationRequest;
  if (typeof report !== "function") return;
  delete window.__chausarLocationRequest;
  const uuid = crypto.randomUUID.bind(crypto);
  const now = Date.now.bind(Date);
  const later = window.setTimeout.bind(window);
  let pending, next = 0;
  function finish(item, code, coords) {
    if (pending !== item) return false;
    pending = undefined;
    report("-" + item.id);
    if (code) item.fail?.({code, message: code === 3 ? "Timeout" : "Permission denied",
                           PERMISSION_DENIED: 1, POSITION_UNAVAILABLE: 2, TIMEOUT: 3});
    else item.ok({coords: {altitude: null, altitudeAccuracy: null, heading: null,
                          speed: null, ...coords}, timestamp: now()});
    return true;
  }
  function ask(ok, fail, options) {
    if (typeof ok !== "function") throw new TypeError("Expected a callback");
    const number = ++next;
    if (pending && pending.url !== location.href) {
      report("-" + pending.id);
      pending = undefined;
    }
    if (pending) {
      later(() => fail?.({code: 2, message: "Position unavailable"}), 0);
      return number;
    }
    const timeout = Math.min(60000, Math.max(0, options?.timeout ?? 60000));
    const item = {id: uuid(), number, ok, fail, url: location.href, until: now() + timeout};
    pending = item;
    report(item.id);
    later(() => finish(item, 3), timeout);
    return number;
  }
  // A watch receives one reading. A new reading always requires a fresh device fix.
  Object.defineProperties(navigator.geolocation, {
    getCurrentPosition: {value: (...args) => { ask(...args); }},
    watchPosition: {value: ask},
    clearWatch: {value(number) {
      if (pending?.number === number) {
        report("-" + pending.id);
        pending = undefined;
      }
    }},
  });
  Object.defineProperty(window, "__chausarLocationAnswer", {value(id, origin, coords) {
    if (!pending || pending.id !== id || pending.url !== location.href ||
        location.origin !== origin || now() >= pending.until) return false;
    return finish(pending, coords ? 0 : 1, coords);
  }});
  addEventListener("pagehide", () => { pending = undefined; });
})();
