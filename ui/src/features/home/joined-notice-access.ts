import type { Conversation, NoticeLine, Workspace } from "@/contracts";
import type { Engine } from "@/engine";
import { takeoverNotices } from "./takeover-notices";
import { destination } from "./notice-destination";

const kinds = [
  "takeover",
  "routine_failed",
  "agent_done",
  "agent_help",
  "assigned",
  "needs_you",
  "enquiries",
  "watch",
] as const;
type Kind = (typeof kinds)[number];
type Entry = { id: string; things: string[]; kind: Kind };
export type JoinedSnapshot = {
  origin: string;
  workspace: string;
  scope: string;
  quiet: boolean;
  hindi: boolean;
  entries: Entry[];
};
type JoinedClick = { scope: string; id: string };
type WorkspaceIdentity = Pick<Workspace, "id" | "created_at">;

type Read = {
  engine: Pick<Engine, "call" | "link">;
  workspace: WorkspaceIdentity;
  hindi: boolean;
  local?: boolean;
  active: () => boolean;
  signal: AbortSignal;
};

export async function fingerprint(parts: unknown[]) {
  const hash = await crypto.subtle.digest("SHA-256", new TextEncoder().encode(JSON.stringify(parts)));
  return Array.from(new Uint8Array(hash), (b) => b.toString(16).padStart(2, "0")).join("");
}

export const noticeWorkspace = (w: WorkspaceIdentity) =>
  fingerprint(["notice-workspace", w.id, w.created_at]);
export const noticeOrigin = (link: Engine["link"]) => fingerprint(["notice-login", link.url, link.token]);

export function accessibleChat(chat: Conversation, room: string, ws: string) {
  return (
    chat.id === room &&
    chat.workspace_id === ws &&
    chat.state === "open" &&
    (!chat.channel_state || chat.channel_state === "open") &&
    chat.agent_access !== "none" &&
    (chat.alerts_paused_until == null ||
      (chat.alerts_paused_until > 0 && chat.alerts_paused_until <= Date.now()))
  );
}

function openable(line: NoticeLine): { kind: Kind; to: string } | null {
  const kind = kinds.find((kind) => kind === line.kind);
  const to = kind && destination(line);
  if (!kind || !to || !line.key || !Number.isSafeInteger(line.at) || !line.things.length) return null;
  return { kind, to };
}

// Use the live authenticated connection directly. A cached workspace, permission or notice list
// cannot authorize either a native alert or navigation after a click.
async function readJoined(
  { engine, workspace, hindi, active, signal, local = false }: Read,
  expected?: JoinedClick,
) {
  const valid = () => !signal.aborted && active();
  if (!valid()) return null;
  const ws = workspace.id;
  const options = { workspace: ws, signal };
  const [me, spaces] = await Promise.all([
    engine.call("people.me", {}, options),
    engine.call("workspaces.list", {}, { signal }),
  ]);
  // Owner devices have no member id. Bind their receipts to this exact
  // saved login so even a second owner on the same server cannot reuse one.
  const pairedOwner = !local && !me.host_owner && me.role === "owner" && !!engine.link.token;
  if (
    !valid() ||
    (local ? !me.host_owner : me.host_owner || (!me.device_id && !pairedOwner)) ||
    (me.workspaces && !me.workspaces.includes(ws)) ||
    (me.may && !me.may.includes("notices.list")) ||
    !spaces.some((w) => w.id === ws && w.created_at === workspace.created_at && w.state === "active")
  )
    return null;

  const scope = await fingerprint([
    "joined-notice-scope",
    engine.link.url,
    local ? "local-owner" : pairedOwner ? ["paired-owner", await noticeOrigin(engine.link)] : me.device_id,
    ws,
    workspace.created_at,
  ]);
  if (!valid() || (expected && expected.scope !== scope)) return null;
  // The local supervisor already owns all other alerts for this computer.
  const requests = local || pairedOwner ? await takeoverNotices(engine, options).catch(() => []) : [];
  if (!valid()) return null;
  if (local && !requests.length) return { scope, quiet: false, hindi, rows: [] };
  const snapshot = await engine.call("notices.list", { language: hindi ? "hi" : "en" }, options);
  if (!valid() || snapshot.workspace_id !== ws || typeof snapshot.quiet !== "boolean") return null;
  const lines = local ? requests : [...requests, ...snapshot.list.filter((line) => line.kind !== "takeover")];
  const rows = await Promise.all(
    lines
      .flatMap((line) => {
        const target = openable(line);
        return target ? [{ line, ...target }] : [];
      })
      .slice(0, 64)
      .map(async ({ line, kind, to }) => {
        const id = await fingerprint(["joined-notice", kind, line.key, line.at, line.things, to]);
        if (!valid() || (expected && expected.id !== id)) return null;
        const room = /^\/chat\/([a-zA-Z0-9_-]+)$/.exec(to)?.[1];
        if (room) {
          try {
            const chat = await engine.call("conversations.get", { id: room }, options);
            if (!accessibleChat(chat, room, ws)) return null;
          } catch (error) {
            if (expected) throw error;
            return null;
          }
        }
        if (!valid()) return null;
        if (expected) return { id, to, kind, things: [] };
        const things = await Promise.all(
          line.things.slice(0, 100).map((thing) => fingerprint([kind, thing])),
        );
        return { id, to, kind, things };
      }),
  );
  if (!valid()) return null;
  return { scope, quiet: snapshot.quiet, hindi, rows: rows.filter((row) => row !== null) };
}

export async function joinedSnapshot(read: Read): Promise<JoinedSnapshot | null> {
  const checked = await readJoined(read);
  if (!checked) return null;
  const { scope, quiet, hindi, rows } = checked;
  return {
    origin: await noticeOrigin(read.engine.link),
    workspace: await noticeWorkspace(read.workspace),
    scope,
    quiet,
    hindi,
    entries: rows.map(({ id, things, kind }) => ({ id, things, kind })),
  };
}

export function joinedClick(value: unknown): value is JoinedClick {
  if (!value || typeof value !== "object") return false;
  const { scope, id } = value as Partial<JoinedClick>;
  return (
    typeof scope === "string" &&
    /^[a-f0-9]{64}$/.test(scope) &&
    typeof id === "string" &&
    /^[a-f0-9]{64}$/.test(id)
  );
}

export async function joinedDestination(read: Read, click: JoinedClick): Promise<string | undefined> {
  const checked = await readJoined(read, click);
  if (checked?.quiet) return;
  return checked?.rows.find(({ id }) => id === click.id)?.to;
}

// Browser notifications have no native receipt. Rebuild them on click from
// the same owner-only reads, including chat access and the reader's mute.
export async function browserTakeovers(
  engine: Pick<Engine, "call">,
  options: { workspace: string; signal: AbortSignal },
) {
  const me = await engine.call("people.me", {}, options);
  if (me.role !== "owner" || (me.workspaces && !me.workspaces.includes(options.workspace))) return [];
  const requests = await takeoverNotices(engine, options);
  const visible = await Promise.all(
    requests.map(async (line) => {
      const id = line.path.slice("/chat/".length);
      const chat = await engine.call("conversations.get", { id }, options);
      return accessibleChat(chat, id, options.workspace);
    }),
  );
  return requests.filter((_, i) => visible[i]);
}
