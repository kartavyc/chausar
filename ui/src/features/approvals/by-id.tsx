import { useOp } from "@/engine";
import { ErrorNote, Load } from "@/kit";
import { useOwner } from "@/shell/role";
import { useMailConfirmation } from "./member-mail";
import { WatchedApproval } from "./watching";

/** The request a message or notice points at, live: it shows the answer once there is one. */
export function ApprovalById({ id, all, said }: { id: string; all?: boolean; said?: boolean }) {
  const q = useOp("approvals.get", { id });
  const owner = useOwner();
  const mail = useMailConfirmation(id, owner === false && !!q.error);
  if (mail && q.error) return <WatchedApproval approval={mail} all={all} said={said} />;
  if (q.error) return <ErrorNote className="my-4" error={q.error} onRetry={() => void q.refetch()} />;
  return (
    <Load query={q} rows={2}>
      {(a) => <WatchedApproval approval={a} all={all} said={said} />}
    </Load>
  );
}
