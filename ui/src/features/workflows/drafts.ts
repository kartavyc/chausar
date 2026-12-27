/** Unconfirmed definitions belong to one editor and one authenticated device. */
import { sensitive } from "@/kit/view/form";
import type { Def } from "./model";

type DraftBase = { revision: number; def: Def };
export type DraftNote = "Edited after a change made elsewhere" | "Kept my version over another change";
export type Kept = {
  at: number;
  base: DraftBase;
  def: Def;
  /** A write whose answer was lost may have reached the engine. */
  sent?: DraftBase;
  /** Preserve the previous writer's version on the next save. */
  note?: DraftNote;
};
export type Offered = Kept & { key: string; volatile: boolean };

const PREFIX = "chausar.workflow-draft.";
// A full disk cannot prevent navigating within the app. Only durable copies survive a reload.
const inMemory = new Map<string, Kept>();
// Without Web Locks (for example over plain HTTP), only this tab can claim a stored copy.
const draftStorage = () => (navigator.locks ? localStorage : sessionStorage);
export const scopeOf = (server: string, workspace: string, person: string, workflow: string) =>
  PREFIX + JSON.stringify([server, workspace, person, workflow]) + ".";
export const writerId = () => Date.now().toString(36) + Math.random().toString(36).slice(2, 10);

const isDef = (d: unknown): d is Def => {
  const x = d as Def | null;
  return (
    !!x &&
    Array.isArray(x.nodes) &&
    Array.isArray(x.edges) &&
    x.nodes.every((n) => !!n && typeof n.id === "string" && typeof n.kind === "string") &&
    x.edges.every((e) => !!e && typeof e.from === "string" && typeof e.to === "string")
  );
};

/** Compare the JSON that goes over the wire, including nulls and empty text inside step inputs. */
export function sameValue(a: unknown, b: unknown) {
  const json = (value: unknown) =>
    JSON.stringify(value, (_, v: unknown) =>
      v && typeof v === "object" && !Array.isArray(v)
        ? Object.fromEntries(Object.entries(v).toSorted(([x], [y]) => (x < y ? -1 : x > y ? 1 : 0)))
        : v,
    );
  return a === b || json(a) === json(b);
}

const credentialField = (key: string) =>
  sensitive(key.replace(/([a-z])([A-Z])/g, "$1 $2")) ||
  /^(?:(?:proxy-)?authorization|cookie|set-cookie)$/i.test(key);
const reference = (value: unknown) =>
  typeof value === "string" && /^(?:(?:Bearer|Basic)\s+)?\{\{\s*[\w.]+\s*\}\}$/i.test(value.trim());

function containsCredential(value: unknown): boolean {
  if (typeof value === "string") {
    if (
      /^\s*bearer\s+(?=[^\s]*(?:[\d._~+/-]))[^\s]{12,}\s*$/i.test(value) ||
      /https?:\/\/[^/\s@]+:[^/\s@]+@/i.test(value)
    )
      return true;
    return (
      /^https?:\/\//i.test(value) &&
      [...value.matchAll(/[?&]([^#?&=]+)=([^#&]+)/g)].some(
        ([, key, v]) => !!key && credentialField(key) && !reference(v),
      )
    );
  }
  if (Array.isArray(value)) return value.some(containsCredential);
  if (!value || typeof value !== "object") return false;
  return Object.entries(value).some(([key, v]) => {
    // This path is checked separately for HTTP steps, whose vault entries are names.
    return (credentialField(key) && v != null && v !== "" && !reference(v)) || containsCredential(v);
  });
}

export function hasInlineCredential(def: Def) {
  return (
    containsCredential(def.settings?.values) ||
    containsCredential(def.inputs?.map((field) => ({ [field.id]: field.default }))) ||
    def.nodes.some(({ kind, config: nodeConfig, title, note }) => {
      if (containsCredential(title) || containsCredential(note)) return true;
      if (kind !== "http") return containsCredential(nodeConfig);
      const { secrets, ...config } = nodeConfig ?? {};
      return (
        containsCredential(config) ||
        (secrets != null &&
          (typeof secrets !== "object" ||
            Object.values(secrets).some((name) => typeof name !== "string" || containsCredential(name))))
      );
    })
  );
}

/** While an editor is open, its draft is still in use. A crash also releases the lock. */
export function holdDraft(key: string) {
  const held = Promise.withResolvers<void>();
  void navigator.locks?.request(key, () => held.promise).catch(() => {});
  return () => held.resolve();
}

export async function withDraft(key: string, apply: () => boolean): Promise<boolean> {
  if (!navigator.locks) return apply();
  return navigator.locks.request(key, { ifAvailable: true }, (lock) => Boolean(lock && apply()));
}

export async function availableDrafts(scope: string, own: string): Promise<Offered[]> {
  const locks = await navigator.locks?.query().catch(() => undefined);
  const inUse = new Set(locks?.held?.map((lock) => lock.name));
  return listDrafts(scope, own).filter((copy) => !inUse.has(copy.key));
}

export function keepDraft(key: string, kept: Kept, rememberInWindow = false) {
  try {
    if ([kept.def, kept.base.def, kept.sent?.def].some((def) => def && hasInlineCredential(def)))
      return false;
    draftStorage().setItem(key, JSON.stringify(kept));
    inMemory.delete(key);
    return true;
  } catch {
    if (rememberInWindow) inMemory.set(key, kept);
    return false;
  }
}

export function dropDraft(key: string) {
  inMemory.delete(key);
  try {
    draftStorage().removeItem(key);
  } catch {
    /* The browser has made its storage unavailable. */
  }
}

/** Unreadable copies stay where they are. */
export function readDraft(key: string): Kept | null {
  const inThisWindow = inMemory.get(key);
  if (inThisWindow) return inThisWindow;
  try {
    const x = JSON.parse(draftStorage().getItem(key) ?? "null") as Kept | null;
    if (!x || typeof x.at !== "number" || typeof x.base?.revision !== "number") return null;
    if (!isDef(x.def) || !isDef(x.base.def)) return null;
    if (x.sent && !(typeof x.sent.revision === "number" && isDef(x.sent.def))) return null;
    if (
      x.note !== undefined &&
      x.note !== "Edited after a change made elsewhere" &&
      x.note !== "Kept my version over another change"
    )
      return null;
    return x;
  } catch {
    return null;
  }
}

export function listDrafts(scope: string, own: string): Offered[] {
  const keys = new Set(inMemory.keys());
  try {
    const storage = draftStorage();
    for (let i = 0; i < storage.length; i++) {
      const key = storage.key(i);
      if (key) keys.add(key);
    }
  } catch {
    /* The window may still have a copy. */
  }
  return [...keys]
    .filter((key) => key !== own && key.startsWith(scope))
    .flatMap((key) => {
      const copy = readDraft(key);
      return copy ? [{ ...copy, key, volatile: inMemory.has(key) }] : [];
    })
    .toSorted((a, b) => b.at - a.at);
}

export function judge(kept: Kept, engine: DraftBase): "same" | "ahead" | "clash" {
  if (sameValue(kept.def, engine.def)) return "same";
  if (kept.sent?.revision === engine.revision && sameValue(kept.sent.def, engine.def)) return "ahead";
  return sameValue(kept.base.def, engine.def) ? "ahead" : "clash";
}
