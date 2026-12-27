import type { InboxMessage, ThreadView } from "@/contracts";
import { MailCheck } from "lucide-react";
import { useAction, useHas } from "@/engine";
import { t } from "@/i18n";
import { Button } from "@/kit";
import { useOwner } from "@/shell/role";

export const mailChannel = (channel: string) => ["gmail", "outlook", "mail"].includes(channel);

export function repeatsPendingEmail(view: ThreadView, text: string) {
  return (
    mailChannel(view.thread.channel) &&
    view.messages.some(
      (m) =>
        m.direction === "out" &&
        m.delivery === "uncertain" &&
        m.text.trim() === text.trim() &&
        !m.attachments.length,
    )
  );
}

export function CheckSent({
  message,
  view,
  account,
  refresh,
}: {
  message: InboxMessage;
  view: ThreadView;
  account?: string;
  refresh: () => void;
}) {
  const owner = useOwner();
  const channel = view.thread.channel;
  const op = channel === "gmail" ? "inbox.check_gmail" : "inbox.check_sent";
  const supported = useHas(op);
  const check = useAction(op, { quiet: true });
  // Older engines could clear an uncertain receipt on a missing search result.
  // Only Gmail had a safe check before per-attempt versions were available.
  const offer = view.sent_checks?.find((x) => x.message_id === message.id);
  const legacy = channel === "gmail" && view.sent_checks === undefined;
  const from = offer?.account ?? (legacy ? account : undefined);
  const meta = message.meta as { reply_route?: unknown; message_id?: unknown } | null;
  if (!owner)
    return owner === false ? (
      <p className="mt-1 text-sm text-fg2">{t("Ask the owner to check Sent before repeating this email.")}</p>
    ) : null;
  if (
    !supported ||
    !from ||
    (!legacy && !offer?.version) ||
    !message.receipt_id ||
    !view.route ||
    meta?.reply_route !== view.route ||
    !meta.message_id
  )
    return (
      <p className="mt-1 text-sm text-fg2">
        {t("Check the sent folder before writing again.")}{" "}
        {t("If you know the result, record it on the receipt in Activity.")}
      </p>
    );

  function status() {
    if (check.isPending) return t("Checking for this exact email…");
    if (check.error) {
      switch (check.error.code) {
        case "uncertain":
          if (channel === "outlook")
            return t(
              "No exact match yet. Outlook can take time or change the message ID. Check Sent Items before sending again.",
            );
          if (channel === "mail")
            return t(
              "No exact match yet. Some mailboxes save copies late or skip them. Check Sent before sending again.",
            );
          return t(
            "No exact match yet. Gmail can take time. Wait and check again before writing another email.",
          );
        case "conflict":
        case "auth_required":
          return t("Check the original account and receipt. This email wasn’t resent.");
        case "rate_limited":
          return t("The mail service asked us to pause. Try again later.");
        default:
          return t("Couldn’t confirm the send. Check your connection and try again.");
      }
    }
    if (check.data?.delivery === "sent") return t("Found in Sent.");
    return t("Check for this exact email. This won’t send it again.");
  }
  return (
    <div className="mt-2 flex max-w-lg flex-wrap items-center gap-x-3 gap-y-2 rounded-lg border border-line bg-surface p-3">
      <div role="status" className="min-w-0 flex-1 basis-52 text-sm wrap-anywhere">
        <p className="font-medium">
          {channel === "gmail"
            ? t("Gmail Sent · {account}", { account: from })
            : channel === "outlook"
              ? t("Outlook Sent Items · {account}", { account: from })
              : t("Sent · {account}", { account: from })}
        </p>
        <p className="text-fg2">{status()}</p>
      </div>
      <Button
        size="sm"
        kind="primary"
        busy={check.isPending}
        onClick={() =>
          check.mutate(
            { message_id: message.id, version: offer?.version },
            {
              onSuccess: refresh,
              onError: (error) => {
                if (error.code === "conflict") refresh();
              },
            },
          )
        }
      >
        <MailCheck aria-hidden size={15} />
        {t("Check Sent")}
      </Button>
      {check.error && (
        <p className="basis-full text-sm text-fg2">
          {t("If you know the result, record it on the receipt in Activity.")}
        </p>
      )}
    </div>
  );
}
