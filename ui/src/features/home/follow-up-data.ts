import type { Me, Workspace } from "@/contracts";
import type { Engine, Input, OpName, Output } from "@/engine";
import { workspaceName } from "@/engine/workspace-name";
import { agentNoticesMuted } from "@/features/agents/member-notice-access";
import { agentName, cleanText } from "@/features/agents/names";
import { chatAlertState } from "@/features/chat/chat-alert-state";
import { mailChannel } from "@/features/inbox/check-sent";
import { t } from "@/i18n";
import {
  type Decision,
  type Item,
  type Options,
  type Row,
  type Source,
  type Space,
  type Topic,
  reader,
} from "./follow-up-model";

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

type DecisionState = {
  scope: string;
  day: number;
  name: string;
  zone: string;
  created_at: number;
  decisions: Decision[];
};
type DecisionInput = {
  id: string;
  connection?: string;
  topic: Topic;
  scope: string;
  day: number;
  revision: string;
  expected: string | null;
  action: "snooze" | "close";
};

// Typed here until the assembled engine's contracts are regenerated.
type DecisionOps = {
  "follow_ups.state": { input: { refs: string[] }; output: DecisionState };
  "follow_ups.decide": { input: DecisionInput; output: Decision };
};
// The relay chooses the destination by a saved server ID. Never take an
// operation, workspace or route from a suggestion's title or message.
type Op =
  | "people.me"
  | "workspaces.list"
  | "agents.list"
  | "conversations.list"
  | "conversations.get"
  | "connections.list"
  | "inbox.threads"
  | "calendar.calendars"
  | "calendar.events"
  | "notices.list";
type SourceCall = {
  <N extends Op>(op: N, input: Input<N>, workspace?: string): Promise<Output<N>>;
  <N extends keyof DecisionOps>(
    op: N,
    input: DecisionOps[N]["input"],
    workspace: string,
  ): Promise<DecisionOps[N]["output"]>;
};

function at(engine: Engine, server: Source, signal: AbortSignal): SourceCall {
  const call = async (op: Op | keyof DecisionOps, input: unknown, workspace?: string) => {
    if (!server.available || signal.aborted) throw new Error();
    if (!server.remote) return engine.call(op as OpName, input as never, { workspace, signal });
    return engine.call("servers.call", { id: server.remote, op, input, workspace }, { signal });
  };
  return call as SourceCall;
}

// Only opaque references and review fingerprints leave this view.
async function opaque(parts: unknown[]) {
  const bytes = new TextEncoder().encode(JSON.stringify(parts));
  const hash = await crypto.subtle.digest("SHA-256", bytes);
  return Array.from(new Uint8Array(hash), (b) => b.toString(16).padStart(2, "0")).join("");
}

async function readSpace(
  call: SourceCall,
  server: Source,
  me: Me,
  ws: Workspace,
  spaces: Workspace[],
  options: Options | undefined,
  now: number,
) {
  const may = (op: Op | keyof DecisionOps) =>
    me.role === "owner" || (me.may as string[] | undefined)?.includes(op);
  const scope = [server.id, reader(me), ws.id, ws.created_at];
  new Intl.DateTimeFormat("en", { timeZone: ws.timezone });
  const space: Space = {
    server,
    workspace: ws.id,
    name: cleanText(workspaceName(ws, spaces)),
    zone: ws.timezone,
    key: JSON.stringify(scope),
    excluded: options?.excluded,
    items: [],
    contributors: [],
    decisions: [],
  };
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
      const ref = ["chat", c.id, c.created_at, c.last_at, c.agent_ids];
      space.items.push({
        topic: topic ?? "unread",
        title,
        at: c.last_at,
        muted: c.agent_ids.some((id) => agentNoticesMuted(active.get(id))),
        historyOnly: !topic,
        ref: await opaque(ref),
        source: await opaque(["chat", c.id, c.created_at]),
        evidence: { id: c.id, revision: await opaque([ref, c.title, c.updated_at, c.pinned]) },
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
          row.channel !== a.connector
        )
          continue;
        const ref = ["mail", a.id, a.created_at, a.account?.id, row.id, row.last_message_at];
        space.items.push({
          topic: "reply",
          title: cleanText(row.subject || row.person_name) || t("Email"),
          at: row.last_message_at,
          historyOnly: row.preview_direction !== "in",
          ref: await opaque(ref),
          source: await opaque(["mail", a.id, a.created_at, a.account?.id, row.id, row.created_at]),
          evidence: {
            id: row.id,
            connection: a.id,
            revision: await opaque([ref, row.subject, row.person_name, row.updated_at]),
          },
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
      const calendar = calendars.find((c) => c.id === event.calendar_id);
      const ref = ["calendar", event.calendar_id, event.id, event.start_at, event.end_at];
      space.items.push({
        topic: "meeting",
        title: cleanText(event.title) || t("Meeting"),
        at: event.start_at,
        ends: event.end_at,
        ref: await opaque(ref),
        source: await opaque(["calendar", event.calendar_id, event.id]),
        evidence: {
          id: event.id,
          revision: await opaque([
            ref,
            event.title,
            calendar?.connection_id,
            event.external_id,
            event.origin,
          ]),
        },
      });
    }
  };
  await Promise.all([readChats(), readMail(), readEvents()]);
  if (options && space.items.length && may("follow_ups.state")) {
    const state = await call("follow_ups.state", { refs: space.items.map((item) => item.ref) }, ws.id);
    if (state.name !== ws.name || state.zone !== ws.timezone || state.created_at !== ws.created_at)
      throw new Error();
    space.decisions = state.decisions;
    if (may("follow_ups.decide")) space.review = { scope: state.scope, day: state.day };
  }
  return space;
}

export async function readServer(
  engine: Engine,
  server: Source,
  who: string,
  options: Options | undefined,
  signal: AbortSignal,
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
    // A scoped member may have different grants in different workspaces.
    const person = me.role === "owner" ? me : await call("people.me", {}, ws.id);
    if (reader(person) !== reader(me)) throw new Error();
    const space = await readSpace(call, server, person, ws, spaces, options, now);
    if (person.role !== "owner") {
      const latest = await call("people.me", {}, ws.id);
      if (
        reader(latest) !== reader(person) ||
        JSON.stringify(latest.agents) !== JSON.stringify(person.agents)
      )
        throw new Error();
    }
    result.push(space);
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
  snooze: boolean,
  signal: AbortSignal,
  current: () => boolean,
) {
  const { server, workspace, review } = row.space;
  const { item } = row;
  if (!review || !item.evidence || !current() || signal.aborted) throw new Error();
  if (reader(await engine.call("people.me", {}, { signal })) !== who) throw new Error();
  if (server.remote) {
    const list = await serversFor(engine, true, "", signal);
    if (!list.some((s) => s.available && s.id === server.id && s.name === server.name)) throw new Error();
  }
  if (!current() || signal.aborted) throw new Error();
  const decision = await at(engine, server, signal)(
    "follow_ups.decide",
    {
      ...item.evidence,
      ...review,
      topic: item.topic,
      expected: row.space.decisions.find((d) => d.ref === item.ref)?.id ?? null,
      action: snooze ? "snooze" : "close",
    },
    workspace,
  );
  if (
    !current() ||
    signal.aborted ||
    decision.ref !== item.ref ||
    decision.topic !== item.topic ||
    decision.source !== item.source ||
    (decision.until !== null) !== snooze
  )
    throw new Error();
}

export async function mayAlert(engine: Engine, space: Space, item: Item, signal: AbortSignal) {
  const call = at(engine, space.server, signal);
  const answer = await call("notices.list", {}, space.workspace);
  if (answer.workspace_id !== space.workspace || answer.quiet !== false) return false;
  if (item.topic !== "unread" && item.topic !== "pinned") return true;
  if (!item.evidence) return false;
  const id = item.evidence.id;
  const chat = await call("conversations.get", { id }, space.workspace);
  return (
    chat.workspace_id === space.workspace &&
    chat.id === id &&
    chat.state === "open" &&
    chatAlertState(chat.alerts_paused_until) === "usual"
  );
}
