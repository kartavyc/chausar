import type { InboxMessage } from "@/contracts";
import { MailCheck } from "lucide-react";
import { useAction, useHas } from "@/engine";
import { t } from "@/i18n";
import { Button } from "@/kit";
import { useOwner } from "@/shell/role";

/** Older engines can treat a delayed search result as proof of failure.
 * Only the explicit positive-match check is safe to offer here. */
export function CheckGmail({
  message,
  route,
  account,
  refresh,
}: {
  message: InboxMessage;
  route?: string | null;
  account?: string;
  refresh: () => void;
}) {
  const owner = useOwner();
  const supported = useHas("inbox.check_gmail");
  const check = useAction("inbox.check_gmail", { quiet: true });
  const meta = message.meta as { reply_route?: unknown; message_id?: unknown } | null;
  if (
    !owner ||
    !supported ||
    !account ||
    !message.receipt_id ||
    !route ||
    meta?.reply_route !== route ||
    !meta.message_id
  )
    return <p className="mt-1 text-sm text-fg2">{t("Check the sent folder before writing again.")}</p>;
  function status() {
    if (check.isPending) return t("Checking for this exact email…");
    if (check.error) {
      switch (check.error.code) {
        case "uncertain":
          return t(
            "No exact match yet. Gmail can take time. Wait and check again before writing another email.",
          );
        case "conflict":
        case "auth_required":
          return t("Check Sent in the original Gmail account. This email wasn’t resent.");
        case "rate_limited":
          return t("Gmail asked us to pause. Try again later.");
        default:
          return t("Couldn’t confirm the send. Check your connection and try again.");
      }
    }
    if (check.data?.delivery === "sent") return t("Found in Gmail Sent.");
    return t("Check whether Gmail sent this email. This won’t send it again.");
  }
  return (
    <div className="mt-2 flex max-w-lg flex-wrap items-center gap-x-3 gap-y-1 rounded-lg border border-line bg-surface p-3">
      <div role="status" className="min-w-0 flex-1 basis-48 text-sm wrap-anywhere">
        <p className="font-medium">{t("Gmail Sent · {account}", { account })}</p>
        <p className="text-fg2">{status()}</p>
      </div>
      <Button
        size="sm"
        disabled={check.isPending}
        onClick={() => check.mutate({ message_id: message.id }, { onSuccess: refresh })}
      >
        <MailCheck aria-hidden size={15} />
        {t("Check Sent")}
      </Button>
    </div>
  );
}
