import { useOp } from "@/engine";
import { Load } from "@/kit";
import { ApprovalCard } from "./card";

/** The request a message or notice points at, live: it shows the answer once there is one. */
export function ApprovalById({ id, all, said }: { id: string; all?: boolean; said?: boolean }) {
  const q = useOp("approvals.get", { id });
  return (
    <Load query={q} rows={2}>
      {(a) => <ApprovalCard approval={a} all={all} said={said} />}
    </Load>
  );
}
