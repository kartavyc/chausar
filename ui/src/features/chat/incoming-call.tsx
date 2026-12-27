import { PhoneIncoming } from "lucide-react";
import { useEffect, useRef, useState, useSyncExternalStore } from "react";
import {
  asError,
  type Output,
  useCall,
  useChosenWorkspace,
  useOp,
  useStatus,
  WorkspaceScope,
} from "@/engine";
import { workspaceName } from "@/engine/workspace-name";
import { t } from "@/i18n";
import { Button, toast, toastError } from "@/kit";
import { useOwner } from "@/shell/role";
import { go } from "@/shell/router";
import { draftStore, useDraftKey } from "./drafts";
import { useVoiceStudioSlot, VoiceDialog } from "./voice-mode";

type Call = NonNullable<Output<"voice.incoming_calls">>;

function subscribeVisibility(listener: () => void) {
  document.addEventListener("visibilitychange", listener);
  return () => document.removeEventListener("visibilitychange", listener);
}
const visible = () => !document.hidden;

/** Offers belong to the owner across workspaces. Pickup stays in the chat named by the server. */
export function IncomingAgentCall() {
  return (
    <WorkspaceScope workspace={null}>
      <Offers />
    </WorkspaceScope>
  );
}

function Offers() {
  const foreground = useSyncExternalStore(subscribeVisibility, visible);
  const online = useStatus().state === "online";
  const owner = useOwner() === true;
  const active = online && owner;
  const calls = useOp(
    "voice.incoming_calls",
    {},
    {
      enabled: active,
      topics: ["agent_calls", "agents", "conversations", "policies", "runs", "workspaces"],
      every: 5000,
    },
  );
  const { data: workspaces } = useOp("workspaces.list", {});
  const [, choose] = useChosenWorkspace();
  const slot = useVoiceStudioSlot();
  const call = useCall();
  const response = useRef<AbortController | null>(null);
  const [busy, setBusy] = useState(false);
  const [ended, setEnded] = useState("");
  const [joined, setJoined] = useState<Call | null>(null);
  const offered = calls.error ? null : calls.data;
  const workspace = (id: string | undefined) => workspaces?.find((w) => w.id === id && w.state === "active");
  const ringWorkspace = workspace(offered?.workspace_id);
  const joinedWorkspace = workspace(joined?.workspace_id);
  const { release } = slot;
  if (joined && (!active || !joinedWorkspace)) setJoined(null);
  const end = () => {
    release();
    setJoined(null);
  };
  useEffect(() => {
    return () => response.current?.abort();
  }, []);
  useEffect(() => {
    if (slot.held && !joined && !busy && !response.current) release();
  }, [slot.held, joined, busy, release]);
  useEffect(() => {
    if (!offered) return;
    const timer = window.setTimeout(() => setEnded(offered.id), offered.remaining_ms);
    return () => window.clearTimeout(timer);
  }, [offered, calls.dataUpdatedAt]);

  const respond = async (offer: Call, answer: boolean) => {
    if (response.current || !visible() || (answer && !slot.take())) return;
    const ctl = new AbortController();
    response.current = ctl;
    setBusy(true);
    try {
      const result = await call(
        answer ? "voice.answer_call" : "voice.decline_call",
        { id: offer.id },
        ctl.signal,
      );
      if (ctl.signal.aborted) return;
      setEnded(offer.id);
      if (!result) toast(t("This call is no longer ringing."));
      else if (typeof result !== "boolean" && result.id === offer.id && visible()) {
        setJoined(result);
        return;
      }
    } catch (e) {
      if (!ctl.signal.aborted) toastError(asError(e));
    } finally {
      response.current = null;
      if (!ctl.signal.aborted) {
        setBusy(false);
        void calls.refetch();
      }
    }
    if (answer) release();
  };

  if (joined && joinedWorkspace && active)
    return (
      <WorkspaceScope workspace={joinedWorkspace}>
        <AnsweredCall
          key={joined.id}
          offer={joined}
          close={end}
          openChat={() => {
            choose(joinedWorkspace.id);
            go(`/chat/${joined.conversation_id}`);
          }}
        />
      </WorkspaceScope>
    );
  if (!active || !foreground || !offered || offered.id === ended || !ringWorkspace || slot.busy) return null;

  return (
    <Ring
      offer={offered}
      workspace={workspaceName(ringWorkspace, workspaces)}
      busy={busy}
      respond={(answer) => void respond(offered, answer)}
    />
  );
}

function Ring({
  offer,
  workspace,
  busy,
  respond,
}: {
  offer: Call;
  workspace: string;
  busy: boolean;
  respond: (answer: boolean) => void;
}) {
  return (
    <aside
      aria-label={t("Incoming agent call")}
      className="fixed end-4 top-[max(1rem,env(titlebar-area-height,0px))] z-30 w-[min(24rem,calc(100vw-2rem))] rounded-xl border border-line bg-surface p-4 text-fg shadow-lift"
    >
      <div className="flex items-start gap-3" role="status">
        <PhoneIncoming size={20} className="mt-1 shrink-0 text-accent-text" aria-hidden />
        <div className="min-w-0">
          <p className="break-words font-semibold">{t("{name} is calling", { name: offer.agent_name })}</p>
          <p className="break-words text-xs text-mute">{workspace}</p>
          <p className="mt-2 break-words text-sm text-fg2">{offer.reason}</p>
        </div>
      </div>
      <div className="mt-3 flex justify-end gap-2">
        <Button size="sm" disabled={busy} onClick={() => respond(false)}>
          {t("Decline call")}
        </Button>
        <Button kind="primary" size="sm" busy={busy} onClick={() => respond(true)}>
          {t("Answer call")}
        </Button>
      </div>
    </aside>
  );
}

function AnsweredCall({ offer, close, openChat }: { offer: Call; close: () => void; openChat: () => void }) {
  const agent = useOp("agents.get", { id: offer.agent_id });
  const chat = useOp("conversations.get", { id: offer.conversation_id });
  const source = draftStore(useDraftKey(offer.conversation_id));
  const unavailable =
    agent.error ||
    chat.error ||
    (agent.data &&
      chat.data &&
      (agent.data.state !== "active" ||
        agent.data.hidden ||
        chat.data.state !== "open" ||
        chat.data.kind !== "direct" ||
        chat.data.agent_ids.length !== 1 ||
        chat.data.agent_ids[0] !== offer.agent_id));
  useEffect(() => {
    if (!unavailable) return;
    toast(t("The agent or chat is no longer available."));
    close();
  }, [unavailable, close]);
  if (!agent.data || !chat.data || unavailable) return null;
  return (
    <VoiceDialog
      open
      onOpenChange={(open) => {
        if (!open) close();
      }}
      target={{
        conversationId: offer.conversation_id,
        recipients: [agent.data],
        choice: chat.data.choice,
        source,
        incoming: { agentId: offer.agent_id, openChat },
      }}
    />
  );
}
