import { useEffect, useRef } from "react";
import { useOwner } from "@/shell/role";
import { usePlace } from "@/shell/router";

const empty = { home: 0, chat: 0, files: 0 };
export type Visits = typeof empty;
type Area = keyof Visits;
type Action = "read" | "enable" | "disable" | "clear" | Area;
export const storeName = "chausar.optional-usage";

function valid(n: unknown): n is number {
  return typeof n === "number" && Number.isSafeInteger(n) && n >= 0;
}

// Never spread a stored object into a download or back into storage.
export function counts(value: unknown): Visits | null {
  if (!value || typeof value !== "object") return null;
  const { enabled, home, chat, files } = value as Record<string, unknown>;
  return enabled === true && valid(home) && valid(chat) && valid(files) ? { home, chat, files } : null;
}

function open(): Promise<IDBDatabase> {
  return new Promise((resolve, reject) => {
    const request = indexedDB.open(storeName, 1);
    request.onupgradeneeded = () => request.result.createObjectStore("usage");
    request.onerror = () => reject(request.error);
    request.onsuccess = () => resolve(request.result);
  });
}

// One record for the whole app or browser profile. No record means off. Check
// consent in the write transaction so another window cannot undo a revocation.
export async function visits(action: Action): Promise<Visits | null> {
  const db = await open();
  let changed = false;
  try {
    const result = await new Promise<Visits | null>((resolve, reject) => {
      const tx = db.transaction("usage", action === "read" ? "readonly" : "readwrite");
      const store = tx.objectStore("usage");
      const read = store.get("visits");
      let next: Visits | null;
      tx.onabort = () => reject(tx.error);
      tx.oncomplete = () => resolve(next);
      read.onsuccess = () => {
        next = counts(read.result);
        if (action === "read") return;
        if (action === "disable") {
          next = null;
          store.delete("visits");
        } else {
          if (action === "enable") next ??= empty;
          else if (!next) return;
          else if (action === "clear") next = empty;
          else next[action] = Math.min(Number.MAX_SAFE_INTEGER, next[action] + 1);
          store.put({ enabled: true, ...next }, "visits");
        }
        changed = true;
      };
    });
    if (changed) {
      try {
        const channel = new BroadcastChannel(storeName);
        channel.postMessage(null);
        channel.close();
      } catch {
        // Windows also check on focus if the browser blocks this signal.
      }
    }
    return result;
  } finally {
    db.close();
  }
}

/** Only entries into these three areas count. Never retain URLs or chat ids. */
export function CountVisits() {
  const owner = useOwner();
  const { path } = usePlace();
  const area =
    path === "/" ? "home" : /^\/chat(?:\/[^/]+)?$/.test(path) ? "chat" : path === "/files" ? "files" : null;
  const previous = useRef<Area | null>(null);
  useEffect(() => {
    if (!owner || previous.current === area) return;
    previous.current = area;
    if (area)
      void visits(area).catch(() => {
        // Storage unavailable: skip this visit. Never buffer or retry it.
      });
  }, [owner, area]);
  return null;
}
