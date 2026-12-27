/** Evidence is always chosen here, never pasted as an id. Ask only for the source someone opens. */
import { useState } from "react";
import type { PlanEvidence, PlanGoalNow } from "@/contracts";
import { type OpName, useOp, useOperations } from "@/engine";
import { t } from "@/i18n";
import { type Choice, ErrorNote, Field, Input, Select, date } from "@/kit";
import { useCan } from "@/shell/role";

type Source = PlanEvidence["kind"] | "none";

export function useSources(owner: boolean) {
  const can = useCan();
  const { data } = useOperations();
  const available = (...ops: OpName[]) => ops.every((op) => data?.has(op) && can(op));
  const sources: Choice<Source>[] = [];
  if (owner) sources.push({ value: "none", label: t("No link") });
  if (available("tasks.get", "tasks.board")) sources.push({ value: "task", label: t("Finished task") });
  if (available("files.get", "files.list", "files.search")) sources.push({ value: "file", label: t("File") });
  if (available("objects.get", "objects.types", "objects.query"))
    sources.push({ value: "record", label: t("Record") });
  return sources;
}

export function useProof(goal: PlanGoalNow, sources: Choice<Source>[], correcting: boolean) {
  const [selected, setSelected] = useState(sources[0]?.value);
  const [pick, choose] = useState<string>();
  const [search, find] = useState("");
  const [type, changeType] = useState<string>();
  const source = correcting ? "none" : sources.find((o) => o.value === selected)?.value;
  const query = search.trim();
  const tasks = useOp("tasks.board", { focus: "finished", search: query }, { enabled: source === "task" });
  const files = useOp("files.list", {}, { enabled: source === "file" && !query });
  const hits = useOp("files.search", { query, limit: 50 }, { enabled: source === "file" && !!query });
  const types = useOp("objects.types", {}, { enabled: source === "record" });
  const kinds = (types.data ?? [])
    .filter((k) => k.name !== "saved_view")
    .map((k) => ({ value: k.name, label: k.plural }))
    .sort((a, b) => a.label.localeCompare(b.label));
  const kind = kinds.find((k) => k.value === type)?.value;
  const records = useOp(
    "objects.query",
    { type: kind ?? "", search: query || null, sort: [{ field: "updated_at", dir: "desc" }], limit: 50 },
    { enabled: source === "record" && !!kind },
  );
  const result =
    source === "task" ? tasks : source === "file" ? (query ? hits : files) : kind ? records : types;
  const rows: (Choice<string> & { proof: PlanEvidence })[] =
    source === "task"
      ? (tasks.data?.tasks ?? [])
          .filter((o) => o.state === "done")
          .map((o) => ({
            value: o.id,
            label: o.title,
            hint: date(o.ended_at ?? o.updated_at),
            proof: { kind: "task" as const, id: o.id },
          }))
      : source === "file"
        ? (query
            ? (hits.data ?? []).map((h) => h.file)
            : (files.data ?? []).flatMap((e) => (e.file ? [e.file] : []))
          )
            .filter((f) => f.state === "live" && !f.draft && f.withheld == null && !f.missing?.length)
            .map((f) => ({
              // A refresh that shows the next revision must invalidate the selection.
              value: JSON.stringify([f.id, f.version]),
              label: f.path,
              hint: t("Version {n}", { n: f.version }),
              proof: { kind: "file" as const, id: f.id, version: f.version },
            }))
        : (records.data?.rows ?? [])
            .filter((r) => !r.archived && !r.merged_into && r.state !== "draft")
            .map((r) => ({
              value: r.id,
              label: r.title || t("Untitled"),
              hint: date(r.updated_at),
              proof: { kind: "record" as const, id: r.id },
            }));
  const used = new Set(
    goal.notes.flatMap((n) => (n.evidence && n.evidence.kind === source ? [n.evidence.id] : [])),
  );
  const choices = rows.filter((r) => !used.has(r.proof.id));
  const ready =
    source && source !== "none" && result.isSuccess && (source !== "record" || (!!kind && types.isSuccess));
  const evidence = ready ? choices.find((c) => c.value === pick)?.proof : undefined;
  const changed = ready && source === "file" && !!pick && !evidence;
  const reset = () => {
    choose(undefined);
    find("");
  };
  const picker = !correcting && (sources.length > 1 || source !== "none") && (
    <div className="flex flex-col gap-3">
      <div className="flex flex-wrap items-end gap-3">
        <Field
          className="min-w-40 flex-1"
          label={t("Evidence")}
          optional={sources.some((s) => s.value === "none")}
        >
          <Select
            options={sources}
            value={source}
            onChange={(s) => {
              setSelected(s);
              reset();
            }}
          />
        </Field>
        {source === "record" &&
          (types.error ? (
            <ErrorNote error={types.error} onRetry={() => void types.refetch()} />
          ) : (
            <Field className="min-w-40 flex-1" label={t("Record type")}>
              <Select
                options={kinds}
                value={kind}
                placeholder={
                  types.isPending
                    ? t("Loading…")
                    : kinds.length
                      ? t("Choose")
                      : t("Nothing to choose from yet")
                }
                onChange={(v) => {
                  changeType(v);
                  reset();
                }}
              />
            </Field>
          ))}
      </div>
      {source && source !== "none" && (source !== "record" || (!!kind && types.isSuccess)) && (
        <>
          <Input
            type="search"
            placeholder={source === "file" ? t("Search all folders") : t("Search")}
            aria-label={t("Search")}
            value={search}
            onChange={(e) => {
              find(e.target.value);
              choose(undefined);
            }}
          />
          {result.error ? (
            <ErrorNote error={result.error} onRetry={() => void result.refetch()} />
          ) : (
            <Field
              label={t("Link to this entry")}
              error={changed ? t("The chosen file changed or is unavailable. Choose again.") : undefined}
              hint={
                <>
                  {evidence?.kind === "file" && evidence.version != null && (
                    <strong>{t("Version {n}", { n: evidence.version })} · </strong>
                  )}
                  {t("Each item can count once for this goal, even across weeks.")}
                </>
              }
            >
              <Select
                value={evidence ? pick : undefined}
                options={choices}
                onChange={choose}
                disabled={!choices.length}
                placeholder={
                  result.isPending ? t("Loading…") : choices.length ? t("Choose") : t("No unused matches")
                }
              />
            </Field>
          )}
        </>
      )}
    </div>
  );
  return { picker, evidence, valid: source === "none" || !!evidence };
}
