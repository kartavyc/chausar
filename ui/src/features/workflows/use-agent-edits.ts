import { useMemo, useState } from "react";
import type { WorkflowDefinition, WorkflowView } from "@/contracts";
import { useOp } from "@/engine";
import { t } from "@/i18n";
import { sameValue } from "./drafts";
import { sentences } from "./hands";
import { defOf, edgeId } from "./model";
import type { Editing } from "./use-editing";

/** Compare saved records, before the canvas separates stacked cards or applies local edits. */
function affected(before: WorkflowDefinition, after: WorkflowDefinition) {
  const prior = new Map(before.nodes?.map((n) => [n.id, n]));
  const links = new Set<string>();
  const edges = (d: WorkflowDefinition) =>
    new Map(d.edges?.map((e) => [JSON.stringify([edgeId(e), e.type]), e]));
  const old = edges(before);
  const next = edges(after);
  for (const [a, b] of [
    [old, next],
    [next, old],
  ] as const) {
    for (const [key, edge] of a) {
      if (b.has(key)) continue;
      links.add(edge.from);
      links.add(edge.to);
    }
  }
  const marks = new Map<string, "added" | "changed">();
  const names: string[] = [];
  for (const node of after.nodes ?? []) {
    const previous = prior.get(node.id);
    prior.delete(node.id);
    if (!links.has(node.id) && sameValue(previous, node)) continue;
    marks.set(node.id, previous ? "changed" : "added");
    names.push(node.title?.trim() || node.id);
  }
  return {
    marks,
    names,
    lines: links.size > 0,
    removed: Array.from(prior.values(), (n) => n.title?.trim() || n.id),
  };
}

/** workflows.get and workflows.versions refresh on the same events, in either order.
 * The same writer can keep saving into one version, so its number alone isn't enough. */
export function useAgentEdits(view: WorkflowView, editing: Editing, canBrowse: boolean) {
  const [{ seen, before }, setPair] = useState<{ seen: WorkflowView; before?: WorkflowView }>({ seen: view });
  if (view.revision > seen.revision) setPair({ seen: view, before: seen });
  const enabled = Boolean(
    canBrowse &&
    before &&
    before.workspace_id === view.workspace_id &&
    before.id === view.id &&
    before.hash !== view.hash &&
    seen.revision === view.revision &&
    seen.hash === view.hash &&
    view.shown_version === view.version &&
    view.hands?.some((h) => h.part === "wrote" && h.who.startsWith("agent:")),
  );
  const history = useOp("workflows.versions", { id: view.id }, { enabled });
  const [head, prior] = history.data ?? [];
  const verified =
    enabled &&
    !history.error &&
    head?.workflow_id === view.id &&
    head.version === view.version &&
    head.hash === view.hash &&
    head.by.startsWith("agent:");

  // A refresh can skip another writer's save. In that case compare with the actual predecessor.
  const skipped =
    verified &&
    before &&
    before.version !== view.version &&
    view.revision > before.revision + 1 &&
    (before.version !== prior?.version || before.hash !== prior.hash);
  const previous = useOp(
    "workflows.get",
    { id: view.id, version: prior?.version ?? null },
    { enabled: !!skipped && prior?.workflow_id === view.id },
  );
  const base = !skipped
    ? before
    : prior?.workflow_id === view.id &&
        !previous.error &&
        previous.data?.id === view.id &&
        previous.data.workspace_id === view.workspace_id &&
        previous.data.shown_version === prior.version &&
        previous.data.hash === prior.hash
      ? previous.data
      : undefined;
  const changes = useMemo(
    () => (verified && base ? affected(base.definition, view.definition) : undefined),
    [verified, base, view.definition],
  );
  // The editor adopts a clean refresh in an effect. Never paint its changes on a different draft.
  const local = editing.saving !== "saved";
  const compared = local ? editing.saved : editing.def;
  const matches = useMemo(
    () => !!changes && sameValue(compared, defOf(view.definition)),
    [changes, compared, view.definition],
  );
  if (!changes || !base || (!local && !matches)) return;
  if (local && matches && editing.saving !== "clash") return;
  const { marks, names, removed } = changes;
  return {
    marks: local ? undefined : marks,
    revision: view.revision,
    before: base.definition,
    after: view.definition,
    lines: changes.lines,
    message: sentences([
      names.length ? t("An agent updated {steps}.", { steps: names.join(", ") }) : undefined,
      removed.length ? t("An agent removed {steps}.", { steps: removed.join(", ") }) : undefined,
      !names.length && !removed.length && t("An agent updated the workflow."),
      local && t("Your draft is unchanged."),
    ]),
  };
}
