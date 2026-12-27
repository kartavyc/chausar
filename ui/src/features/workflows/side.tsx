import { X } from "lucide-react";
import { type ReactNode } from "react";
import { t } from "@/i18n";
import { IconButton, cx } from "@/kit";
import { Sheet } from "@/kit/overlay";
import { useRoomy } from "@/shell/layout";

/** What is beside the canvas: a step, the runs, the versions. A sheet where there is no room. */
export function Side({
  title,
  lead,
  actions,
  onClose,
  children,
  flush,
}: {
  title: ReactNode;
  lead?: ReactNode;
  actions?: ReactNode;
  onClose: () => void;
  children: ReactNode;
  flush?: boolean;
}) {
  const roomy = useRoomy();
  const body = (
    <>
      <header className="flex min-h-12 shrink-0 items-center gap-2 border-b border-line py-1.5 pl-4 pr-2">
        {lead}
        <div className="min-w-0 flex-1 font-semibold">{title}</div>
        {actions}
        {/* In a sheet this takes the first focus, so that opening a step does not begin by renaming it. */}
        <IconButton icon={X} label={t("Close")} onClick={onClose} plainTip={!roomy} autoFocus={!roomy} />
      </header>
      <div className={cx("min-h-0 flex-1 overflow-y-auto", !flush && "px-4 py-4")}>{children}</div>
    </>
  );
  if (!roomy)
    return (
      <Sheet open onOpenChange={(o) => !o && onClose()} title={t("Details")}>
        <div className="flex h-full min-h-0 flex-col">{body}</div>
      </Sheet>
    );
  return (
    <aside
      aria-label={t("Details")}
      className="flex w-96 min-w-0 shrink-0 flex-col border-l border-line bg-bg wide:w-[26rem]"
    >
      {body}
    </aside>
  );
}
