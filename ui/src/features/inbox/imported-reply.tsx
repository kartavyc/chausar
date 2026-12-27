import type { InboxMessage } from "@/contracts";
import { useAction } from "@/engine";
import { t } from "@/i18n";
import { Button } from "@/kit";
import { useOwner } from "@/shell/role";

export function needsImportedReview(message: InboxMessage): boolean {
  const meta = message.meta as { imported_send_review?: number } | null;
  return (
    message.direction === "out" &&
    message.delivery === "uncertain" &&
    !message.receipt_id &&
    meta?.imported_send_review === 1
  );
}

export function ImportedReplyReview({ id, refresh }: { id: string; refresh: () => void }) {
  const owner = useOwner();
  const settle = useAction("inbox.settle_imported_reply", { onSuccess: refresh });
  return (
    <div className="mt-2 rounded-lg bg-wait-soft p-3 text-sm">
      <p>{t("Check whether this imported reply was sent in the original conversation.")}</p>
      {owner && (
        <div className="mt-2 flex flex-wrap gap-2">
          <Button
            size="sm"
            busy={settle.isPending}
            onClick={() => settle.mutate({ message_id: id, sent: true })}
          >
            {t("Mark as sent")}
          </Button>
          <Button
            size="sm"
            kind="ghost"
            busy={settle.isPending}
            onClick={() => settle.mutate({ message_id: id, sent: false })}
          >
            {t("Mark as not sent")}
          </Button>
        </div>
      )}
    </div>
  );
}
