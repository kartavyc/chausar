import type { Me, ProfileKind } from "@/contracts";
import type { Server } from "@/engine/servers";

type Op = "list" | "unlock" | "lock" | "create" | "update" | "delete";
type VaultOp =
  "browser.saved_signins_import" | `browser.saved_signins_${Op | "fill" | `contacts_${Op | "fill"}`}`;
export type VaultSection = "signins" | "contacts";
type VaultInput = Record<string, string | Record<string, string>>;
export type ContactFillResult = "filled" | "expired" | "conflict" | "missing" | "unavailable" | "cancelled";
export type InvokeSignins = (
  command: "saved_signins",
  args: { op: VaultOp; workspace: string; input: VaultInput },
) => Promise<unknown>;
export type SigninEntry = { id: string; revision: string; origin: string; updated_at: number };
export function hasSigninRevision(entries: readonly SigninEntry[], target: SigninEntry) {
  return entries.some(({ id, revision }) => id === target.id && revision === target.revision);
}

type VaultFields =
  { origin: string; username: string; password: string } | { origin: string; fields: Record<string, string> };
type Problem = "expired" | "conflict" | "invalid" | "limit" | "unavailable" | "retired" | "profileReset";
type Recovery = "unlock" | "check" | "changed" | "unchanged" | "missing";
type Interrupted = { kind: "change" } | { kind: "replacement"; id: string; revision: string };
type State = {
  phase: "locked" | "opening" | "unlocked";
  entries: readonly SigninEntry[];
  pending?: boolean;
  problem?: Problem;
  recovery?: Recovery;
  imported?: ImportResult;
};

export type ImportResult =
  | {
      imported: number;
      existing: number;
      duplicate: number;
      invalid: number;
      full: number;
    }
  | "invalid";

function importResult(value: unknown): Exclude<ImportResult, "invalid"> | undefined {
  const data = record(value);
  if (data.cancelled === true && Object.keys(data).length === 1) return;
  const { imported, existing, duplicate, invalid, full } = data;
  const counts = [imported, existing, duplicate, invalid, full];
  if (
    Object.keys(data).length !== 5 ||
    !counts.every((n): n is number => typeof n === "number" && Number.isSafeInteger(n) && n >= 0)
  )
    throw "unavailable";
  const total = counts.reduce((a, b) => a + b, 0);
  if (total < 1 || total > 2000 || Number(imported) > 200) throw "unavailable";
  return {
    imported: Number(imported),
    existing: Number(existing),
    duplicate: Number(duplicate),
    invalid: Number(invalid),
    full: Number(full),
  };
}

export function localSigninOwner(
  page: Pick<Location, "protocol" | "host">,
  local: Window["__CHAUSAR__"],
  server: Server,
  me: Me | undefined,
  kind: ProfileKind,
): boolean {
  const installed =
    (page.protocol === "tauri:" && page.host === "localhost") ||
    ((page.protocol === "http:" || page.protocol === "https:") && page.host === "tauri.localhost");
  if (
    !installed ||
    local?.platform !== "desktop" ||
    !local.token ||
    local.url !== server.url ||
    local.token !== server.token ||
    me?.host_owner !== true ||
    me.role !== "owner" ||
    me.device_id != null ||
    (kind !== "shared" && kind !== "agent" && kind !== "named")
  )
    return false;
  const host = parsedUrl(local.url);
  return !!host && ["127.0.0.1", "localhost", "[::1]"].includes(host.hostname);
}

function parsedUrl(value: string) {
  try {
    return new URL(value);
  } catch {
    return null;
  }
}

export function signinOrigin(raw: string): string | null {
  const value = raw.trim();
  if (!/^https:\/\/[^/@\\*?#%\s\p{Cc}]+\/?$/iu.test(value) || value.replace(/\/$/, "").endsWith(":"))
    return null;
  const url = parsedUrl(value);
  return url?.protocol === "https:" ? url.origin : null;
}

function record(value: unknown): Record<string, unknown> {
  return value && typeof value === "object" ? (value as Record<string, unknown>) : {};
}

function entry(value: unknown): SigninEntry {
  const { id, revision, origin, updated_at } = record(value);
  if (
    typeof id !== "string" ||
    !id ||
    typeof revision !== "string" ||
    !revision ||
    typeof origin !== "string" ||
    signinOrigin(origin) !== origin ||
    typeof updated_at !== "number" ||
    !Number.isSafeInteger(updated_at) ||
    Math.abs(updated_at) > 8.64e15
  )
    throw "unavailable";
  return { id, revision, origin, updated_at };
}

function problem(error: unknown): Problem {
  switch (record(error).code) {
    case "not_allowed_now":
      return "expired";
    case "conflict":
      return "conflict";
    case "invalid_input":
      return "invalid";
    case "rate_limited":
      return "limit";
    default:
      return "unavailable";
  }
}

const idle = 5 * 60_000;
// Serialize only unlock and lock for a scope. A closed editor's delayed lock
// must finish before another editor in this window can unlock the same profile.
const controls = new Map<string, Promise<unknown>>();

export function savedSigninsSession(
  invoke: InvokeSignins,
  workspace: string,
  profile: string,
  connected: () => boolean,
  section: VaultSection = "signins",
) {
  const scope = JSON.stringify([workspace, profile, section]);
  const listeners = new Set<() => void>();
  let state: State = { phase: "locked", entries: [] };
  let generation = 0;
  let needsLock = false;
  let unlocking = false;
  let lockChannel: BroadcastChannel | undefined;
  let timer: ReturnType<typeof setTimeout> | undefined;
  let wallDeadline = 0;
  let monotonicDeadline = 0;
  let checking: number | undefined;
  let pending: Interrupted | undefined;
  let interrupted: Interrupted | undefined;
  let filling = false;

  function publish(next: State) {
    state = next;
    for (const listener of listeners) listener();
  }

  function call(op: Op | "fill" | "import", input: VaultInput = {}) {
    try {
      return invoke("saved_signins", {
        op:
          op === "import"
            ? "browser.saved_signins_import"
            : section === "contacts"
              ? `browser.saved_signins_contacts_${op}`
              : `browser.saved_signins_${op}`,
        workspace,
        input: { ...input, profile },
      }).then(readEnvelope, () => Promise.reject("unavailable"));
    } catch {
      return Promise.reject("unavailable");
    }
  }

  function readEnvelope(value: unknown) {
    const response = record(value);
    if (Object.hasOwn(response, "error")) {
      if (section === "contacts" && record(response.error).code === "not_found") throw "missing";
      throw problem(response.error);
    }
    if (!Object.hasOwn(response, "ok")) throw "unavailable";
    return response.ok;
  }

  function control(op: "unlock" | "lock", current = generation) {
    const result = (controls.get(scope) ?? Promise.resolve()).then(async () => {
      if (op === "unlock") {
        if (!valid(current)) return;
        unlocking = true;
      }
      try {
        if (record(await call(op)).ok !== true) throw "unavailable";
      } finally {
        if (op === "unlock") unlocking = false;
      }
    });
    const settled = result.catch(() => {});
    controls.set(scope, settled);
    void settled.then(() => {
      if (controls.get(scope) === settled) controls.delete(scope);
    });
    return result;
  }

  function reset(reason?: Problem, source: "local" | "broadcast" | "retired" = "local") {
    const current = ++generation;
    clearTimeout(timer);
    wallDeadline = monotonicDeadline = 0;
    const announce = needsLock && source === "local";
    // A peer is already locking the scope. Only an unlock sent to the shell
    // that could finish after the peer's lock needs a second native lock.
    const lock = announce || (source === "broadcast" && unlocking);
    needsLock = false;
    interrupted = pending ?? interrupted;
    pending = undefined;
    const locked: State = {
      phase: "locked",
      entries: [],
      problem: reason,
      ...(interrupted && { recovery: "unlock" }),
    };
    publish(locked);
    if (lock) {
      void control("lock").catch(() => {
        if (!reason && valid(current)) publish({ ...locked, problem: "unavailable" });
      });
    }
    if (announce) lockChannel?.postMessage("lock");
  }

  function forget(reason?: Problem) {
    pending = interrupted = undefined;
    reset(reason);
  }

  function expired() {
    return wallDeadline !== 0 && (Date.now() >= wallDeadline || performance.now() >= monotonicDeadline);
  }

  function valid(current: number) {
    if (current !== generation || !connected()) return false;
    if (!expired()) return true;
    reset("expired");
    return false;
  }

  function setDeadline(wall: number, monotonic: number) {
    wallDeadline = wall + idle;
    monotonicDeadline = monotonic + idle;
    clearTimeout(timer);
    timer = setTimeout(() => reset("expired"), Math.max(0, monotonicDeadline - performance.now()));
  }

  async function list() {
    const data = record(await call("list"));
    if (data.locked === true) throw "expired";
    if (data.locked !== false || !Array.isArray(data.entries)) throw "unavailable";
    return data.entries.map(entry);
  }

  async function applyChange(
    current: number,
    op: "create" | "update" | "delete",
    id: string | undefined,
    wall: number,
    monotonic: number,
    response: Promise<unknown>,
  ) {
    try {
      const result = await response;
      if (!valid(current)) return;
      const remaining = state.entries.filter((entry) => entry.id !== id);
      if (op === "delete" && record(result).ok !== true) throw "unavailable";
      const entries = op === "delete" ? remaining : [entry(result), ...remaining];
      pending = undefined;
      setDeadline(wall, monotonic);
      publish({ phase: "unlocked", entries });
    } catch (reason) {
      if (!valid(current)) return;
      if (reason === "conflict") {
        pending = undefined;
        try {
          const entries = await list();
          if (valid(current)) publish({ phase: "unlocked", entries, problem: "conflict" });
        } catch (readError) {
          if (valid(current)) reset(readError === "expired" ? readError : "unavailable");
        }
      } else if (reason === "invalid" || reason === "limit") {
        pending = undefined;
        publish({ phase: "unlocked", entries: state.entries, problem: reason });
      } else {
        if (reason === "expired") pending = undefined;
        reset(reason === "expired" ? reason : "unavailable");
      }
    }
  }

  function reopened(entries: readonly SigninEntry[]): State {
    const previous = interrupted;
    interrupted = undefined;
    if (!previous) return { phase: "unlocked", entries };
    if (previous.kind === "change") return { phase: "unlocked", entries, recovery: "check" };
    const found = entries.find((entry) => entry.id === previous.id);
    const recovery = !found ? "missing" : found.revision === previous.revision ? "unchanged" : "changed";
    return { phase: "unlocked", entries, recovery };
  }

  return {
    getState: () => state,
    subscribe(listener: () => void) {
      listeners.add(listener);
      return () => {
        listeners.delete(listener);
      };
    },
    lock: () => reset(),
    listenForLocks() {
      if (lockChannel || typeof window === "undefined" || typeof window.BroadcastChannel !== "function")
        return;
      // The channel is same-origin and carries only a lock notice for this scope.
      try {
        lockChannel = new window.BroadcastChannel(`chausar.browser-vault-lock.${scope}`);
      } catch {
        // Focus and expiry checks still apply if the webview cannot join the channel.
        return;
      }
      const channel = lockChannel;
      channel.onmessage = ({ data }) => {
        if (lockChannel === channel && needsLock && data === "lock") reset(undefined, "broadcast");
      };
    },
    dispose() {
      forget();
      lockChannel?.close();
      lockChannel = undefined;
    },
    retired() {
      // An unlock still opening may have reached a replacement attachment
      // before the native notice was delivered.
      if (state.phase !== "locked") reset("retired", state.phase === "opening" ? "local" : "retired");
    },
    profileReset() {
      if (state.phase !== "locked" || interrupted || state.recovery) forget("profileReset");
    },
    identityChanged: () => forget("expired"),
    async unlock() {
      if (state.phase !== "locked" || !connected()) return;
      const current = ++generation;
      needsLock = true;
      setDeadline(Date.now(), performance.now());
      publish({ phase: "opening", entries: [] });
      try {
        await control("unlock", current);
        if (!valid(current)) return;
        const entries = await list();
        if (valid(current)) publish(reopened(entries));
      } catch (reason) {
        if (valid(current)) reset(reason === "expired" ? reason : "unavailable");
      }
    },
    async check(readRemote = true) {
      const current = generation;
      if (
        !valid(current) ||
        !readRemote ||
        state.phase !== "unlocked" ||
        state.pending ||
        checking === current
      )
        return;
      checking = current;
      try {
        const entries = await list();
        // A lock or mutation advances the generation, even while this read is in flight.
        if (valid(current)) publish({ ...state, entries });
      } catch (reason) {
        if (valid(current)) reset(reason === "expired" ? reason : "unavailable");
      } finally {
        if (checking === current) checking = undefined;
      }
    },
    async importFile() {
      if (section !== "signins" || state.phase !== "unlocked" || state.pending || !valid(generation)) return;
      const current = ++generation;
      const wall = Date.now();
      const monotonic = performance.now();
      pending = { kind: "change" };
      publish({ phase: "unlocked", entries: state.entries, pending: true });
      let confirmed = false;
      try {
        // Only the native picker receives the file. Never pass a path or CSV through this editor.
        const result = await call("import");
        if (!valid(current)) return;
        const imported = importResult(result);
        if (!imported) {
          pending = undefined;
          publish({ phase: "unlocked", entries: state.entries });
          return;
        }
        confirmed = true;
        const entries = await list();
        if (!valid(current)) return;
        pending = undefined;
        if (imported.imported) setDeadline(wall, monotonic);
        publish({ phase: "unlocked", entries, imported });
      } catch (reason) {
        if (!valid(current)) return;
        if (!confirmed && reason === "invalid") {
          pending = undefined;
          publish({ phase: "unlocked", entries: state.entries, imported: "invalid" });
        } else {
          if (!confirmed && reason === "expired") pending = undefined;
          reset(reason === "expired" ? reason : "unavailable");
        }
      }
    },
    async fill(
      target: SigninEntry,
      destination: { tab: string; document: string; origin: string },
      field: string,
    ): Promise<ContactFillResult> {
      if (section === "signins" && field !== "username" && field !== "current-password") return "cancelled";
      if (filling || state.phase !== "unlocked" || !valid(generation)) return "cancelled";
      if (target.origin !== destination.origin || !hasSigninRevision(state.entries, target))
        return "conflict";
      const current = generation;
      filling = true;
      try {
        const result = await call("fill", {
          ...destination,
          id: target.id,
          revision: target.revision,
          field,
        });
        if (!valid(current)) return "cancelled";
        return record(result).ok === true ? "filled" : "unavailable";
      } catch (reason) {
        if (!valid(current)) return "cancelled";
        if (reason === "expired") {
          reset("expired");
          return "expired";
        }
        return reason === "conflict" || reason === "missing" ? reason : "unavailable";
      } finally {
        filling = false;
      }
    },
    change(
      change:
        | { kind: "save"; credentials: VaultFields; target?: SigninEntry }
        | {
            kind: "delete";
            target: SigninEntry;
          },
    ) {
      if (state.phase !== "unlocked" || state.pending || !valid(generation)) return;
      const { target } = change;
      if (target && !hasSigninRevision(state.entries, target)) {
        publish({ ...state, problem: "conflict" });
        return;
      }
      const current = ++generation;
      const reference: Record<string, string> = target ? { id: target.id, revision: target.revision } : {};
      const wall = Date.now();
      const monotonic = performance.now();
      const op = change.kind === "delete" ? "delete" : target ? "update" : "create";
      pending =
        op === "update" && target
          ? { kind: "replacement", id: target.id, revision: target.revision }
          : { kind: "change" };
      publish({ phase: "unlocked", entries: state.entries, pending: true });
      const input = change.kind === "delete" ? reference : { ...reference, ...change.credentials };
      return applyChange(current, op, target?.id, wall, monotonic, call(op, input));
    },
  };
}
