import { FileWarning } from "lucide-react";
import type { InboxMessage } from "@/contracts";
import { t } from "@/i18n";

/** Said under an email whose words could not all be fetched, so nobody answers half of it unknowingly. */
export function Incomplete({ m }: { m: Pick<InboxMessage, "direction" | "meta"> }) {
  const meta = m.meta as { body_incomplete?: unknown } | null;
  if (m.direction !== "in" || meta?.body_incomplete !== true) return null;
  return (
    <p role="note" className="mt-2 flex items-start gap-2 border-t border-line pt-2 text-sm text-fg2">
      <FileWarning size={16} aria-hidden className="mt-0.5 shrink-0" />
      <span className="min-w-0 wrap-anywhere">
        {t("Some of this email's text may be missing here. Open it in your mailbox to read all of it.")}
      </span>
    </p>
  );
}
