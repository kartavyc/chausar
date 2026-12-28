/** Put one task away from the lists of a chat, and bring it back. The engine checks both again. */
import { Archive, ArchiveRestore } from "lucide-react";
import type { Task } from "@/contracts";
import { useAction, useHas } from "@/engine";
import { t } from "@/i18n";
import { Button } from "@/kit";
import { useMay } from "@/shell/role";

type Item = Pick<Task, "id" | "state" | "updated_at" | "archived_at">;

export function ArchiveTask({
  task,
  disabled,
  size,
  done,
}: {
  task: Item;
  disabled?: boolean;
  size?: "sm";
  done?: () => void;
}) {
  const has = useHas("tasks.archive");
  const mayArchive = useMay("tasks.archive");
  const mayRestore = useMay("tasks.restore");
  const archive = useAction("tasks.archive", { onSuccess: done });
  const restore = useAction("tasks.restore", { onSuccess: done });
  if (!has) return null;
  if (task.archived_at != null)
    return mayRestore ? (
      <Button
        kind="primary"
        icon={ArchiveRestore}
        size={size}
        disabled={disabled}
        busy={restore.isPending}
        onClick={() => restore.mutate({ id: task.id })}
      >
        {t("Restore")}
      </Button>
    ) : null;
  // Work that is going on, or starts by itself, has to be stopped or dropped first.
  if (!mayArchive || task.state === "working" || task.state === "waiting") return null;
  return (
    <Button
      kind="ghost"
      icon={Archive}
      size={size}
      disabled={disabled}
      busy={archive.isPending}
      onClick={() => archive.mutate({ id: task.id, expected_update: task.updated_at })}
    >
      {t("Archive")}
    </Button>
  );
}
