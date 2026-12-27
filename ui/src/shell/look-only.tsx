import { Eye } from "lucide-react";
import { t } from "@/i18n";
import { cx } from "@/kit";

/** Where a box to write in would be, for someone who may only look. */
export function LookOnly({ className }: { className?: string }) {
  return (
    <p
      className={cx(
        "flex items-center gap-2 rounded-lg border border-line px-3 py-2.5 text-sm text-mute",
        className,
      )}
    >
      <Eye size={15} aria-hidden />
      {t("You can look here. Only people who may work here can write.")}
    </p>
  );
}
