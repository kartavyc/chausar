import type { NoticeLine, Workspace } from "@/contracts";
import type { Engine } from "@/engine";
import type { Server } from "@/engine/servers";
import {
  accessibleChat,
  browserTakeovers,
  fingerprint,
  joinedClick,
  joinedDestination,
  noticeOrigin,
  noticeWorkspace,
} from "./joined-notice-access";
import { destination } from "./notice-destination";

type Legacy = Pick<NoticeLine, "key" | "kind" | "at"> & {
  workspace_id: string;
  revision: string;
  revisions?: string[];
  to?: string;
};
type Receipt =
  | { source: "local"; workspace: string; id: string; briefing: boolean }
  | { source: "joined"; origin: string; workspace: string; scope: string; id: string }
  | { source: "computer" }
  | { source: "unavailable" };
export type Click = Legacy | Receipt;

export function clickFor(workspace_id: string, n: NoticeLine): Legacy {
  return {
    workspace_id,
    key: n.key,
    kind: n.kind,
    revision: n.things[0] ?? "",
    at: n.at,
    revisions: [...n.things],
    to: destination(n),
  };
}

const opaque = (s: unknown) => typeof s === "string" && /^[0-9a-f]{64}$/.test(s);
export function isClick(value: unknown): value is Click {
  if (!value || typeof value !== "object") return false;
  const c = value as Record<string, unknown>;
  if ("source" in c) {
    if (c.source === "unavailable" || c.source === "computer") return true;
    if (!opaque(c.workspace) || !opaque(c.id)) return false;
    if (c.source === "local") return typeof c.briefing === "boolean";
    return c.source === "joined" && opaque(c.origin) && joinedClick(c);
  }
  return (
    typeof c.workspace_id === "string" &&
    typeof c.kind === "string" &&
    typeof c.key === "string" &&
    typeof c.revision === "string" &&
    Number.isSafeInteger(c.at)
  );
}

// Never probe a different server. Match saved credentials in memory, without
// disclosing the originating server or selecting between separate logins.
export async function sourceServer(target: Receipt, saved: Server[], local: Engine["link"]) {
  if (target.source === "unavailable") return;
  const matches = await Promise.all(
    saved.map(async (s) =>
      target.source === "joined"
        ? (await noticeOrigin(s)) === target.origin
        : s.url === local.url && s.token === local.token,
    ),
  );
  const found = saved.filter((_, i) => matches[i]);
  return found.length === 1 ? found[0] : undefined;
}

export const noticeId = (n: NoticeLine) => fingerprint(["notice", n.kind, n.key, n.at, n.things, n.path]);

type Read = {
  engine: Pick<Engine, "call" | "link">;
  signal: AbortSignal;
  active: () => boolean;
  local: boolean;
  desktop: boolean;
};

export async function resolveNotice(target: Click, { engine, signal, active, local, desktop }: Read) {
  const valid = () => !signal.aborted && active();
  if (!valid()) return;
  if ("source" in target) {
    if (!desktop || target.source === "unavailable") return;
    if (target.source === "joined") {
      if ((await noticeOrigin(engine.link)) !== target.origin || !valid()) return;
    } else if (!local) return;
  }
  const spaces = await engine.call("workspaces.list", {}, { signal });
  if (!valid()) return;
  const matches = await Promise.all(
    spaces.map(
      async (w) =>
        w.state === "active" &&
        ("source" in target
          ? target.source !== "computer" && target.workspace === (await noticeWorkspace(w))
          : w.id === target.workspace_id),
    ),
  );
  if (!valid()) return;
  const [space, duplicate] = spaces.filter((_, i) => matches[i]);
  if (!space || duplicate) return;
  const path = await checkTarget(target, space, { engine, signal, active: valid, local, desktop });
  if (path && valid()) return { spaces, workspace: space.id, path };
}

async function checkTarget(target: Click, space: Workspace, read: Read) {
  const { engine, signal, active, desktop, local } = read;
  const ws = space.id;
  const options = { workspace: ws, signal };
  if ("source" in target && target.source === "joined") {
    return joinedDestination(
      { engine, signal, active, local, workspace: space, hindi: space.language === "hi" },
      target,
    );
  }
  if (desktop) {
    if (!local) return;
    const me = await engine.call("people.me", {}, options);
    if (!active() || !me.host_owner) return;
  }
  // Briefings are consumed at delivery. They can only open Home.
  if ("source" in target ? target.source === "local" && target.briefing : target.kind === "briefing")
    return "/";
  const list = await engine.call("notices.list", {}, options);
  if (!active() || list.workspace_id !== ws || list.quiet !== false) return;
  const lines =
    !desktop && !("source" in target) && target.kind === "takeover"
      ? await browserTakeovers(engine, options)
      : list.list.filter((line) => line.kind !== "takeover");
  const matches = await Promise.all(
    lines.map(async (n) =>
      "source" in target
        ? target.source === "local" && target.id === (await noticeId(n))
        : n.key === target.key &&
          n.kind === target.kind &&
          n.at === target.at &&
          n.things[0] === target.revision &&
          (target.revisions
            ? JSON.stringify(n.things) === JSON.stringify(target.revisions) && target.to === destination(n)
            : n.things.length === 1),
    ),
  );
  const [fresh, duplicate] = lines.filter((_, i) => matches[i]);
  if (!active() || !fresh || duplicate) return;
  const to = destination(fresh);
  const room = to && /^\/chat\/([a-zA-Z0-9_-]+)$/.exec(to)?.[1];
  if (room) {
    const chat = await engine.call("conversations.get", { id: room }, options);
    if (!active() || !accessibleChat(chat, room, ws)) return;
  }
  return to;
}
