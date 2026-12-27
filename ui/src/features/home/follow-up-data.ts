import type { Me, Workspace } from "@/contracts";
import type { Engine, Input, Output } from "@/engine";
import { workspaceName } from "@/engine/workspace-name";
import { agentName, cleanText } from "@/features/agents/names";
import { mailChannel } from "@/features/inbox/check-sent";
import { t } from "@/i18n";
import {
  type Decision,
  type Options,
  type Row,
  type Source,
  type Space,
  lists,
  reader,
  tomorrow,
} from "./follow-up-model";

// The relay chooses the destination by a saved server ID. Never take an
// operation, workspace or route from a suggestion's title or message.
type Op =
  | "people.me"
  | "workspaces.list"
  | "agents.list"
  | "conversations.list"
  | "connections.list"
  | "inbox.threads"
  | "calendar.calendars"
  | "calendar.events"
  | "notices.list"
  | "settings.get"
  | "settings.set";
function at(engine: Engine, server: Source, signal: AbortSignal) {
  return async <N extends Op>(op: N, input: Input<N>, workspace?: string): Promise<Output<N>> => {
    if (!server.available || signal.aborted) throw new Error();
    if (!server.remote) return engine.call(op, input, { workspace, signal });
    return (await engine.call(
      "servers.call",
      { id: server.remote, op, input, workspace },
      { signal },
    )) as Output<N>;
  };
}

export async function serversFor(engine: Engine, owner: boolean, name: string, signal: AbortSignal) {
  const local: Source = { id: engine.link.url, name: cleanText(name), available: true };
  if (!owner) return [local];
  const others = await engine.call("servers.list", {}, { signal });
  return [
    local,
    ...others
      .filter((s) => s.url !== engine.link.url)
      .map((s): Source => ({
        id: JSON.stringify([s.id, s.added_at]),
        remote: s.id,
        name: cleanText(s.name) + " · " + new URL(s.url).host,
        available: s.state === "answering",
      })),
  ];
}

// A server setting is machine-wide. Keep only opaque references, times
// and decisions there. The visible words always require a live source read.
async function opaque(parts: unknown[]) {
  const bytes = new TextEncoder().encode(JSON.stringify(parts));
  const hash = await crypto.subtle.digest("SHA-256", bytes);
  return Array.from(new Uint8Array(hash), (b) => b.toString(16).padStart(2, "0")).join("");
}

async function decisions(call: ReturnType<typeof at>, space: Space): Promise<Decision[]> {
  const data = space.local
    ? JSON.parse(localStorage.getItem(space.key) ?? "null")
    : await call("settings.get", { key: space.key }, space.workspace);
  if (data === null) return [];
  if (
    !Array.isArray(data) ||
    data.some(
      (d) =>
        !/^[a-f0-9]{64}$/.test(d.ref) ||
        !Number.isSafeInteger(d.at) ||
        !Number.isFinite(new Date(d.at).getTime()) ||
        (d.until !== null &&
          (!Number.isSafeInteger(d.until) || !Number.isFinite(new Date(d.until).getTime()))),
    )
  )
    throw new Error();
  return data.map(({ ref, at, until }) => ({ ref, at, until }));
}

async function readSpace(
  call: ReturnType<typeof at>,
  server: Source,
  me: Me,
  ws: Workspace,
  spaces: Workspace[],
  options: Options | undefined,
  now: number,
) {
  const may = (op: Op) => me.role === "owner" || me.may?.includes(op);
  const local = me.role !== "owner";
  const scope = [server.id, reader(me), ws.id, ws.created_at];
  new Intl.DateTimeFormat("en", { timeZone: ws.timezone });
  const space: Space = {
    server,
    workspace: ws.id,
    name: cleanText(workspaceName(ws, spaces)),
    zone: ws.timezone,
    local,
    key: "chausar.follow-ups." + (await opaque(scope.slice(1))),
    items: [],
    contributors: [],
    decisions: [],
  };
  // Device-only decisions have no server database to separate them.
  if (local) space.key += "." + (await opaque([server.id]));
  const enabled = (key: string) => !options?.excluded.includes(key);
  function include(kind: string, id: string, label: string) {
    const key = JSON.stringify([...scope, kind, id]);
    space.contributors.push({ id: key, label: cleanText(label) });
    return enabled(key);
  }
  const readChats = async () => {
    if (!may("agents.list") || !may("conversations.list") || !(enabled("pinned") || enabled("unread")))
      return;
    const [agents, chats] = await Promise.all([
      call("agents.list", {}, ws.id),
      call("conversations.list", { limit: 100 }, ws.id),
    ]);
    const active = new Map(
      agents
        .filter((a) => a.workspace_id === ws.id && a.state === "active" && !a.hidden)
        .map((a) => [a.id, a]),
    );
    const selected = new Set(
      [...active.values()]
        .filter((a) => include("agent", a.id, t("Agent · {name}", { name: agentName(a) })))
        .map((a) => a.id),
    );
    for (const c of chats) {
      if (
        c.workspace_id !== ws.id ||
        c.state !== "open" ||
        !c.agent_ids.length ||
        c.agent_ids.some((id) => !active.has(id))
      )
        continue;
      const title = cleanText(c.title) || t("Untitled chat");
      if (
        !include("chat", c.id, t("Chat · {name}", { name: title })) ||
        !options ||
        c.agent_ids.some((id) => !selected.has(id))
      )
        continue;
      const topic =
        c.pinned && enabled("pinned") ? "pinned" : c.unread > 0 && enabled("unread") ? "unread" : null;
      if (topic)
        space.items.push({
          topic,
          title,
          at: c.last_at,
          muted: c.agent_ids.some((id) => active.get(id)?.notify === "nothing"),
          ref: await opaque(["chat", c.id, c.created_at, c.last_at, c.agent_ids]),
        });
    }
  };
  const ready =
    may("connections.list") && (enabled("reply") || enabled("meeting"))
      ? (await call("connections.list", {}, ws.id)).filter(
          (a) => a.workspace_id === ws.id && a.state === "ready" && !a.orphaned,
        )
      : [];
  const readMail = async () => {
    if (!enabled("reply") || !may("inbox.threads") || !may("connections.list")) return;
    for (const a of ready) {
      if (!mailChannel(a.connector)) continue;
      if (!include("mail", a.id, t("Mail · {name}", { name: a.label })) || !options) continue;
      const threads = await call("inbox.threads", { connection_id: a.id, state: "open", limit: 100 }, ws.id);
      for (const row of threads) {
        if (
          row.workspace_id !== ws.id ||
          row.connection_id !== a.id ||
          row.state !== "open" ||
          row.opted_out ||
          row.group_chat ||
          row.preview_direction !== "in" ||
          row.channel !== a.connector
        )
          continue;
        space.items.push({
          topic: "reply",
          title: cleanText(row.subject || row.person_name) || t("Email"),
          at: row.last_message_at,
          ref: await opaque(["mail", a.id, a.created_at, a.account?.id, row.id, row.last_message_at]),
        });
      }
    }
  };
  const readEvents = async () => {
    if (!enabled("meeting") || !may("calendar.calendars") || !may("calendar.events")) return;
    const calendars = await call("calendar.calendars", {}, ws.id);
    const calendar_ids = calendars
      .filter((c) => !c.connection_id || ready.some((a) => a.id === c.connection_id))
      .filter((c) => include("calendar", c.id, t("Calendar · {name}", { name: c.name })))
      .map((c) => c.id);
    if (!calendar_ids.length || !options) return;
    const events = await call(
      "calendar.events",
      { calendar_ids, from: now - 30 * 86400000, to: now + 2 * 86400000 },
      ws.id,
    );
    for (const event of events) {
      if (event.state !== "scheduled" || !calendar_ids.includes(event.calendar_id)) continue;
      space.items.push({
        topic: "meeting",
        title: cleanText(event.title) || t("Meeting"),
        at: event.start_at,
        ends: event.end_at,
        ref: await opaque(["calendar", event.calendar_id, event.id, event.start_at, event.end_at]),
      });
    }
  };
  await Promise.all([readChats(), readMail(), readEvents()]);
  if (options && space.items.length) space.decisions = await decisions(call, space);
  return space;
}

export async function readServer(
  engine: Engine,
  server: Source,
  who: string,
  options: Options | undefined,
  signal: AbortSignal,
  only?: string,
) {
  const call = at(engine, server, signal);
  const me = await call("people.me", {});
  if (!server.remote && reader(me) !== who) throw new Error();
  const spaces = (await call("workspaces.list", {})).filter(
    (w) => w.state === "active" && (!me.workspaces || me.workspaces.includes(w.id)),
  );
  const now = Date.now();
  const result: Space[] = [];
  for (const ws of spaces) {
    if (only && only !== ws.id) continue;
    result.push(await readSpace(call, server, me, ws, spaces, options, now));
  }
  // Access may narrow during the reads, including on a remote engine
  // whose device events this window cannot receive.
  if (me.role !== "owner") {
    const latest = await call("people.me", {});
    if (
      reader(latest) !== reader(me) ||
      result.some((s) => latest.workspaces && !latest.workspaces.includes(s.workspace))
    )
      throw new Error();
  }
  return result;
}

export async function decide(
  engine: Engine,
  who: string,
  row: Row,
  options: Options,
  snooze: boolean,
  signal: AbortSignal,
  current: () => boolean,
) {
  const { server, workspace } = row.space;
  const check = async () => {
    if (!current() || reader(await engine.call("people.me", {}, { signal })) !== who) throw new Error();
    if (server.remote) {
      const list = await serversFor(engine, true, "", signal);
      if (!list.some((s) => s.available && s.id === server.id && s.name === server.name)) throw new Error();
    }
  };
  await check();
  const [space] = await readServer(engine, server, who, options, signal, workspace);
  const now = Date.now();
  if (
    !space ||
    space.key !== row.space.key ||
    space.name !== row.space.name ||
    space.zone !== row.space.zone ||
    !lists([space], now).today.some(
      (r) =>
        r.item.ref === row.item.ref && r.item.title === row.item.title && r.item.topic === row.item.topic,
    ) ||
    JSON.stringify(space.decisions) !== JSON.stringify(row.space.decisions)
  )
    throw new Error();
  await check();
  if (!current() || signal.aborted) throw new Error();
  const value = [
    { ref: row.item.ref, at: now, until: snooze ? tomorrow(space.zone, now) : null },
    ...space.decisions,
  ].slice(0, 256);
  if (space.local) localStorage.setItem(space.key, JSON.stringify(value));
  else await at(engine, server, signal)("settings.set", { key: space.key, value }, workspace);
}

export async function mayAlert(engine: Engine, space: Space, signal: AbortSignal) {
  const answer = await at(engine, space.server, signal)("notices.list", {}, space.workspace);
  return answer.workspace_id === space.workspace && answer.quiet === false;
}
