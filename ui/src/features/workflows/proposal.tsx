import { useMemo, useState } from "react";
import type { WorkflowChange, WorkflowDraft, WorkflowDrafted } from "@/contracts";
import { t } from "@/i18n";
import { Button, Dialog, Segmented, Select } from "@/kit";
import { useNarrow } from "@/shell/layout";
import { MediaPrices } from "../workflow-media/cost";
import { agentFocus, suggestionKey } from "./agent-focus";
import { Canvas } from "./canvas";
import { Changes } from "./changes";
import { type Def, defOf, find } from "./model";
import { useNames } from "./names";
import { Outline } from "./outline";
import { problemWords } from "./tool-input-words";
import { detail, nameOf } from "./words";

// The engine names the changed fields. Add the actual settings of new and
// removed steps, which have no field-level diff to expand.
export function proposedChanges(base: Def, next: Def, changes: WorkflowChange[]) {
  const sources = new Set<string>();
  const connections = (c: WorkflowChange) =>
    c.kind === "connected" || c.kind === "disconnected" || c.field === "edges.type";
  return changes
    .filter((change) => {
      if (!change.node || !connections(change)) return true;
      if (sources.has(change.node)) return false;
      sources.add(change.node);
      return true;
    })
    .map((change) => {
      const { kind, node, field } = change;
      const old = find(base, node);
      const step = find(next, node);
      const name = nameOf(step ?? old);
      if (kind === "added") return { ...change, text: t("Added step {step}", { step: name }), after: step };
      if (kind === "removed")
        return { ...change, text: t("Removed step {step}", { step: name }), before: old };
      if (kind === "settings")
        return {
          ...change,
          text: [t("Changed workflow settings or inputs"), field].filter(Boolean).join(" · "),
        };
      if (connections(change)) {
        const links = (d: Def) =>
          d.edges
            .filter((e) => e.from === node)
            .map((e) =>
              [nameOf(find(d, e.from)), e.port, "→", nameOf(find(d, e.to)), e.type].filter(Boolean).join(" "),
            )
            .join("\n");
        const before = links(base);
        const after = links(next);
        return {
          ...change,
          text: t("Changed connections from {step}", { step: name }),
          before: before || undefined,
          after: after || undefined,
        };
      }
      if (field === "title")
        return { ...change, text: t("Renamed {before} to {after}", { before: nameOf(old), after: name }) };
      const key = field?.split(".").at(-1)?.replaceAll("_", " ");
      const label = key && t(key.charAt(0).toUpperCase() + key.slice(1));
      return {
        ...change,
        text: [t("Changed step {step}", { step: name }), label].filter(Boolean).join(" · "),
      };
    });
}

type Snapshot = WorkflowDraft & { draft: WorkflowDrafted };

export function Proposal({ base, draft, stale }: { base: Def; draft: Snapshot; stale: boolean }) {
  const [preview, show] = useState<{ id?: string }>();
  const next = useMemo(() => defOf(draft.draft.definition), [draft.draft.definition]);
  const changes = proposedChanges(base, next, draft.draft.changes);
  return (
    <>
      <section>
        <h3 className="font-medium">
          {draft.state === "writing" ? t("Changes the agent is considering") : t("What would change")}
        </h3>
        <p className="mt-1 text-sm text-fg2">{t("Preview only. This suggestion has not been saved.")}</p>
        <Button size="sm" className="my-2" onClick={() => show({})}>
          {t("Preview steps")}
        </Button>
        <Changes list={changes} describe={(c) => c.text} onPick={(id) => show({ id })} showRemoved />
      </section>
      <MediaPrices settings={next.settings} steps={next.nodes} pick={(id) => show({ id })} />
      {preview && (
        <Dialog
          open
          title={t("Preview steps")}
          width="lg"
          onOpenChange={(open) => !open && show(undefined)}
          about={
            stale
              ? t("The workflow changed while the agent was writing. Ask again to review a fresh suggestion.")
              : t("Preview only. This suggestion has not been saved.")
          }
        >
          <DraftGraph draft={draft} base={base} initial={preview.id} />
        </Dialog>
      )}
    </>
  );
}

/** Both versions are read-only. Showing a step must not select anything in the editor. */
export function DraftGraph({ draft, base, initial }: { draft: Snapshot; base?: Def; initial?: string }) {
  const names = useNames();
  const narrow = useNarrow();
  const next = useMemo(() => defOf(draft.draft.definition), [draft.draft.definition]);
  const [side, choose] = useState<"before" | "after">(
    base && initial && !find(next, initial) ? "before" : "after",
  );
  const [picked, select] = useState<string[]>(initial ? [initial] : []);
  const def = side === "before" && base ? base : next;
  const step = find(def, picked[0]);
  const agentChanges = base
    ? side === "before"
      ? agentFocus(base, base, draft)
      : [...new Set(draft.draft.changes.flatMap((c) => (c.node && find(next, c.node) ? [c.node] : [])))]
    : next.nodes.map((n) => n.id);
  const options = def.nodes.map((n, i) => ({ value: n.id, label: `${i + 1}. ${nameOf(n)}` }));
  const graph = {
    def,
    names,
    selected: step ? picked : [],
    onSelect: select,
    agentChanges,
    problems: side === "after" ? draft.draft.problems.map(problemWords) : [],
  };
  return (
    <div className="flex min-w-0 flex-col gap-3">
      <div className="flex min-w-0 flex-wrap items-center gap-2">
        {base && (
          <Segmented
            label={t("Preview view")}
            value={side}
            onChange={choose}
            options={[
              { value: "before", label: t("Before") },
              { value: "after", label: t("After") },
            ]}
          />
        )}
        {!!def.nodes.length && (
          <div className="min-w-0 flex-1">
            <Select
              label={t("Show the step")}
              placeholder={t("Show the step")}
              value={step?.id}
              onChange={(id) => select([id])}
              options={options}
            />
          </div>
        )}
      </div>
      {narrow ? (
        <Outline {...graph} />
      ) : (
        <div className="h-[min(45vh,26rem)] overflow-hidden rounded-lg border border-line">
          <Canvas small {...graph} agentSuggestion={side === "after" ? suggestionKey(draft) : undefined} />
        </div>
      )}
      {step && (
        <div className="text-sm wrap-anywhere">
          <p className="font-medium">{nameOf(step)}</p>
          <p className="whitespace-pre-wrap text-fg2">{detail(step, def, names)}</p>
          <details className="mt-1">
            <summary className="cursor-pointer">{t("Details")}</summary>
            <pre className="max-h-44 overflow-auto whitespace-pre-wrap">{JSON.stringify(step, null, 2)}</pre>
          </details>
        </div>
      )}
    </div>
  );
}
