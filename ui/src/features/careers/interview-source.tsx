import type { Reference } from "@/contracts";
import { t } from "@/i18n";
import { date } from "@/kit";
import { useNarrow } from "@/shell/layout";

function sourceLine({ source, dated }: Reference) {
  const day = date(dated);
  if (source === "email") return t("Time set by an email dated {day}", { day });
  if (source === "invitation") return t("Time set by a calendar invitation dated {day}", { day });
  if (source === "message") return t("Time set by a message dated {day}", { day });
  return t("Time set by {source} dated {day}", { source, day });
}

export function InterviewSource({ reference, review }: { reference: Reference; review: boolean }) {
  const narrow = useNarrow();
  return (
    <details className="text-sm text-fg2 wrap-anywhere" open={review && !narrow}>
      <summary className="cursor-pointer">{sourceLine(reference)}</summary>
      <p className="select-text">{t("Reference {ref}", { ref: reference.id })}</p>
    </details>
  );
}
