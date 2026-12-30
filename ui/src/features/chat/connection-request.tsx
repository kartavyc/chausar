import { type Message, useHas, useOp, useWorkspace } from "@/engine";
import { RequiredConnection } from "@/features/connections/required";
import { ErrorNote, Waiting } from "@/kit";
import { useOwner } from "@/shell/role";
import { connectionPending } from "./tool-progress";

// A card outlives the wait that caused it. Never invite a new sign-in
// from a stopped task or a different account's wait in the same chat.
export function ChatConnectionRequest({ message, target }: { message: Message; target: string }) {
  const workspace = useWorkspace();
  const owner = useOwner();
  const supported = useHas("runs.get");
  const query = useOp(
    "runs.get",
    { id: message.run_id ?? "" },
    {
      enabled: !!owner && !!message.run_id,
      topics: ["runs", "run_waits"],
    },
  );
  if (owner === undefined) return <Waiting />;
  if (!owner) return <RequiredConnection target={target} />;
  if (query.error) return <ErrorNote error={query.error} onRetry={() => void query.refetch()} />;
  const run = query.data;
  if (!run && supported && message.run_id) return <Waiting />;
  const pending =
    !!run &&
    run.id === message.run_id &&
    run.workspace_id === workspace.id &&
    run.workspace_id === message.workspace_id &&
    run.conversation_id === message.conversation_id &&
    message.sender.kind === "agent" &&
    run.agent_id === message.sender.agent_id &&
    connectionPending(message, target, run);
  return <RequiredConnection target={target} chat={{ pending, workspace: workspace.name }} />;
}
