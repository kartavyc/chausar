import type { FieldDef, Object as Obj } from "@/contracts";
import { type EngineError, useOp, useWorkspace } from "@/engine";
import { t } from "@/i18n";
import { Button, ErrorNote, StateLabel } from "@/kit";
import { useCan } from "@/shell/role";
import { Value } from "../records/value";
import { LEAD_STATES, WORDS, leadSource, tagNames } from "./words";

// A duplicate field also reports a conflict, but needs a correction, not a reload.
export function versionConflict(error: Pick<EngineError, "code" | "data"> | null) {
  const data = error?.data;
  return (
    error?.code === "conflict" &&
    typeof data === "object" &&
    data !== null &&
    "version" in data &&
    typeof data.version === "number"
  );
}

type Fields = Record<string, unknown>;
const same = (a: unknown, b: unknown) => JSON.stringify(a ?? null) === JSON.stringify(b ?? null);

// Start with the latest saved fields. Only carry forward what this person typed,
// including deliberate clears. Removing a tag cannot remove another person's addition.
export function carryEdits(opened: Fields, draft: Fields, latest: Fields): Fields {
  const next = { ...latest };
  for (const key of Object.keys(draft)) {
    if (same(opened[key], draft[key])) continue;
    if (key === "tags" && Array.isArray(draft[key])) {
      const before = tagNames(opened.tags);
      const mine = tagNames(draft.tags);
      const kept = tagNames(latest.tags).filter((tag) => !before.includes(tag) || mine.includes(tag));
      next.tags = [...new Set([...kept, ...mine.filter((tag) => !before.includes(tag))])];
    } else next[key] = draft[key];
  }
  return next;
}

type Props = {
  opened: Obj;
  fields: FieldDef[];
  update?: boolean;
  accept: (record: Obj) => void;
};

export function ReviewEdit({ opened, fields, update, accept }: Props) {
  const workspace = useWorkspace();
  const may = useCan();
  const permitted =
    workspace.id === opened.workspace_id &&
    may("objects.get") &&
    may(update ? "objects.create" : "objects.update");
  const q = useOp("objects.get", { id: opened.id }, { enabled: permitted, topics: ["devices", "privacy"] });
  const kind = useOp(
    "objects.type_get",
    { name: opened.type },
    { enabled: permitted && !!update && may("objects.type_get") },
  );
  const latest = q.data;
  const shown =
    update && !kind.error ? (kind.data?.fields.filter((f) => !f.removed && f.kind !== "json") ?? []) : fields;
  if (!permitted) return <p role="alert">{t("Check your workspace and editing access before saving.")}</p>;
  if (q.error) return <ErrorNote error={q.error} onRetry={() => void q.refetch()} />;
  if (!latest || latest.version <= opened.version)
    return (
      <Button busy={q.isFetching} onClick={() => void q.refetch()}>
        {t("Check for changes")}
      </Button>
    );
  if (
    latest.archived ||
    latest.merged_into ||
    latest.workspace_id !== workspace.id ||
    latest.id !== opened.id ||
    latest.type !== opened.type
  )
    return <p role="alert">{t("This record is no longer available to edit.")}</p>;
  const inactive = update && latest.state !== "active";
  return (
    <section className="space-y-2 border-t border-line pt-3" aria-label={t("Latest saved changes")}>
      <p role="alert">{t("This record changed since you opened it.")}</p>
      <div className="flex flex-wrap items-center gap-2 font-medium">
        <bdi className="wrap-anywhere">{latest.title}</bdi>
        {latest.state && (
          <StateLabel state={latest.state} words={latest.type === "lead" ? LEAD_STATES : WORDS} />
        )}
      </div>
      <dl className="space-y-1 text-sm wrap-anywhere">
        {shown
          .filter((f) => !same(opened.fields[f.key], latest.fields[f.key]))
          .map((f) => {
            const value = latest.fields[f.key];
            return (
              <div key={f.key}>
                <dt className="text-mute">{t(f.title)}</dt>
                <dd className="whitespace-pre-wrap">
                  {value == null || (Array.isArray(value) && !value.length) ? (
                    t("empty")
                  ) : latest.type === "lead" && f.key === "source" ? (
                    leadSource(value)
                  ) : (
                    <Value f={f} v={value} />
                  )}
                </dd>
              </div>
            );
          })}
      </dl>
      {inactive ? (
        <p>{t("Keep this draft open until the customer is active again.")}</p>
      ) : (
        <>
          <p className="text-sm text-fg2">
            {t("Check the saved changes above. Keep your edits, then review the draft before saving.")}
          </p>
          <Button disabled={q.isFetching} onClick={() => accept(latest)}>
            {t("Keep my edits")}
          </Button>
        </>
      )}
    </section>
  );
}
