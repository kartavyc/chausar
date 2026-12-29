import type { Approval } from "@/contracts";
import { useOp } from "@/engine";

export function useMailConfirmation(id: string, enabled: boolean) {
  const query = useOp(
    "tools.call",
    { name: "approvals.mail_confirmation", input: { id } },
    {
      enabled,
      topics: ["approvals", "policies", "devices", "connections", "inbox"],
      every: enabled ? 5000 : undefined,
    },
  );
  if (!enabled || query.error) return;
  const mail = query.data as Approval | null | undefined;
  return mail?.id === id ? mail : undefined;
}
