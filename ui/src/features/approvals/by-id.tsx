import type { Approval, Message } from "@/contracts";
import { useOp } from "@/engine";
import { ErrorNote, Load } from "@/kit";
import { useOwner } from "@/shell/role";
import { useMailConfirmation } from "./member-mail";
import { requestedHere } from "./who";
import { WatchedApproval } from "./watching";

/** The request a message or notice points at, live: it shows the answer once there is one. */
export function ApprovalById({
  id,
  all,
  said,
  message,
}: {
  id: string;
  all?: boolean;
  said?: boolean;
  message?: Message;
}) {
  const q = useOp("approvals.get", { id });
  const owner = useOwner();
  const mail = useMailConfirmation(id, owner === false && !!q.error);
  const show = (a: Approval) =>
    a.id === id && (!message || requestedHere(a, message)) ? (
      <WatchedApproval approval={a} all={all} said={said} />
    ) : null;
  if (mail && q.error) return show(mail);
  if (q.error) return <ErrorNote className="my-4" error={q.error} onRetry={() => void q.refetch()} />;
  return (
    <Load query={q} rows={2}>
      {show}
    </Load>
  );
}
