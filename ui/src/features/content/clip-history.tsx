/** Undo only the uninterrupted series of clip edits made here. A teammate's save,
 * a manual restore or another kind of edit ends the series. */
import { Undo2, Redo2 } from "lucide-react";
import { useState } from "react";
import type { ContentProject, TimelineEdit } from "@/contracts";
import { useAction, usePatch } from "@/engine";
import { t } from "@/i18n";
import { Button, ErrorNote, toast } from "@/kit";
import { useCan } from "@/shell/role";

type History = { head: number; past: number[]; future: number[] };
export function useClipHistory(p: ContentProject, committed: (version: number, clear: boolean) => void) {
  const can = useCan();
  const patch = usePatch();
  const [log, setLog] = useState<History>();
  const edit = useAction("content.timeline_edit", { quiet: true });
  const restore = useAction("content.project_restore", { quiet: true });
  const live = log?.head === p.version && p.state === "draft" ? log : undefined;
  const busy = edit.isPending || restore.isPending;
  function finish(saved: ContentProject, past: number[], future: number[], clear: boolean) {
    patch("content.project_get", { id: saved.id }, (old) => (old.version < saved.version ? saved : old));
    setLog({ head: saved.version, past, future });
    committed(saved.version, clear);
    toast({ title: t("Saved as a new version"), tone: "done" });
  }
  function change(input: TimelineEdit) {
    if (busy || input.version !== p.version || input.project_id !== p.id) return;
    restore.reset();
    edit.mutate(input, {
      onSuccess: (saved) =>
        finish(
          saved,
          [...(live?.past ?? []), p.version],
          [],
          input.edits.some((e) => e.edit === "delete"),
        ),
    });
  }
  function record(saved: ContentProject, fromVersion: number) {
    finish(saved, [...(live?.past ?? []), fromVersion], [], true);
  }
  function back(undo: boolean) {
    if (!live || busy) return;
    const { past, future } = live;
    const target = (undo ? past : future).at(-1);
    if (!target) return;
    edit.reset();
    restore.mutate(
      { id: p.id, version: target, expected_version: p.version },
      {
        onSuccess: (saved) =>
          finish(
            saved,
            undo ? past.slice(0, -1) : [...past, p.version],
            undo ? [...future, p.version] : future.slice(0, -1),
            true,
          ),
      },
    );
  }
  const controls = live && can("content.project_restore") && can("content.timeline_edit") && (
    <div className="mb-2 flex flex-wrap items-center gap-2">
      <Button size="sm" icon={Undo2} disabled={busy || !live.past.length} onClick={() => back(true)}>
        {t("Undo clip edit")}
      </Button>
      <Button size="sm" icon={Redo2} disabled={busy || !live.future.length} onClick={() => back(false)}>
        {t("Redo clip edit")}
      </Button>
      <span className="text-xs text-fg2">
        {t("Clips and captions go back together. Each change saves a version.")}
      </span>
    </div>
  );
  const error = restore.error ?? edit.error;
  return { busy, change, record, controls, error: error && <ErrorNote error={error} /> };
}
