import type { WorkflowChange, WorkflowDefinition } from "@/contracts";
import { t } from "@/i18n";
import { Button, Dialog } from "@/kit";
import { MediaPrices } from "../workflow-media/cost";
import { Changes } from "./changes";
import { sameValue } from "./drafts";
import type { useAgentEdits } from "./use-agent-edits";

type Edits = NonNullable<ReturnType<typeof useAgentEdits>>;

// Two saves can share a version number. Compare the actual snapshots behind the marks.
function changedFields(before: object, after: object) {
  const old = new Map(Object.entries(before));
  const next = new Map(Object.entries(after));
  const changed = new Set([...old.keys(), ...next.keys()]);
  for (const key of changed) if (sameValue(old.get(key), next.get(key))) changed.delete(key);
  const fields = (values: Map<string, unknown>) =>
    Object.fromEntries([...values].filter(([key]) => changed.has(key)));
  return { before: fields(old), after: fields(next) };
}

export function savedChanges(before: WorkflowDefinition, after: WorkflowDefinition, lines: boolean) {
  const prior = new Map(before.nodes?.map((n) => [n.id, n]));
  const list: WorkflowChange[] = [];
  for (const n of after.nodes ?? []) {
    const old = prior.get(n.id);
    prior.delete(n.id);
    const step = n.title?.trim() || n.id;
    if (!old) {
      list.push({ kind: "added", node: n.id, text: t("Added step {step}", { step }), after: n });
    } else if (!sameValue(old, n)) {
      const was = old.title?.trim() || old.id;
      list.push({
        kind: "changed",
        node: n.id,
        text:
          was === step
            ? t("Changed step {step}", { step })
            : t("Renamed {before} to {after}", { before: was, after: step }),
        ...changedFields(old, n),
      });
    }
  }
  for (const n of prior.values()) {
    list.push({
      kind: "removed",
      text: t("Removed step {step}", { step: n.title?.trim() || n.id }),
      before: n,
    });
  }
  if (lines)
    list.push({
      kind: "changed",
      text: t("Changed connections between steps"),
      before: before.edges,
      after: after.edges,
    });
  const settings = (d: WorkflowDefinition) => ({ inputs: d.inputs, settings: d.settings });
  if (!sameValue(settings(before), settings(after)))
    list.push({
      kind: "settings",
      text: t("Changed workflow settings or inputs"),
      ...changedFields(settings(before), settings(after)),
    });
  return list;
}

export function AgentReview({
  edits,
  pick,
  open,
  read,
}: {
  edits?: Edits;
  pick: (id: string) => void;
  open: boolean;
  read: (revision?: number) => void;
}) {
  const changes = open && edits ? savedChanges(edits.before, edits.after, edits.lines) : [];
  const changed = new Set(changes.map((c) => c.node));
  return (
    <div
      className={
        edits ? "flex shrink-0 items-center gap-2 border-b border-line px-4 py-1.5 text-sm" : "sr-only"
      }
    >
      <p role="status" aria-atomic="true" className="max-h-16 min-w-0 flex-1 overflow-auto wrap-anywhere">
        {edits && <span key={edits.revision}>{edits.message}</span>}
      </p>
      {edits && (
        <Button size="sm" onClick={() => read(edits.revision)}>
          {t("Review changes")}
        </Button>
      )}
      {open && edits && (
        <Dialog open title={t("Saved by an agent")} onOpenChange={(value) => !value && read()}>
          {!edits.marks && <p>{t("Your draft is unchanged.")}</p>}
          {changes.length ? (
            <Changes
              list={changes}
              describe={(item) => item.text}
              onPick={
                edits.marks
                  ? (id) => {
                      read();
                      pick(id);
                    }
                  : undefined
              }
            />
          ) : (
            <p>{edits.message}</p>
          )}
          <MediaPrices steps={edits.after.nodes?.filter((n) => changed.has(n.id))} />
        </Dialog>
      )}
    </div>
  );
}
