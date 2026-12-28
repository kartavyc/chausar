import { useComputers } from "@/features/agents/computers";
import { useCorrectComputer } from "@/features/agents/open-computer";
import { ReplySide, useReplySpace } from "./reply-side";
import { TeamRooms } from "./team-rooms";
import { Gauge, MessagesSquare, PanelRightOpen, Plus } from "lucide-react";
import { useLayoutEffect, useState } from "react";
import { type Conversation, useCurrentServer, useOp, useWorkspace } from "@/engine";
import { t } from "@/i18n";
import { ErrorNote, IconButton, Page, Resizer, Sheet, Waiting, cx, prefs, useStore } from "@/kit";
import type { ScreenProps } from "@/shell/feature";
import { useNarrow } from "@/shell/layout";
import { go, usePlace } from "@/shell/router";
import { Chats, ConversationList, useListNavigation } from "./conversation-list";
import { ConversationView } from "./conversation";
import { PinnedHere } from "./find";
import { type ChatFind, FindHereButton, useFindHere } from "./find-here";
import { DirectScreen } from "./direct";
import { useRoutineVisit } from "./reading";
import { ChatUsage } from "./usage";
import { ConversationMenu } from "./menu";
import { NewChat } from "./new-chat";
import { TeamButton } from "./team";
import { useMay } from "@/shell/role";
import { openPanel } from "@/shell/panel";
import { Beside } from "@/features/plans/beside";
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
  const computers = useComputers({ chat: true, onlyWhenLinked: !valid });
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
  if (id) return <Opened key={id} id={id} />;
  if (narrow && !params.id)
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
    <Page
      title={t("New conversation")}
      tools={computers}
      flush
      up={narrow ? { to: "/chat", label: t("Chat") } : undefined}
    >
      <Split>
        <NewChat />
      </Split>
    </Page>
  );
}

function Opened({ id }: { id: string }) {
  const computers = useComputers({ chat: true });
  const narrow = useNarrow();
  const q = useOp(
    "conversations.get",
    { id },
    { topics: ["messages", "runs", "agents", "devices", "workspaces"] },
  );
  const up = narrow ? { to: "/chat", label: t("Chat") } : undefined;
  const c = q.error ? undefined : q.data;
  const find = useFindHere(c);
  useRoutineVisit(!q.error && c?.routine_run_id && c.id === id ? id : undefined);
  // Keep the same Page and list throughout loading. Remounting the
  // header drops keyboard focus just before the composer appears.
  const { query } = usePlace();
  const [pinVisit, setPinVisit] = useState(0);
  const { jumpingRef } = useListNavigation();
  const loaded = c?.id;
  useLayoutEffect(() => {
    if (!loaded) return;
    if (jumpingRef.current === loaded) {
      const link = document.querySelector<HTMLAnchorElement>('#main a[data-chat-link][aria-current="page"]');
      // The composer may have just taken its default focus. If the person
      // moved elsewhere while waiting (for example to search), leave it there.
      const active = document.activeElement;
      const restore =
        active === document.body ||
        active === link ||
        active?.matches("#main [data-chat-main] textarea[data-message]");
      if (restore && link?.getClientRects().length) {
        link.focus({ preventScroll: true });
        link.scrollIntoView({ block: "nearest" });
      }
    }
    jumpingRef.current = null;
  }, [loaded, jumpingRef]);
  return (
    <Page
      title={c ? c.title || t("New conversation") : t("Chat")}
      tools={computers}
      up={up}
      flush
      actions={c && <ChatActions c={c} find={find} revisitPin={() => setPinVisit((visit) => visit + 1)} />}
    >
      <Split current={id}>
        {c ? (
          <ConversationView
            key={c.id}
            conversation={c}
            goTo={query.get("message")}
            pinVisit={pinVisit}
            find={find}
          />
        ) : q.error ? (
          <ErrorNote
            className="m-6"
            error={q.error}
            onRetry={q.error.code === "not_found" ? undefined : () => void q.refetch()}
          />
        ) : (
          <Waiting className="mx-auto w-full max-w-[47rem] px-6 py-8" />
        )}
      </Split>
    </Page>
  );
}

function ChatActions({ c, find, revisitPin }: { c: Conversation; find: ChatFind; revisitPin: () => void }) {
  const [usage, show] = useState<string>();
  const canRead = useMay("conversations.context");
  const context = useOp(
    "conversations.context",
    { id: c.id },
    { enabled: canRead, topics: ["agents", "conversations", "messages", "providers", "runs", "workspaces"] },
  );
  const readings = context.data?.agents.flatMap(({ percent }) => (percent == null ? [] : [percent])) ?? [];
  const full = readings.length ? Math.max(...readings) : undefined;
  const pressure = full != null && context.data?.policy && full >= context.data.policy.percent;
  return (
    <>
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
      <Beside conversation={c.id} />
      <TeamButton conversation={c} />
      <FindHereButton find={find} />
      <PinnedHere conversation={c} revisit={revisitPin} />
      <IconButton
        className="narrow:hidden"
        icon={PanelRightOpen}
        label={t("Add a side tab")}
        onClick={() => openPanel("chat-panes", c.id)}
      />
      <ConversationMenu conversation={c} showUsage={() => show(c.id)} />
    </>
  );
}

/** The list beside the conversation when there is room for both, behind a button when there is not. */
function Split({ current, children }: { current?: string; children: React.ReactNode }) {
  const { parent, split, space, panel } = useReplySpace(current);
  const width = useStore(prefs, (p) => p.listWidth);
  const [open, setOpen] = useState(false);
  const narrow = useNarrow();
  const mayStart = useMay("conversations.create");
  return (
    <ReplySide value={space}>
      <div ref={parent} className="@container flex h-full flex-col">
        <TeamRooms current={current} />
        <div className="flex flex-1 min-h-0">
          <aside
            aria-label={t("Conversations")}
            className={split ? "hidden" : "hidden min-h-0 shrink-0 @min-[50rem]:block"}
            style={{ width }}
          >
            <ConversationList current={current} />
          </aside>
          <div className={split ? "hidden" : "hidden @min-[50rem]:contents"}>
            <Resizer
              side="left"
              label={t("List width")}
              value={width}
              min={208}
              max={380}
              initial={256}
              onChange={(listWidth) => prefs.set((p) => ({ ...p, listWidth }))}
            />
          </div>
          <div data-chat-main="" className="relative min-w-0 flex flex-col flex-1">
            {!narrow && (
              <div
                className={cx(
                  "flex items-center gap-1 border-b border-line bg-surface px-2 py-1",
                  !split && "@min-[50rem]:hidden",
                )}
              >
                <IconButton icon={MessagesSquare} label={t("Conversations")} onClick={() => setOpen(true)} />
                {mayStart && (
                  <IconButton icon={Plus} label={t("New conversation")} onClick={() => go("/chat/new")} />
                )}
              </div>
            )}
            <div className="min-h-0 flex-1">{children}</div>
          </div>
          {panel}
        </div>
        <Sheet open={open} onOpenChange={setOpen} side="left" title={t("Conversations")} className="w-80!">
          <ConversationList current={current} onOpen={() => setOpen(false)} />
        </Sheet>
      </div>
    </ReplySide>
  );
}
