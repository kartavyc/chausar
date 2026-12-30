import type { ReactNode } from "react";
import { EarlierRequest } from "./earlier-request";
import { type Message, useHas, useOp, useWorkspace } from "@/engine";
import { RequiredConnection } from "@/features/connections/required";
import { ErrorNote, Waiting } from "@/kit";
import { useOwner } from "@/shell/role";
import { connectionPending } from "./tool-progress";

// A card outlives the wait that caused it. Never invite a new sign-in
// from a stopped task or a different account's wait in the same chat.
export function ChatConnectionRequest({
  message,
  target,
  expanded,
  children,
}: {
  message: Message;
  target: string;
  expanded?: boolean;
  children?: ReactNode;
}) {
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
  const withMessage = (card: ReactNode) => (
    <>
      {card}
      {children}
    </>
  );
  if (owner === undefined) return withMessage(<Waiting />);
  if (!owner) return withMessage(<RequiredConnection target={target} />);
  if (query.error) return withMessage(<ErrorNote error={query.error} onRetry={() => void query.refetch()} />);
  const run = query.data;
  if (!run && supported && message.run_id) return withMessage(<Waiting />);
  const matched =
    !!run &&
    run.id === message.run_id &&
    run.workspace_id === workspace.id &&
    run.workspace_id === message.workspace_id &&
    run.conversation_id === message.conversation_id &&
    message.sender.kind === "agent" &&
    run.agent_id === message.sender.agent_id;
  const pending = matched && connectionPending(message, target, run);
  return (
    <>
      <RequiredConnection
        target={target}
        chat={{ pending, stopped: matched && run.state === "stopped", workspace: workspace.name }}
      />
      {children && matched && !pending ? (
        <EarlierRequest connection expanded={expanded}>
          {children}
        </EarlierRequest>
      ) : (
        children
      )}
    </>
  );
}
