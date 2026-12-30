import { local } from "@/features/agents/computer-keys";
import { useComputers } from "@/features/agents/computers";
import { useCorrectComputer } from "@/features/agents/open-computer";
import { ReplySide, useReplySpace } from "./reply-side";
import { TeamRooms } from "./team-rooms";
import { Gauge, History, PanelRightOpen, SquarePen, SlidersHorizontal, X } from "lucide-react";
import { type ReactNode, useId, useLayoutEffect, useRef, useState } from "react";
import { type Conversation, useCurrentServer, useOp, useWorkspace } from "@/engine";
import { t } from "@/i18n";
import { Empty, ErrorNote, IconButton, Page, Resizer, Sheet, Waiting, cx, prefs, useStore } from "@/kit";
import type { ScreenProps } from "@/shell/feature";
import { useNarrow } from "@/shell/layout";
import { go, usePlace } from "@/shell/router";
import { Chats, ConversationList, useListNavigation } from "./conversation-list";
import { cleanText } from "@/features/agents/names";
import { desktopChat, historyDestination, historyLayout } from "./history-layout";
import { LastReply } from "./last-reply";
import { ConversationView } from "./conversation";
import { PinnedHere } from "./find";
import { type ChatFind, FindHereButton, useFindHere } from "./find-here";
import { DirectScreen } from "./direct";
import { useRoutineVisit } from "./reading";
import { ChatUsage, nearSummary } from "./usage";
import { ConversationMenu } from "./menu";
import { NewChat } from "./new-chat";
import { TeamButton } from "./team";
import { useConversationAccess, useMay, useRole } from "@/shell/role";
import { isMemberChat, useCheckingPrivateAccess } from "./member-memory";
import { openPanel } from "@/shell/panel";
import { Beside } from "@/features/plans/beside";
import { DesktopHeader } from "./desktop-header";
import { AgentModel } from "./agent-model";

export default function ChatScreen(props: ScreenProps) {
  const server = useCurrentServer();
  const workspace = useWorkspace();
  return (
    <Chats key={JSON.stringify([server.id, workspace.id])}>
      <ChatRoute {...props} />
    </Chats>
  );
}
function ChatRoute({ params }: ScreenProps) {
  const narrow = useNarrow();
  const valid = useCorrectComputer();
  const server = useCurrentServer();
  const computers = useComputers({
    chat: true,
    onlyWhenLinked: !valid || (typeof window !== "undefined" && local(server)),
  });
  if (!valid)
    return (
      <Page title={t("Chat")} tools={computers}>
        <p role="alert">
          {computers
            ? t("Check which computer holds this chat. Choose All computers, then Latest beside your agent.")
            : t("This chat is unavailable here. Check the active workspace.")}
        </p>
      </Page>
    );
  const id = params.id === "new" ? undefined : params.id;
  if (id === "people") return <DirectScreen />;
  if (id) return <Opened key={id} id={id} computers={computers} />;
  if (!desktopChat() && narrow && !params.id)
    return (
      <Page title={t("Chat")} tools={computers} flush>
        <div className="flex h-full min-h-0 flex-col">
          <TeamRooms />
          <div className="min-h-0 flex-1">
            <ConversationList />
          </div>
        </div>
      </Page>
    );
  return (
    <ChatPage
      title={t("New conversation")}
      tools={computers}
      up={!desktopChat() && narrow ? { to: "/chat", label: t("Chat") } : undefined}
    >
      <NewChat />
    </ChatPage>
  );
}

function Opened({ id, computers }: { id: string; computers: ReactNode }) {
  const narrow = useNarrow();
  const q = useOp(
    "conversations.get",
    { id },
    { topics: ["messages", "runs", "agents", "devices", "workspaces", "providers"] },
  );
  const up = !desktopChat() && narrow ? { to: "/chat", label: t("Chat") } : undefined;
  const workspace = useWorkspace();
  const role = useRole();
  const access = useConversationAccess(q.data);
  const checking = useCheckingPrivateAccess(isMemberChat(q.data), q);
  const hidden = isMemberChat(q.data) && (role !== "member" || !access("chat"));
  const c =
    !checking && !hidden && !q.error && q.data?.id === id && q.data.workspace_id === workspace.id
      ? q.data
      : undefined;
  const find = useFindHere(c);
  useRoutineVisit(!q.error && c?.routine_run_id && c.id === id ? id : undefined);
  // Keep the same Page and list throughout loading. Remounting the
  // header drops keyboard focus just before the composer appears.
  const { query } = usePlace();
  const [pinVisit, setPinVisit] = useState(0);
  return (
    <ChatPage
      current={id}
      beside={!desktopChat() && c && <Beside conversation={c.id} />}
      title={c ? cleanText(c.title) || t("New conversation") : t("Chat")}
      tools={computers}
      up={up}
      actions={c && <ChatActions c={c} find={find} revisitPin={() => setPinVisit((visit) => visit + 1)} />}
    >
      {c ? (
        <ConversationView
          key={c.id}
          conversation={c}
          goTo={query.get("message")}
          pinVisit={pinVisit}
          find={find}
        />
      ) : checking ? (
        <Waiting className="px-5" />
      ) : q.error ? (
        <ErrorNote
          className="m-6"
          error={q.error}
          onRetry={q.error.code === "not_found" ? undefined : () => void q.refetch()}
        />
      ) : q.data ? (
        <Empty title={t("This chat is unavailable here. Check the active workspace.")} />
      ) : (
        <Waiting className="mx-auto w-full max-w-[47rem] px-6 py-8" />
      )}
    </ChatPage>
  );
}

function ChatActions({ c, find, revisitPin }: { c: Conversation; find: ChatFind; revisitPin: () => void }) {
  const [usage, show] = useState<string>();
  const canRead = useMay("conversations.context");
  const context = useOp(
    "conversations.context",
    { id: c.id },
    {
      enabled: canRead,
      topics: ["agents", "conversations", "messages", "providers", "runs", "settings", "workspaces"],
    },
  );
  const readings = canRead && !context.error ? (context.data?.agents ?? []) : [];
  const near = readings.filter((row) =>
    nearSummary(row.percent, (row.provider_policy ?? context.data?.policy)?.percent),
  );
  const pressure = near.length > 0;
  // In a group chat the fullest account need not be the one closest to shortening.
  const measured = (pressure ? near : readings).flatMap(({ percent }) => (percent == null ? [] : [percent]));
  const full = measured.length ? Math.max(...measured) : undefined;
  if (desktopChat())
    return (
      <>
        {pressure && full != null && (
          <button
            type="button"
            className="nums whitespace-nowrap rounded-md px-1 py-2 text-sm font-semibold text-warn hover:bg-soft"
            onClick={() => show(c.id)}
            title={t("Chat history and AI usage")}
          >
            {t("{n}% full", { n: full })}
          </button>
        )}
        <DesktopHeader
          chat={c}
          find={find}
          revisitPin={revisitPin}
          showUsage={() => show(c.id)}
          full={full}
        />
        {canRead && usage === c.id && <ChatUsage key={c.id} chat={c} close={() => show(undefined)} />}
      </>
    );
  return (
    <>
      <LastReply chat={c} />
      <FindHereButton find={find} />
      <ExtraTools key={c.id} chat={c.id}>
        <AgentModel chat={c} />
        {canRead && full == null && (
          <IconButton
            className="narrow:hidden"
            icon={Gauge}
            label={t("Chat history and AI usage")}
            onClick={() => show(c.id)}
          />
        )}
        {canRead && full != null && (
          <button
            type="button"
            className={cx(
              "nums whitespace-nowrap rounded-md px-1 py-2 text-sm hover:bg-soft hover:text-fg narrow:hidden",
              pressure ? "font-semibold text-warn" : "text-fg2",
            )}
            onClick={() => show(c.id)}
            title={t("Chat history and AI usage")}
          >
            {t("{n}% full", { n: full })}
          </button>
        )}
        {canRead && usage === c.id && <ChatUsage key={c.id} chat={c} close={() => show(undefined)} />}
        <TeamButton conversation={c} />
        <PinnedHere conversation={c} revisit={revisitPin} />
      </ExtraTools>
      <IconButton
        className="@max-[36rem]/chat:hidden"
        icon={PanelRightOpen}
        label={t("Add a side tab")}
        onClick={() => openPanel("chat-panes", c.id)}
      />
      <ConversationMenu conversation={c} showUsage={() => show(c.id)} />
    </>
  );
}

/** Keep the tools mounted while dialogs they launch own focus. */
function ExtraTools({ children, chat }: { children: ReactNode; chat: string }) {
  const [open, set] = useState(false);
  const id = useId();
  const button = useRef<HTMLButtonElement>(null);
  const group = useRef<HTMLDivElement>(null);
  useLayoutEffect(() => {
    if (!open) return;
    const outside = (event: PointerEvent) => {
      const el = event.target;
      if (
        el instanceof Element &&
        !group.current?.contains(el) &&
        !el.closest('[role="dialog"], [role="menu"]')
      )
        set(false);
    };
    document.addEventListener("pointerdown", outside);
    return () => document.removeEventListener("pointerdown", outside);
  }, [open]);
  return (
    <div
      role="group"
      aria-label={t("Chat tools")}
      ref={group}
      className={cx(
        "relative flex items-center",
        "@min-[46rem]/chat:mx-1 @min-[46rem]/chat:border-x @min-[46rem]/chat:border-line @min-[46rem]/chat:px-2",
      )}
      onBlur={(e) => {
        if (!e.relatedTarget || e.relatedTarget.closest('[role="dialog"], [role="menu"]')) return;
        if (!e.currentTarget.contains(e.relatedTarget)) set(false);
      }}
      onKeyDown={(e) => {
        if (e.key === "Escape" && open && e.currentTarget.contains(e.target as Node)) {
          e.preventDefault();
          e.stopPropagation();
          set(false);
          button.current?.focus();
        }
      }}
    >
      <IconButton
        ref={button}
        className="aria-expanded:bg-accent-soft aria-expanded:text-accent-text @min-[46rem]/chat:hidden"
        label={t("Chat tools")}
        icon={SlidersHorizontal}
        aria-controls={id}
        aria-expanded={open}
        onClick={() => set(!open)}
      />
      <div
        id={id}
        className={cx(
          "items-center gap-1 @min-[46rem]/chat:flex",
          "@max-[46rem]/chat:absolute @max-[46rem]/chat:end-0 @max-[46rem]/chat:top-full @max-[46rem]/chat:z-30 @max-[46rem]/chat:w-max @max-[46rem]/chat:max-w-[min(65vw,18rem)] @max-[46rem]/chat:flex-wrap @max-[46rem]/chat:rounded-lg @max-[46rem]/chat:border @max-[46rem]/chat:border-line @max-[46rem]/chat:bg-surface @max-[46rem]/chat:p-2 @max-[46rem]/chat:shadow-lift",
          open ? "flex" : "hidden",
        )}
      >
        {children}
        <IconButton
          className="@min-[36rem]/chat:hidden"
          icon={PanelRightOpen}
          label={t("Add a side tab")}
          onClick={() => {
            set(false);
            button.current?.focus();
            openPanel("chat-panes", chat);
          }}
        />
      </div>
    </div>
  );
}

function ChatPage({
  current,
  beside,
  children,
  ...bar
}: Omit<React.ComponentProps<typeof Page>, "flush"> & { current?: string; beside?: ReactNode }) {
  const { query, path } = usePlace();
  const inspecting = !!query.get("panel");
  const { parent, split, space, panel, available } = useReplySpace(current, inspecting);
  const { historyOpen, setHistoryOpen } = useListNavigation();
  const right = inspecting || split;
  const saved = useStore(prefs, (p) => p.listWidth);
  const [drawer, setDrawer] = useState(false);
  const [focus, setFocus] = useState<"current" | "search">();
  const trigger = useRef<HTMLButtonElement>(null);
  const restoreHistoryFocus = useRef(false);
  const narrow = useNarrow();
  const mayStart = useMay("conversations.create");
  const role = useRole();
  const id = useId();
  const { inline, width, min, max, initial } = historyLayout(available, saved, narrow, right);
  const desktop = desktopChat();
  const requested = historyDestination(path, query.get("agent"), desktop, query.get("history"));
  const listOnly =
    !right && ((requested && !inline) || (desktop && path === "/chat" && role === "viewer" && !mayStart));
  const shown = !listOnly && inline && historyOpen;
  if (!desktop && narrow && drawer) setDrawer(false);
  // A resize or closing a panel can bring history back without a new
  // request to move keyboard focus.
  if (focus && !drawer && !shown) setFocus(undefined);
  useLayoutEffect(() => {
    if (right && !desktop) setHistoryOpen(false);
  }, [desktop, right, setHistoryOpen]);
  const close = () => {
    setDrawer(false);
    setHistoryOpen(false);
    if (drawer) restoreHistoryFocus.current = true;
    else trigger.current?.focus();
  };
  const lead = (desktop || !narrow) && !listOnly && (
    <>
      <IconButton
        ref={trigger}
        data-chat-history=""
        icon={History}
        label={t("Conversations")}
        className="aria-expanded:bg-accent-soft aria-expanded:text-accent-text"
        aria-expanded={shown || drawer}
        aria-controls={shown || drawer ? id : undefined}
        onClick={(event) => {
          if (shown || drawer) return close();
          restoreHistoryFocus.current = false;
          setFocus(event.detail === 0 ? "current" : "search");
          if (inline) setHistoryOpen(true);
          else setDrawer(true);
        }}
      />
      {!desktop && current && mayStart && !shown && (
        <IconButton icon={SquarePen} label={t("New conversation")} onClick={() => go("/chat/new")} />
      )}
    </>
  );
  return (
    <div className="@container/chat h-full min-w-0">
      <Page {...bar} title={listOnly ? t("Chat") : bar.title} lead={lead} flush>
        <ReplySide value={space}>
          <div ref={parent} className="@container flex h-full flex-col">
            <TeamRooms current={current} />
            {beside && (
              <div className="flex flex-wrap items-center gap-2 px-4 py-1 empty:hidden">{beside}</div>
            )}
            <div className="flex flex-1 min-h-0">
              {shown && !drawer && (
                <>
                  <aside
                    id={id}
                    aria-label={t("Conversations")}
                    data-state="open"
                    className="anim-fade flex min-h-0 shrink-0 flex-col bg-inner/60"
                    style={{ width }}
                    onKeyDown={(event) => {
                      if (
                        event.key === "Escape" &&
                        !event.shiftKey &&
                        !event.altKey &&
                        !event.ctrlKey &&
                        !event.metaKey &&
                        event.currentTarget.contains(event.target as Node) &&
                        !event.defaultPrevented &&
                        !event.nativeEvent.isComposing
                      ) {
                        event.preventDefault();
                        close();
                      }
                    }}
                  >
                    <div className="flex items-center justify-between ps-4 pe-2 pt-2">
                      <h2 className="font-semibold">{t("Conversations")}</h2>
                      <IconButton icon={X} label={t("Close")} onClick={close} />
                    </div>
                    <ConversationList current={current} focusOnOpen={focus} />
                  </aside>
                  <Resizer
                    side="left"
                    label={t("List width")}
                    value={width}
                    min={min}
                    max={max}
                    initial={initial}
                    onChange={(listWidth) => prefs.set((p) => ({ ...p, listWidth }))}
                  />
                </>
              )}
              <div data-chat-main="" className="relative min-w-0 flex flex-col flex-1">
                <div className="min-h-0 flex-1">{listOnly ? <ConversationList /> : children}</div>
              </div>
              {panel}
            </div>
            <Sheet
              open={drawer && (desktop || !narrow)}
              onOpenChange={close}
              onCloseAutoFocus={(event) => {
                // Escape or Close returns to the button after the focus trap exits.
                // Selecting a conversation leaves focus with the destination.
                if (!restoreHistoryFocus.current) return;
                restoreHistoryFocus.current = false;
                event.preventDefault();
                if (document.activeElement === document.body) trigger.current?.focus();
              }}
              side="left"
              title={t("Conversations")}
              className="w-[min(22rem,92vw)]!"
            >
              <div id={id} className="flex min-h-0 flex-1 flex-col">
                <div className="flex items-center justify-between px-3 pt-2">
                  <h2 className="font-semibold">{t("Conversations")}</h2>
                  <IconButton icon={X} label={t("Close")} onClick={close} />
                </div>
                <ConversationList current={current} onOpen={() => setDrawer(false)} focusOnOpen={focus} />
              </div>
            </Sheet>
          </div>
        </ReplySide>
      </Page>
    </div>
  );
}
