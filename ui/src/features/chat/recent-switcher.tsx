import { Pin, Users } from "lucide-react";
import { useEffect, useEffectEvent, useId, useLayoutEffect, useRef, useState } from "react";
import type { Agent, Conversation } from "@/contracts";
import { useCurrentServer, useHasAll, useOp, useStatus, useWorkspace } from "@/engine";
import { cleanText, agentName } from "@/features/agents/names";
import { Face, useAgents } from "@/features/agents/use-agents";
import { t } from "@/i18n";
import { Dialog, ErrorNote, Waiting, comboOf, cx } from "@/kit";
import { useAsleep } from "@/shell/asleep";
import { useCommands } from "@/shell/commands";
import { useCan } from "@/shell/role";
import { go, usePlace } from "@/shell/router";
import { useDraftKey, useHasDraft } from "./drafts";
import { progress, progressLabel } from "./progress";
import { recentEvent } from "./shortcuts";

const needed = ["conversations.list", "conversations.get", "messages.list"] as const;
const limit = 20;
type Start = { step: 1 | -1; held: boolean };
type Selection = Start & { ids: string[]; selected: string | undefined; shown: boolean };

// Keep IDs only, per open window. Every title and status comes from the
// current workspace's own visible conversations, never a previous response.
export function RecentSwitcher() {
  const ws = useWorkspace();
  const server = useCurrentServer();
  const me = useOp("people.me", {});
  const has = useHasAll(needed);
  const can = useCan();
  const online = useStatus().state === "online";
  const reader = me.data;
  if (
    !has ||
    !reader ||
    me.error ||
    !needed.every(can) ||
    !online ||
    ws.state !== "active" ||
    (reader.workspaces && !reader.workspaces.includes(ws.id))
  )
    return null;
  return <Switch key={JSON.stringify([server.id, ws.id, reader.role, reader.device_id])} workspace={ws.id} />;
}

function Switch({ workspace }: { workspace: string }) {
  const { path } = usePlace();
  const current = /^\/chat\/(cnv_[^/]+)$/.exec(path)?.[1];
  const visited = useRef<string[]>([]);
  const [menu, render] = useState<Selection | null>(null);
  // Key-up may precede React's next render on a quick tap.
  const choosing = useRef<Selection | null>(null);
  const timer = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
  const commands = useCommands();
  const query = useOp(
    "conversations.list",
    {},
    { enabled: path === "/chat" || path.startsWith("/chat/") || !!menu, topics: ["messages", "runs"] },
  );
  const rows = (query.data ?? []).filter(
    (c) => c.workspace_id === workspace && c.state !== "archived" && (c.kind !== "work" || c.routine_run_id),
  );
  const byId = new Map(rows.map((c) => [c.id, c]));
  const seen = current && byId.has(current) ? current : undefined;
  useLayoutEffect(() => {
    if (seen) visited.current = [seen, ...visited.current.filter((id) => id !== seen)].slice(0, limit);
  }, [seen]);

  function set(next: Selection | null) {
    clearTimeout(timer.current);
    choosing.current = next;
    render(next);
  }
  function open(id?: string) {
    set(null);
    if (!id || query.error || !byId.has(id) || id === current) return;
    go("/chat/" + encodeURIComponent(id));
  }
  function start({ step, held }: Start) {
    const recent = rows.toSorted((a, b) => b.last_at - a.last_at).map((c) => c.id);
    const ids = [...new Set([...visited.current, ...recent])].filter((id) => byId.has(id)).slice(0, limit);
    const index = step === -1 ? ids.length - 1 : ids[0] === seen && ids.length > 1 ? 1 : 0;
    const delay = held && !!ids.length && !query.error;
    const next = { step, ids, selected: ids[index], held: delay, shown: !delay };
    set(next);
    if (delay) timer.current = setTimeout(() => set({ ...next, shown: true }), 200);
  }
  function move(delta: number) {
    const m = choosing.current;
    if (!m) return;
    const ids = m.ids.filter((id) => byId.has(id));
    if (!ids.length) return;
    const next = (ids.indexOf(m.selected ?? "") + delta + ids.length) % ids.length;
    set({ ...m, selected: ids[next], shown: true });
  }
  const begin = useEffectEvent((e: Event) => start((e as CustomEvent<Start>).detail));
  const down = useEffectEvent((e: KeyboardEvent) => {
    const m = choosing.current;
    if (!m || e.defaultPrevented || e.isComposing) return;
    const match = commands.find((c) => c.shortcut === comboOf(e));
    if (e.key === "Escape") set(null);
    else if (match?.id === "chat.recent" || match?.id === "chat.recentReverse") {
      if (!e.repeat) move(match.id === "chat.recent" ? 1 : -1);
    } else if (!e.metaKey && !e.altKey && (e.key === "ArrowDown" || e.key === "ArrowUp"))
      move(e.key === "ArrowDown" ? 1 : -1);
    else if (
      e.key === "Enter" &&
      m.selected &&
      (!m.shown || (e.target instanceof Element && e.target.closest('[role="listbox"]')))
    )
      open(m.selected);
    else return;
    e.preventDefault();
    e.stopPropagation();
  });
  const up = useEffectEvent((e: KeyboardEvent) => {
    if (e.key === "Control" && choosing.current?.held) open(choosing.current.selected);
  });
  const cancel = useEffectEvent(() => set(null));
  useEffect(() => {
    window.addEventListener(recentEvent, begin);
    window.addEventListener("keydown", down, true);
    window.addEventListener("keyup", up, true);
    window.addEventListener("blur", cancel);
    return () => {
      clearTimeout(timer.current);
      window.removeEventListener(recentEvent, begin);
      window.removeEventListener("keydown", down, true);
      window.removeEventListener("keyup", up, true);
      window.removeEventListener("blur", cancel);
    };
  }, []);
  useLayoutEffect(() => {
    if (choosing.current) set(null);
  }, [path]);
  const losing = menu?.selected && !byId.has(menu.selected);
  const loaded = menu && !menu.ids.length && rows.length > 0;
  const refresh = useEffectEvent(() => {
    if (losing) set(null);
    else if (loaded && menu) start(menu);
  });
  useLayoutEffect(() => {
    if (!losing && !loaded) return;
    // A newly fetched list can complete after a quick tap or while another
    // window archives the selection. Never substitute a different row on release.
    const frame = requestAnimationFrame(refresh);
    return () => cancelAnimationFrame(frame);
  }, [losing, loaded]);
  if (!menu?.shown || losing) return null;
  return (
    <Dialog
      open
      onOpenChange={(v) => !v && set(null)}
      onOpenAutoFocus={(e) => {
        const list = (e.currentTarget as HTMLElement).querySelector<HTMLElement>('[role="listbox"]');
        if (!list) return;
        e.preventDefault();
        list.focus({ preventScroll: true });
      }}
      title={t("Recent chats")}
      about={
        menu.held
          ? t("Release Control to open. Escape cancels.")
          : t("Use the arrow keys to choose a chat and Enter to open it.")
      }
    >
      {query.error ? (
        <ErrorNote error={query.error} />
      ) : !query.data ? (
        <Waiting />
      ) : !rows.length ? (
        <p>{t("Your conversations will appear here.")}</p>
      ) : (
        <Choices ids={menu.ids} byId={byId} selected={menu.selected} open={open} />
      )}
    </Dialog>
  );
}

function Choices({
  ids,
  byId,
  selected,
  open,
}: {
  ids: string[];
  byId: Map<string, Conversation>;
  selected?: string;
  open: (id: string) => void;
}) {
  const { byId: agents } = useAgents();
  const asleep = useAsleep();
  const prefix = useId();
  const box = useRef<HTMLDivElement>(null);
  // Only focus a late-loading list here. The dialog owns first focus so its
  // focus trap sees the selection when Quick switch returns focus on close.
  useLayoutEffect(() => {
    const el = box.current;
    const dialog = el?.closest('[role="dialog"]');
    if (el && dialog?.contains(document.activeElement)) el.focus({ preventScroll: true });
  }, []);
  useLayoutEffect(() => {
    if (selected) document.getElementById(prefix + selected)?.scrollIntoView({ block: "nearest" });
  }, [prefix, selected]);
  return (
    <div
      ref={box}
      className="max-h-[55vh] space-y-1 overflow-auto rounded-lg p-1"
      role="listbox"
      tabIndex={0}
      aria-label={t("Recent chats")}
      aria-activedescendant={selected ? prefix + selected : undefined}
    >
      {ids.map((id) => {
        const chat = byId.get(id);
        return (
          chat && (
            <Option
              key={id}
              id={prefix + id}
              chat={chat}
              agents={agents}
              asleep={asleep}
              selected={selected === id}
              open={() => open(id)}
            />
          )
        );
      })}
    </div>
  );
}

function Option({
  chat,
  agents,
  asleep,
  id,
  selected,
  open,
}: {
  chat: Conversation;
  agents: Map<string, Agent>;
  asleep: boolean;
  id: string;
  selected: boolean;
  open: () => void;
}) {
  const draft = useHasDraft(useDraftKey(chat.id));
  const agent = agents.get(chat.agent_ids[0] ?? "");
  const group = chat.kind === "group";
  const state = progressLabel(progress(chat, asleep, agents).state);
  return (
    <button
      type="button"
      tabIndex={-1}
      role="option"
      id={id}
      aria-selected={selected}
      onClick={open}
      className={cx(
        "flex w-full items-center gap-3 rounded-xl border px-3 py-2 text-left",
        selected ? "border-accent-line bg-accent-soft" : "border-transparent hover:bg-hover",
      )}
    >
      {group ? (
        <Users size={23} className="shrink-0 text-mute" aria-hidden />
      ) : (
        <Face agent={agent} size={32} />
      )}
      <span className="min-w-0 flex-1">
        <span className="block truncate font-medium">{cleanText(chat.title) || t("Conversation")}</span>
        <span className="block truncate text-sm text-fg2">
          {[group ? t("Team chat") : agentName(agent), state, draft ? t("Draft") : null]
            .filter(Boolean)
            .join(" · ")}
        </span>
      </span>
      {chat.pinned && <Pin aria-label={t("Pinned")} size={14} className="shrink-0 text-mute" />}
      {chat.unread > 0 && (
        <span
          className="rounded-full bg-fg px-2 text-xs text-bg"
          aria-label={t("{n} unread", { n: chat.unread })}
        >
          {chat.unread}
        </span>
      )}
    </button>
  );
}
