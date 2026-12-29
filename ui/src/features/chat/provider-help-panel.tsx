import { useQuery } from "@tanstack/react-query";
import {
  opQuery,
  type EngineError,
  type Message,
  type PartSignal,
  useEngine,
  useHas,
  useOp,
  useSignal,
  useWorkspace,
} from "@/engine";
import { t } from "@/i18n";
import { Button, Empty, ErrorNote, Waiting } from "@/kit";
import type { PanelProps } from "@/shell/feature";
import { useRoomy } from "@/shell/layout";
import { closePanel, Panel } from "@/shell/panel";
import { usePanelNotes } from "@/shell/panel-tabs";
import { useMay } from "@/shell/role";
import { go } from "@/shell/router";
import { ProviderHelpDetails, providerHelpSummary } from "./provider-help";
import { isProviderReplyThread, providerHelpPart, providerHelpSource } from "./provider-help-source";
import { usePanelChat } from "./side-panel-chat";

const topics = ["conversations", "agents", "devices", "workspaces"];
const unavailable = () => <Empty title={t("This helper report is unavailable in this chat.")} />;

export default function ProviderHelpPanel({ id }: PanelProps) {
  const source = providerHelpSource(id);
  const current = usePanelChat();
  const workspace = useWorkspace().id;
  const mayRead = useMay("messages.get");
  const supported = useHas("messages.get");
  const inRoom = source && source.room === current && mayRead && supported;
  const fromThread = inRoom && source.chat !== current;
  const mayReadChat = useMay("conversations.get");
  const hasChat = useHas("conversations.get");
  const verify = !!fromThread && mayReadChat && hasChat;
  const anchor = useOp("conversations.get", { id: current ?? "" }, { enabled: verify, topics });
  const thread = useOp("conversations.get", { id: source?.chat ?? "" }, { enabled: verify, topics });
  const related =
    verify &&
    !anchor.error &&
    !thread.error &&
    anchor.data?.id === current &&
    anchor.data?.workspace_id === workspace &&
    thread.data?.id === source?.chat &&
    thread.data &&
    isProviderReplyThread(anchor.data, thread.data);
  if (source && inRoom && (!fromThread || related)) return <Report source={source} workspace={workspace} />;
  const waiting = verify && !anchor.error && !thread.error && (!anchor.data || !thread.data);
  const label = t("Provider helper");
  return (
    <Panel title={label} tabTitle={label}>
      {waiting ? <Waiting /> : unavailable()}
    </Panel>
  );
}

function Report({
  source,
  workspace,
}: {
  source: NonNullable<ReturnType<typeof providerHelpSource>>;
  workspace: string;
}) {
  const query = useQuery<Message, EngineError>({
    ...opQuery(useEngine(), workspace, "messages.get", { id: source.message }, topics),
    refetchOnMount: "always",
    // Part signals are best effort. A dropped last signal must not leave a
    // panel stuck on Working after a reconnect or failed parent turn.
    refetchInterval: ({ state }) => (!state.error && state.data?.state === "writing" ? 2500 : false),
  });
  useSignal(source.chat, (signal) => {
    if (signal.kind !== "part" || signal.workspace_id !== workspace) return;
    const part = signal.data as PartSignal | null;
    if (part?.message_id === source.message && part.index === source.index) void query.refetch();
  });
  const tools = usePanelNotes();
  const roomy = useRoomy();
  const message = query.isFetchedAfterMount && !query.error ? query.data : undefined;
  const step = message ? providerHelpPart(message, source, workspace) : undefined;
  const summary = step ? providerHelpSummary(step) : undefined;
  const label = summary?.name ?? t("Provider helper");
  const back = () => {
    if (tools) tools.close("chat");
    const beside = source.chat !== source.room;
    if (!beside && (!tools || !roomy)) closePanel();
    const params = new URLSearchParams(window.location.search);
    if (beside) {
      params.set("panel", "conversation:" + source.chat);
      params.set("side-message", source.chat + ":" + source.message);
    } else params.set("message", source.message);
    go(window.location.pathname + "?" + params, { replace: true });
  };
  return (
    <Panel title={label} tabTitle={label}>
      {summary ? (
        <div className="space-y-4">
          <ProviderHelpDetails summary={summary} />
          <Button size="sm" onClick={back}>
            {t("Back to the reply")}
          </Button>
        </div>
      ) : message || (query.error && ["not_found", "denied"].includes(query.error.code)) ? (
        unavailable()
      ) : query.error ? (
        <ErrorNote error={query.error} onRetry={() => void query.refetch()} />
      ) : (
        <Waiting />
      )}
    </Panel>
  );
}
