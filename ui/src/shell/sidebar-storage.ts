import { useEffect, useState } from "react";
import type { Engine } from "@/engine";
import { readLayout, type Layout } from "./sidebar-tree";

// No chat titles, member names or agent data. Protect only the user's own labels.
// A different login must not see them even if it is assigned the same role.
// This is separation between logins, not protection from someone with the whole profile.
type Names = Map<string, string>;
type Saved = { layout: Layout; labels: Names; sealed?: string; pending?: boolean; temporary?: boolean };
const windows = new WeakMap<Engine, Map<string, Saved>>();
const encode = (s: string) => new TextEncoder().encode(s);
async function keyFor(engine: Engine, scope: string) {
  if (!engine.link.token) throw new Error();
  const secret = await crypto.subtle.importKey("raw", encode(engine.link.token), "HKDF", false, [
    "deriveKey",
  ]);
  return crypto.subtle.deriveKey(
    { name: "HKDF", hash: "SHA-256", salt: encode(scope), info: encode("chausar.sidebar.labels.v1") },
    secret,
    { name: "AES-GCM", length: 256 },
    false,
    ["encrypt", "decrypt"],
  );
}
async function seal(engine: Engine, scope: string, labels: Names) {
  const iv = crypto.getRandomValues(new Uint8Array(12));
  const data = await crypto.subtle.encrypt(
    { name: "AES-GCM", iv },
    await keyFor(engine, scope),
    encode(JSON.stringify([...labels])),
  );
  let raw = String.fromCharCode(...iv);
  for (const b of new Uint8Array(data)) raw += String.fromCharCode(b);
  return btoa(raw);
}
async function open(engine: Engine, scope: string, sealed: string): Promise<Names> {
  const data = Uint8Array.from(atob(sealed), (c) => c.charCodeAt(0));
  const bytes = await crypto.subtle.decrypt(
    { name: "AES-GCM", iv: data.slice(0, 12) },
    await keyFor(engine, scope),
    data.subarray(12),
  );
  return new Map<string, string>(JSON.parse(new TextDecoder().decode(bytes)));
}
function read(key: string): Saved {
  try {
    const raw = localStorage.getItem(key);
    const value = raw && JSON.parse(raw)?.sealed;
    const sealed = typeof value === "string" ? value : undefined;
    return { layout: readLayout(raw), labels: new Map(), sealed, pending: !!sealed };
  } catch {
    return { layout: readLayout(null), labels: new Map() };
  }
}

export function useSidebarStorage(engine: Engine, scope: string, dismiss: () => void) {
  const key = "chausar.sidebar.layout." + scope;
  let spaces = windows.get(engine);
  if (!spaces) windows.set(engine, (spaces = new Map()));
  const memory = spaces;
  const [current, set] = useState(() => memory.get(key) ?? read(key));
  useEffect(() => {
    let active = true;
    async function refresh(first: boolean) {
      const saved = (first && memory.get(key)) || read(key);
      memory.set(key, saved);
      set(saved);
      if (!saved.sealed || !saved.pending) return;
      const labels = await open(engine, key, saved.sealed).catch(() => new Map<string, string>());
      if (!active || memory.get(key) !== saved) return;
      const next = { ...saved, labels, pending: false };
      memory.set(key, next);
      set(next);
    }
    void refresh(true);
    function changed(e: StorageEvent) {
      if (e.key !== key && e.key !== null) return;
      dismiss();
      void refresh(false);
    }
    window.addEventListener("storage", changed);
    return () => {
      active = false;
      window.removeEventListener("storage", changed);
      if (!memory.get(key)?.temporary) memory.delete(key);
    };
  }, [engine, key, memory, dismiss]);

  async function save(layout: Layout, labels = current.labels) {
    if (current.pending || memory.get(key) !== current) return;
    let { sealed, temporary } = current;
    if (labels !== current.labels) {
      set({ ...current, pending: true });
      try {
        sealed = labels.size ? await seal(engine, key, labels) : undefined;
      } catch {
        temporary = true;
      }
      // Another window changed this workspace, or this login has ended.
      if (memory.get(key) !== current) return;
    }
    const saved = { layout, labels, sealed, temporary };
    try {
      if (!temporary) localStorage.setItem(key, JSON.stringify({ ...layout, sealed }));
    } catch {
      saved.temporary = true;
    }
    memory.set(key, saved);
    set(saved);
  }
  return { ...current, save };
}
