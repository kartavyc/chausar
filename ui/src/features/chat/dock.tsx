import { ArrowUpRight, ChevronDown, ChevronLeft, MessagesSquare, Plus, Settings2, X } from "lucide-react";
import { useEffect, useState } from "react";
import { type Agent, useCurrentServer, useOp, useStatus, useWorkspace } from "@/engine";
import { Face, useAgents, usePeople } from "@/features/agents/use-agents";
import { agentName } from "@/features/agents/names";
import { t } from "@/i18n";
import {
  Button,
  Checkbox,
  ErrorNote,
  IconButton,
  Menu,
  when,
  Segmented,
  Switch,
  Waiting,
  cx,
  store,
  useStore,
} from "@/kit";
import { Offline } from "@/shell/connection";
import { Asleep, useAsleep } from "@/shell/asleep";
import { useAgentAccess, useCan, useHostDraft } from "@/shell/role";
import { PanelSlot } from "@/shell/panel-scope";
import { ConversationView } from "./conversation";
import { Composer } from "./composer";
import { Audience } from "./audience";
import { DockScreenDestination } from "./ask-screen";
import { useStartChat } from "./send";
import { useDockScope } from "./dock-target";
import { useDraftWriter } from "./draft-writer";
import { canCloseAgentWindow, canLeaveChat, closeAgentWindow, useDedicatedChat } from "./agent-window";
import { DockDisplay, useDockPlacement } from "./dock-display";
import { dockWindow, hasDock, type DockSize, type Side } from "./dock-window";

type DockPrefs = {
  pins: string[];
  threads: Record<string, string>;
  hideHistory: boolean;
  side: Side;
  size: DockSize;
};
const settings = store<Record<string, DockPrefs>>("chausar.dock.v1", {});
const initial: DockPrefs = { pins: [], threads: {}, hideHistory: true, side: "right", size: "normal" };

export default function AgentDock() {
  const { me } = usePeople();
  const targetScope = useDockScope();
  const server = useCurrentServer();
  const ws = useWorkspace();
  const { team, query } = useAgents();
  const status = useStatus();
  if (query.error) return <ErrorNote error={query.error} onRetry={() => void query.refetch()} />;
  if (status.state === "connecting" && (!me || !query.data || !targetScope)) return <Offline />;
  if (!me || !query.data || !targetScope) return <Waiting rows={3} />;
  const scope = JSON.stringify([server.url, ws.id, me.device_id ?? me.role]);
  return <Dock key={targetScope} team={team} scope={scope} targetScope={targetScope} />;
}

function Dock({ team, scope, targetScope }: { team: Agent[]; scope: string; targetScope: string }) {
  const ws = useWorkspace();
  const server = useCurrentServer();
  const can = useCan();
  const prefs = useStore(settings, (all) => all[scope] ?? initial);
  const set = (patch: Partial<DockPrefs>) =>
    settings.set((all) => ({ ...all, [scope]: { ...(all[scope] ?? initial), ...patch } }));
  const [menu, setMenu] = useState(false);
  const [selected, select] = useState<string>();
  const [sending, setSending] = useState(false);
  const access = useAgentAccess();
  const localDraft = useHostDraft();
  const dedicated = useDedicatedChat(targetScope, sending);
  const fixed = !!dedicated.key;
  const pins = team.filter((a) => prefs.pins.includes(a.id));
  const choices = pins.length ? pins : team;
  const active = team.find(
    (a) => a.workspace_id === ws.id && a.id === (fixed ? dedicated.target?.agent : selected),
  );
  const chat = fixed ? dedicated.target?.chat : active && prefs.threads[active.id];
  const remember = fixed
    ? dedicated.remember
    : (id: string, thread: string) =>
        settings.set((all) => {
          const existing = all[scope] ?? initial;
          return { ...all, [scope]: { ...existing, threads: { ...existing.threads, [id]: thread } } };
        });
  const [concealed, conceal] = useState(false);
  const { menu: displays, place } = useDockPlacement(scope, fixed, prefs.side, prefs.size);
  useEffect(() => {
    if (fixed) return;
    const listen = window.__TAURI__?.event?.listen;
    const reopen = listen?.(
      "dock-shown",
      () => {
        conceal(false);
        place();
      },
      { target: "compact" },
    );
    const hidden = listen?.(
      "dock-hidden",
      () => {
        setMenu(false);
        if (prefs.hideHistory) select(undefined);
        else conceal(true);
      },
      { target: "compact" },
    );
    return () => {
      void reopen?.then((off) => off());
      void hidden?.then((off) => off());
    };
  }, [fixed, place, prefs.hideHistory]);
  useEffect(() => {
    const escape = (e: KeyboardEvent) => {
      if (
        e.key !== "Escape" ||
        e.defaultPrevented ||
        document.querySelector('[role="dialog"],[role="menu"],[role="listbox"]')
      )
        return;
      if (menu) setMenu(false);
      else if (fixed) closeAgentWindow(sending);
      else dockWindow({ action: "hide" });
    };
    window.addEventListener("keydown", escape);
    return () => window.removeEventListener("keydown", escape);
  }, [menu, fixed, sending]);
  if (concealed) return null;
  if (fixed && dedicated.target === undefined) return <Waiting rows={3} />;
  if (
    fixed &&
    (!active ||
      active.state !== "active" ||
      (!localDraft &&
        (!access([active.id], "view") ||
          !can("conversations.get") ||
          !can("messages.list") ||
          !can("agents.list"))))
  )
    return (
      <main className="flex h-dvh flex-col items-center justify-center gap-3 p-5 text-center">
        <p role="status">{t("This chat is unavailable here. Check the active workspace.")}</p>
        <Button onClick={() => closeAgentWindow(sending)}>{t("Close agent window")}</Button>
      </main>
    );
  const choose = (agent: Agent) => {
    if (!sending) {
      select(agent.id);
      setMenu(false);
    }
  };
  return (
    <div data-window-shell className="flex h-dvh min-h-0 flex-col bg-page">
      <header
        data-window-chrome
        className="flex items-center gap-1 border-b border-line bg-surface px-3 py-2"
      >
        {!fixed && (menu || active) && (
          <IconButton
            icon={ChevronLeft}
            disabled={sending}
            label={menu ? t("Back to dock") : t("Choose an agent")}
            onClick={() => {
              if (menu) setMenu(false);
              else if (canLeaveChat(sending)) select(undefined);
            }}
          />
        )}
        {active && !menu && <Face size={30} agent={active} />}
        <div className="min-w-0 flex-1 px-1">
          <h1 className="truncate font-semibold">
            {menu ? t("Dock settings") : active ? agentName(active) : t("Agent dock")}
          </h1>
          <p className="truncate text-xs text-fg2">
            {ws.name} · {server.name}
          </p>
        </div>
        {chat &&
          active &&
          !menu &&
          access([active.id], "chat") &&
          can("conversations.create") &&
          can("messages.send") && (
            <IconButton
              icon={Plus}
              disabled={sending}
              label={t("New chat")}
              onClick={() => canLeaveChat(sending) && remember(active.id, "")}
            />
          )}
        {!fixed && !menu && (
          <IconButton
            icon={Settings2}
            disabled={sending}
            label={t("Dock settings")}
            onClick={() => canLeaveChat(sending) && setMenu(true)}
          />
        )}
        {(!fixed || chat) && (
          <IconButton
            icon={ArrowUpRight}
            disabled={sending}
            label={t("Open full chat")}
            onClick={() => {
              if (fixed ? !canCloseAgentWindow(sending) : !canLeaveChat(sending)) return;
              dockWindow({
                action: "full",
                chat: chat || undefined,
                destination:
                  fixed && active ? { server: server.url, workspace: ws.id, agent: active.id } : undefined,
              });
            }}
          />
        )}
        {fixed ? (
          <IconButton icon={X} label={t("Close agent window")} onClick={() => closeAgentWindow(sending)} />
        ) : (
          <IconButton icon={X} label={t("Hide agent dock")} onClick={() => dockWindow({ action: "hide" })} />
        )}
      </header>
      {active && !menu && (
        <RecentChats
          agent={active}
          chat={chat}
          disabled={sending}
          choose={(id) => canLeaveChat(sending) && remember(active.id, id)}
        />
      )}
      <Offline />
      <Asleep />
      <div data-window-content className="flex min-h-0 flex-1">
        <PanelSlot room={chat || active?.id}>
          <main className="flex min-w-0 flex-1 flex-col">
            {menu ? (
              <div className="flex flex-col gap-4 overflow-y-auto p-4">
                {hasDock() && (
                  <>
                    <Segmented
                      label={t("Dock position")}
                      value={prefs.side}
                      onChange={(side) => set({ side })}
                      options={[
                        { value: "left", label: t("Left") },
                        { value: "right", label: t("Right") },
                      ]}
                    />
                    <Segmented
                      label={t("Dock size")}
                      value={prefs.size}
                      onChange={(size) => set({ size })}
                      options={[
                        { value: "small", label: t("Small") },
                        { value: "normal", label: t("Normal") },
                        { value: "large", label: t("Large") },
                      ]}
                    />
                    <DockDisplay menu={displays} place={place} />
                    <Switch
                      label={t("Hide the conversation when I hide the dock")}
                      checked={prefs.hideHistory}
                      onChange={(hideHistory) => set({ hideHistory })}
                    />
                  </>
                )}
                <fieldset className="flex flex-col gap-3">
                  <legend className="mb-1 font-semibold">{t("Agents in this dock")}</legend>
                  <p className="text-sm text-fg2">
                    {t("Select favourites or leave all unchecked to see everyone.")}
                  </p>
                  {team.map((a) => (
                    <Checkbox
                      key={a.id}
                      label={agentName(a)}
                      checked={prefs.pins.includes(a.id)}
                      onChange={(on) =>
                        set({ pins: on ? [...prefs.pins, a.id] : prefs.pins.filter((id) => id !== a.id) })
                      }
                    />
                  ))}
                </fieldset>
                <Button onClick={() => setMenu(false)}>{t("Done")}</Button>
              </div>
            ) : !active ? (
              <div className="overflow-y-auto px-3 py-4">
                <h2 className="mb-1 px-2 text-lg font-semibold">{t("Who do you want to talk to?")}</h2>
                <p className="mb-3 px-2 text-sm text-fg2">{t("These chats stay in this workspace.")}</p>
                {!choices.length && <p className="p-2">{t("Add an agent in Chausar to start a chat.")}</p>}
                {choices.map((a) => (
                  <button
                    key={a.id}
                    type="button"
                    disabled={sending}
                    className="flex w-full items-center gap-3 rounded-lg p-2.5 text-left hover:bg-inner focus-visible:outline-focus"
                    onClick={() => choose(a)}
                  >
                    <Face agent={a} size={36} />
                    <span className="min-w-0 flex-1">
                      <span className="block truncate font-medium">{agentName(a)}</span>
                      <span className="block truncate text-sm text-fg2">
                        {a.role || (prefs.threads[a.id] ? t("Continue chat") : t("New chat"))}
                      </span>
                    </span>
                    <span className={cx("text-xs", a.activity === "idle" ? "text-mute" : "text-accent-text")}>
                      {a.activity === "working"
                        ? t("Working")
                        : a.activity === "waiting"
                          ? t("Waiting")
                          : t("Ready")}
                    </span>
                  </button>
                ))}
              </div>
            ) : (
              <Direct key={active.id} agent={active} chat={chat} sending={setSending} remember={remember} />
            )}
          </main>
        </PanelSlot>
      </div>
    </div>
  );
}

function RecentChats({
  agent,
  chat,
  disabled,
  choose,
}: {
  agent: Agent;
  chat?: string;
  disabled: boolean;
  choose: (id: string) => void;
}) {
  const can = useCan();
  const ws = useWorkspace();
  const recent = useOp(
    "conversations.list",
    { agent_id: agent.id, limit: 100 },
    { enabled: can("conversations.list"), topics: ["messages", "runs", "conversations"] },
  );
  const chats = recent.data?.filter(
    (c) =>
      c.workspace_id === ws.id &&
      c.kind === "direct" &&
      c.state === "open" &&
      c.agent_ids.length === 1 &&
      c.agent_ids[0] === agent.id,
  );
  if (!chats?.length || recent.error || !can("conversations.list")) return null;
  const current = chats.find((c) => c.id === chat);
  const label = chat ? current?.title || t("Conversation") : t("New conversation");
  return (
    <div className="flex shrink-0 items-center gap-2 border-b border-line bg-surface px-3 py-1 text-sm">
      <Menu
        trigger={
          <button
            disabled={disabled}
            type="button"
            aria-label={t("Switch chat") + " · " + label}
            className="flex min-w-0 flex-1 items-center gap-2 rounded-md px-2 py-1 text-left hover:bg-inner"
          >
            <MessagesSquare className="shrink-0 text-fg2" size={15} aria-hidden />
            <span className="truncate">{label}</span>
            <ChevronDown className="shrink-0 text-fg2" size={14} aria-hidden />
          </button>
        }
        items={[
          { heading: t("Recent chats with {name}", { name: agentName(agent) }) },
          ...chats.map((c) => ({
            label: c.title || t("New conversation"),
            checked: c.id === chat,
            hint: when(c.last_at),
            onSelect: () => choose(c.id),
          })),
        ]}
      />
      <span className="shrink-0 text-xs text-fg2">
        {current?.active.some((r) => r.state === "working" || r.state === "checking")
          ? t("Working")
          : current?.queued || current?.active.some((r) => r.state === "queued")
            ? t("Queued")
            : current?.active.length
              ? t("Waiting")
              : null}
      </span>
    </div>
  );
}

function Direct({
  agent,
  chat,
  sending,
  remember,
}: {
  agent: Agent;
  chat?: string;
  sending: (v: boolean) => void;
  remember: (id: string, chat: string) => void;
}) {
  const can = useCan();
  const ws = useWorkspace();
  const server = useCurrentServer();
  const asleep = useAsleep();
  const online = useStatus().state === "online";
  const start = useStartChat();
  const access = useAgentAccess();
  const person = useOp("people.me", {}, { topics: ["devices", "workspaces"] });
  const maySend = online && !asleep && access([agent.id], "chat") && can("messages.send");
  const writable = maySend && can("conversations.create");
  const destination =
    maySend && agent.state === "active" && person.data && !person.error && person.data.agents == null
      ? { agent: agentName(agent), server: server.name }
      : null;
  const writer = useDraftWriter("dock-" + agent.id, !chat && writable);
  const current = useOp(
    "conversations.get",
    { id: chat ?? "" },
    { enabled: !!chat, topics: ["messages", "runs", "agents", "conversations"] },
  );
  const c = current.data;
  if (chat) {
    if (current.error && current.error.code !== "not_found")
      return <ErrorNote error={current.error} onRetry={() => void current.refetch()} />;
    if (!current.error && !c) return <Waiting rows={3} />;
    if (
      current.error ||
      !c ||
      c.id !== chat ||
      c.agent_access === "none" ||
      c.workspace_id !== ws.id ||
      c.kind !== "direct" ||
      c.state !== "open" ||
      c.agent_ids.length !== 1 ||
      c.agent_ids[0] !== agent.id
    ) {
      return (
        <div className="m-auto flex flex-col items-center gap-3 p-5 text-center">
          <p>{t("This conversation is no longer open with just this agent.")}</p>
          {writable && <Button onClick={() => remember(agent.id, "")}>{t("Start a new chat")}</Button>}
        </div>
      );
    }
    return (
      <DockScreenDestination value={destination}>
        <ConversationView key={c.id} conversation={c} docked />
      </DockScreenDestination>
    );
  }
  return (
    <div className="flex min-h-0 flex-1 flex-col overflow-y-auto p-3">
      <div className="my-auto flex flex-col items-center gap-2 py-5 text-center">
        <Face agent={agent} size={48} />
        <h2 className="max-w-full text-xl font-semibold wrap-anywhere">{agentName(agent)}</h2>
        {agent.role && <p className="text-sm text-fg2">{agent.role}</p>}
        <Audience />
      </div>
      {writer.separate && writer.owns && (
        <p className="text-xs text-fg2">{t("Drafts stay separate in this window.")}</p>
      )}
      {writer.owns ? (
        <DockScreenDestination value={destination}>
          <Composer
            draftKey={writer.area}
            recipients={[agent]}
            team={[agent]}
            placeholder={t("Message {name}", { name: agentName(agent) })}
            autoFocus
            onSend={async (draft) => {
              sending(true);
              try {
                await start(draft, [agent.id], {
                  delivered: (thread) => remember(agent.id, thread.id),
                });
              } finally {
                sending(false);
              }
            }}
          />
        </DockScreenDestination>
      ) : writable ? (
        <div className="flex flex-col items-center gap-2">
          <p role="status">
            {writer.state === "unavailable"
              ? t("Reopen the chat to edit your draft.")
              : writer.state === "busy"
                ? t(
                    "Finish the send, recording or other action in the other window first. Local attachments stay there.",
                  )
                : t("Your draft is open in another window.")}
          </p>
          {writer.state !== "unavailable" && (
            <Button onClick={writer.take}>{t("Continue writing here")}</Button>
          )}
        </div>
      ) : (
        <p className="text-sm text-fg2">{t("Chat is unavailable in this workspace right now.")}</p>
      )}
    </div>
  );
}
