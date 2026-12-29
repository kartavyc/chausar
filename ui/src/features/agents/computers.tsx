import { ChevronDown, ChevronRight, Laptop, MessageSquare, Server as ServerIcon } from "lucide-react";
import { createContext, use, useLayoutEffect, useRef, useState } from "react";
import type { Agent, Me, Workspace } from "@/contracts";
import {
  EngineProvider,
  WorkspaceScope,
  useCurrentServer,
  useEngine,
  useHasAll,
  useOp,
  useOperations,
  useStatus,
  useWorkspace,
} from "@/engine";
import { type Server, servers } from "@/engine/servers";
import { workspaceName } from "@/engine/workspace-name";
import { t } from "@/i18n";
import { usePlace } from "@/shell/router";
import { Avatar, Button, Spinner, Waiting, Keys, cx } from "@/kit";
import { ComputerBadges } from "./computer-rail";
import { ComputerPicker } from "./computer-picker";
import { agentName, cleanName } from "./names";
import { identityColour } from "./use-agents";
import {
  useComputerBindings,
  locationName,
  local,
  switchComputer,
  type ComputerBinding,
} from "./computer-keys";
import { openComputerChat, useCorrectComputer } from "./open-computer";

const Source = createContext<{ server: Server; workspace: string } | null>(null);
const chatOps = [
  "agents.list",
  "conversations.create",
  "conversations.get",
  "messages.list",
  "messages.send",
] as const;
const access = (me: Me, op: string) => me.role === "owner" || !me.may || me.may.includes(op);
const valid = (w: Workspace, me: Me) =>
  w.state === "active" && (!me.workspaces || me.workspaces.includes(w.id));
// Only an expired chat needs a picker in the page. All other desktop
// pages share the same switcher, including setup from the Agents screen.
export function useComputers({ chat = false, onlyWhenLinked = false } = {}) {
  const all = useComputerBindings();
  const correct = useCorrectComputer();
  // A linked local chat can also request only linked computers. Its chooser
  // already lives in the shell. Only a failed address needs in-page recovery.
  return chat && !correct && onlyWhenLinked && all.length > 1 ? <Computers all={all} /> : null;
}

export function ComputerSwitcher({ rail }: { rail: boolean }) {
  const all = useComputerBindings();
  const { path, query } = usePlace();
  const correct = useCorrectComputer();
  // An expired address offers the chooser inside the recovery page.
  if (
    !correct &&
    (path === "/chat" || path.startsWith("/chat/")) &&
    !query.get("computer")?.startsWith("result-")
  )
    return null;
  if (all.length < 2 && path !== "/agents") return null;
  return <Computers key={path + "?" + query.get("computer")} rail={rail} all={all} />;
}

function Computers({ rail = false, all }: { rail?: boolean; all: ComputerBinding[] }) {
  const here = useCurrentServer();
  const current = useWorkspace();
  const [busy, pending] = useState(false);
  const name = locationName(here);
  const unread = use(ComputerBadges);
  return (
    <ComputerPicker
      busy={busy}
      local={local(here)}
      name={name}
      rail={rail}
      unread={all.some(({ server }) => unread.has(server))}
    >
      {all.length > 1
        ? (close) => (
            <Source value={{ server: here, workspace: current.id }}>
              <div className="divide-y divide-line">
                {all.map(({ server: s, combo }) => (
                  <Host
                    key={s.id}
                    close={close}
                    server={s}
                    combo={combo}
                    current={s.id === here.id ? current.id : undefined}
                    busy={busy}
                    pending={pending}
                  />
                ))}
              </div>
            </Source>
          )
        : undefined}
    </ComputerPicker>
  );
}

type Busy = { busy: boolean; pending: (v: boolean) => void };
function Host({
  server,
  current,
  busy,
  pending,
  combo,
  close,
}: { close: () => void; server: Server; current?: string; combo?: string } & Busy) {
  const from = use(Source);
  const [chosen, expand] = useState(current ? server : null);
  const open = chosen === server;
  const unread = use(ComputerBadges).has(server);
  const Device = local(server) ? Laptop : ServerIcon;
  const Arrow = open ? ChevronDown : ChevronRight;
  const contents = <Computer current={current} busy={busy} pending={pending} />;
  return (
    <section className="py-1" aria-label={locationName(server)}>
      <div className="flex items-center gap-1">
        <button
          type="button"
          aria-expanded={open}
          disabled={busy}
          onClick={() => expand(open ? null : server)}
          className="flex min-w-0 flex-1 items-center gap-2 rounded-md p-2 text-left hover:bg-hover"
        >
          <Arrow size={15} aria-hidden className="shrink-0" />
          <Device size={17} aria-hidden className="shrink-0" />
          <bdi className="min-w-0 truncate font-semibold" title={locationName(server)}>
            {locationName(server)}
          </bdi>
        </button>
        {unread && (
          <span className="size-2 shrink-0 rounded-full bg-accent-text" title={t("Unread messages")}>
            <span className="sr-only">{t("Unread messages")}</span>
          </span>
        )}
        {current || !from ? (
          combo && <Keys className="shrink-0 px-2" combo={combo} />
        ) : (
          <Button
            kind="ghost"
            size="sm"
            aria-label={t("Switch to {host}", { host: locationName(server) })}
            disabled={busy}
            onClick={() => {
              close();
              switchComputer(from.server, server);
            }}
          >
            {t("Switch")}
            {combo && <Keys className="touch:hidden" combo={combo} />}
          </Button>
        )}
      </div>
      {open &&
        (current ? (
          contents
        ) : (
          <EngineProvider server={server} key={server.id}>
            {contents}
          </EngineProvider>
        ))}
    </section>
  );
}

function Computer({ current, busy, pending }: { current?: string } & Busy) {
  const engine = useEngine();
  const status = useStatus();
  const ops = useOperations();
  const me = useOp("people.me", {}, { topics: ["devices"] });
  const spaces = useOp("workspaces.list", {}, { topics: ["devices"] });
  if (status.state === "denied")
    return (
      <p role="alert" className="p-3 text-sm">
        {status.incompatible
          ? status.message
          : t("This device no longer has access. Check the invitation on that computer.")}
      </p>
    );
  if (status.state === "connecting")
    return (
      <div className="flex items-center gap-2 p-3 text-sm">
        {!status.paused && <Spinner />}
        {status.paused ? t("Automatic retries paused") : t("Connecting to {name}", { name: engine.link.url })}
        <Button size="sm" onClick={engine.retryNow}>
          {t("Try now")}
        </Button>
      </div>
    );
  if (ops.error || spaces.error || me.error)
    return (
      <p role="alert" className="p-3 text-sm">
        {t("Agents aren’t available on this computer.")}
      </p>
    );
  if (
    ops.data &&
    (!ops.data.has("agents.list") || !ops.data.has("people.me") || !ops.data.has("workspaces.list"))
  )
    return <p className="p-3 text-sm">{t("Agents aren’t available on this computer.")}</p>;
  if (!me.data || !spaces.data || me.isFetching || spaces.isFetching) return <Waiting rows={1} />;
  const device = me.data;
  if (!access(device, "agents.list"))
    return <p className="p-3 text-sm">{t("This device can’t view agents here.")}</p>;
  const active = spaces.data.filter((w) => valid(w, device));
  if (!active.length) return <p className="p-3 text-sm">{t("No workspaces available")}</p>;
  return (
    <div className="pb-1 pl-4">
      {active.map((w) => (
        <WorkspaceScope key={w.id} workspace={w}>
          <Team
            initial={current ? w.id === current : active.length === 1}
            name={workspaceName(w, active)}
            device={device}
            busy={busy}
            pending={pending}
          />
        </WorkspaceScope>
      ))}
    </div>
  );
}

function Team({
  initial,
  name,
  device,
  busy,
  pending,
}: { initial: boolean; name: string; device: Me } & Busy) {
  const [expanded, show] = useState(initial);
  const ws = useWorkspace();
  const q = useOp(
    "agents.list",
    {},
    { enabled: expanded, topics: ["devices", "runs", "messages", "conversations"] },
  );
  const members = q.data?.filter((a) => a.workspace_id === ws.id && !a.hidden && a.state !== "archived");
  const can = useHasAll(chatOps) && chatOps.every((op) => access(device, op));
  const Arrow = expanded ? ChevronDown : ChevronRight;
  return (
    <section aria-label={name} className="py-1">
      <button
        type="button"
        aria-expanded={expanded}
        disabled={busy}
        className="flex w-full items-center gap-2 rounded-md px-2 py-1.5 text-left font-medium hover:bg-hover"
        onClick={() => show(!expanded)}
      >
        <Arrow aria-hidden size={15} className="shrink-0" />
        <bdi className="min-w-0 truncate">{name}</bdi>
      </button>
      {expanded &&
        (q.error ? (
          <p role="alert" className="p-3 text-sm">
            {t("Agents aren’t available on this computer.")}
          </p>
        ) : !members ? (
          <Waiting rows={1} />
        ) : !members.length ? (
          <p className="p-3 text-sm">{t("No agents to show in this workspace.")}</p>
        ) : (
          <div className="space-y-1 rounded-lg bg-inner p-2">
            <p className="px-2 pt-1 pb-2 text-sm text-fg2">
              {can
                ? t("Chats are visible to everyone with access to this workspace.")
                : t("Your access here doesn’t include starting chats.")}
            </p>
            {members.map((a) => (
              <Person key={a.id} a={a} device={device} mayChat={can} busy={busy} pending={pending} />
            ))}
          </div>
        ))}
    </section>
  );
}

function Person({ a, device, mayChat, busy, pending }: { a: Agent; device: Me; mayChat: boolean } & Busy) {
  const engine = useEngine();
  const server = useCurrentServer();
  const ws = useWorkspace();
  const from = use(Source);
  const latest = useHasAll(["conversations.list"]) && access(device, "conversations.list");
  const [problem, fail] = useState("");
  const [working, start] = useState<"new" | "latest">();
  const alive = useRef(false);
  const locking = useRef(false);
  useLayoutEffect(() => {
    alive.current = true;
    return () => {
      alive.current = false;
      if (locking.current) pending(false);
    };
  }, [engine, pending]);
  const chat = async (mode: "new" | "latest") => {
    if (!from || busy || locking.current) return;
    locking.current = true;
    pending(true);
    start(mode);
    fail("");
    const active = () =>
      alive.current &&
      engine.status.state === "online" &&
      servers.get().servers.some((s) => s.url === server.url && s.token === server.token);
    let creating = false;
    try {
      const me = await engine.call("people.me", {});
      const spaces = await engine.call("workspaces.list", {});
      if (
        !active() ||
        me.device_id !== device.device_id ||
        me.role !== device.role ||
        !chatOps.every((op) => access(me, op)) ||
        !spaces.some((w) => valid(w, me) && w.id === ws.id && w.name === ws.name)
      )
        throw Error();
      const team = await engine.call("agents.list", {}, { workspace: ws.id });
      if (!active()) return;
      if (
        !team.some(
          (x) =>
            x.id === a.id &&
            x.workspace_id === ws.id &&
            !x.hidden &&
            x.state === "active" &&
            x.name === a.name,
        )
      ) {
        fail(t("The workspace or agent changed. Check the list and choose again."));
        return;
      }
      if (mode === "latest") {
        const recent = await engine.call(
          "conversations.list",
          { agent_id: a.id, limit: 100 },
          { workspace: ws.id },
        );
        if (!active()) return;
        const chat = recent
          .filter(
            (c) =>
              c.kind === "direct" &&
              c.agent_ids.length === 1 &&
              c.agent_ids[0] === a.id &&
              c.state === "open" &&
              c.workspace_id === ws.id,
          )
          .sort((x, y) => y.last_at - x.last_at)[0];
        if (!chat) {
          fail(t("No recent direct chat. Choose New chat to start one."));
          return;
        }
        const saved = await engine.call("conversations.get", { id: chat.id }, { workspace: ws.id });
        if (!active()) return;
        if (
          saved.id !== chat.id ||
          saved.workspace_id !== ws.id ||
          saved.kind !== "direct" ||
          saved.agent_ids.length !== 1 ||
          saved.agent_ids[0] !== a.id ||
          saved.state !== "open" ||
          !openComputerChat(from, server, ws.id, saved.id)
        )
          throw Error();
        return;
      }
      creating = true;
      const result = await engine.call("conversations.create", { agent_ids: [a.id] }, { workspace: ws.id });
      if (!active()) return;
      if (
        result.workspace_id !== ws.id ||
        result.kind !== "direct" ||
        result.agent_ids.length !== 1 ||
        result.agent_ids[0] !== a.id ||
        result.state !== "open" ||
        !openComputerChat(from, server, ws.id, result.id)
      )
        throw Error();
    } catch {
      if (alive.current)
        fail(
          creating
            ? t("Check the chats on that computer before starting another one.")
            : t("No messages sent. Check the connection and try again."),
        );
    } finally {
      locking.current = false;
      if (alive.current) {
        pending(false);
        start(undefined);
      }
    }
  };
  const paused = a.state === "paused";
  const name = agentName(a);
  return (
    <div className="rounded-md bg-surface px-2 py-2">
      <div className="flex flex-wrap items-center gap-2">
        <Avatar name={name} size={30} color={a.avatar?.color || identityColour(a.id)} />
        <span className="min-w-0 flex-1 basis-24">
          <span className="flex items-center gap-1.5">
            <bdi className="truncate font-medium">{name}</bdi>
            {a.unread > 0 && (
              <span
                className="shrink-0 rounded-full bg-accent-soft px-1.5 text-xs font-medium tabular-nums text-accent-text"
                aria-label={t("{n} unread", { n: a.unread })}
              >
                {a.unread}
              </span>
            )}
          </span>
          <span
            className={cx(
              "block truncate text-sm",
              a.activity === "working" ? "text-accent-text" : "text-fg2",
            )}
          >
            {paused
              ? t("Paused")
              : a.activity === "working"
                ? t("Working")
                : a.activity === "waiting"
                  ? t("Waiting")
                  : t("Idle")}
            {!a.lead && a.role && (
              <>
                {" "}
                · <bdi>{cleanName(a.role)}</bdi>
              </>
            )}
          </span>
        </span>
        {mayChat && !paused && (
          <div className="ml-auto flex flex-wrap gap-1">
            {latest && (
              <Button
                size="sm"
                kind="ghost"
                disabled={busy && working !== "latest"}
                busy={working === "latest"}
                aria-label={t("Open latest chat with {name}", { name })}
                onClick={() => chat("latest")}
              >
                {t("Latest")}
              </Button>
            )}
            <Button
              size="sm"
              icon={MessageSquare}
              busy={working === "new"}
              disabled={busy && working !== "new"}
              aria-label={t("Start a chat with {name}", { name })}
              onClick={() => chat("new")}
            >
              {t("New chat")}
            </Button>
          </div>
        )}
      </div>
      {problem && (
        <p role="alert" className="my-1 text-sm text-fail">
          {problem}
        </p>
      )}
    </div>
  );
}
