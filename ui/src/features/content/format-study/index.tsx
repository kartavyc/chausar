import { useMemo, useState } from "react";
import { t } from "@/i18n";
import { Button, confirm, Dialog, Field, Segmented, Select } from "@/kit";
import { useCan } from "@/shell/role";
import { readDraft, useDraftId, writeDraft } from "../draft";
import { group, identity, maxPosts, metrics, platforms, problem, type Observation } from "./observations";
import { Entry, Import } from "./entry";
import { Review } from "./review";
import { emptyPlan, Experiment, validPlan, type Plan } from "./experiment";
import { compare } from "./compare";

type Study = { posts: Observation[]; current: string; plans: Record<string, Plan> };
const empty: Study = { posts: [], current: "", plans: {} };
function restore(key: string) {
  const draft = readDraft<Study>(key);
  if (
    !draft ||
    !Array.isArray(draft.posts) ||
    draft.posts.length > maxPosts ||
    draft.posts.some((o) => problem(o)) ||
    new Set(draft.posts.map(identity)).size !== draft.posts.length ||
    !draft.posts.some((o) => group(o) === draft.current) ||
    !draft.plans ||
    typeof draft.plans !== "object" ||
    !Object.values(draft.plans).every(validPlan)
  )
    return empty;
  return draft;
}
function label(o: Observation) {
  return [
    o.account,
    t(platforms[o.platform]!),
    o.series,
    t(metrics[o.objective]!),
    t("{hours} hours", { hours: o.hours }),
  ].join(" · ");
}
export function FormatStudy() {
  const key = useDraftId("format-study-v1");
  const can = useCan();
  if (!key || !can("content.project_save") || !can("content.brands") || !can("content.project_get"))
    return null;
  return <Launcher key={key} draftKey={key} />;
}
function Launcher({ draftKey }: { draftKey: string }) {
  const [open, show] = useState(false);
  return (
    <>
      <Button kind="ghost" onClick={() => show(true)}>
        {t("Study post formats")}
      </Button>
      {open && <StudyDialog draftKey={draftKey} close={() => show(false)} />}
    </>
  );
}
type Step = "add" | "import" | "review" | "write";

function StudyDialog({ draftKey, close }: { draftKey: string; close: () => void }) {
  const [study, set] = useState(() => restore(draftKey));
  const [step, go] = useState<Step>(() => (study.posts.length ? "review" : "add"));
  const [editing, edit] = useState<Observation>();
  const [stored, storage] = useState(true);
  const { posts, current, plans } = study;
  const groups = useMemo(() => Map.groupBy(posts, group), [posts]);
  const rows = groups.get(current) ?? empty.posts;
  const comparison = useMemo(() => compare(rows), [rows]);
  const plan = plans[current] ?? { ...emptyPlan, variable: comparison.signal?.part ?? "hook" };

  function save(next: Study) {
    set(next);
    storage(writeDraft(draftKey, next.posts.length ? next : null));
  }
  function review() {
    edit(undefined);
    go("review");
  }
  function replace(next: Observation[], selected: Observation | undefined) {
    const keys = new Set(next.map(group));
    save({
      posts: next,
      current: selected ? group(selected) : "",
      plans: Object.fromEntries(Object.entries(plans).filter(([key]) => keys.has(key))),
    });
    if (next.length) review();
    else go("add");
  }
  async function add(added: Observation[]) {
    if (
      editing &&
      rows.length === 1 &&
      plans[current] &&
      group(added[0]!) !== current &&
      !(await confirm({
        title: t("Move the last post to another group?"),
        about: t("Removing the last post also clears this group’s brief."),
        action: t("Move post"),
        danger: true,
      }))
    )
      return;
    replace(editing ? posts.map((o) => (o === editing ? added[0]! : o)) : [...posts, ...added], added[0]);
  }
  async function remove(o: Observation) {
    if (
      !(await confirm({
        title: t("Remove post {id}?", { id: o.post }),
        about: rows.length === 1 ? t("Removing the last post also clears this group’s brief.") : undefined,
        action: t("Remove"),
        danger: true,
      }))
    )
      return;
    const next = posts.filter((p) => p !== o);
    replace(next, next.find((p) => group(p) === current) ?? next[0]);
  }
  return (
    <Dialog
      open
      width="lg"
      title={t("Study post formats")}
      onOpenChange={(v) => !v && close()}
      actions={
        step === "review" ? (
          <>
            <Button
              kind="ghost"
              onClick={async () => {
                if (
                  await confirm({
                    title: t("Clear every group and brief in this tab?"),
                    action: t("Clear study"),
                    danger: true,
                  })
                )
                  replace([], undefined);
              }}
            >
              {t("Clear study")}
            </Button>
            <Button onClick={() => go("add")}>{t("Add post")}</Button>
            <Button onClick={() => go("import")}>{t("Import posts")}</Button>
            <Button kind="primary" onClick={() => go("write")}>
              {t("Write my version")}
            </Button>
          </>
        ) : step === "write" ? (
          <Button onClick={review}>{t("Back to comparison")}</Button>
        ) : undefined
      }
    >
      <div className="space-y-4 text-sm">
        <p className="text-fg2">
          {stored
            ? t("Added posts and briefs stay in this tab for this workspace. Nothing is fetched or posted.")
            : t("This tab could not save the latest changes. Keep the study open.")}
        </p>
        {!posts.length && (
          <>
            <p>
              {t(
                "Compare stronger posts with typical ones from the same account. Aim for ten of each at the same age and with the same objective.",
              )}
            </p>
            <Segmented
              label={t("Add observations")}
              value={step}
              onChange={go}
              options={[
                { value: "add", label: t("One post") },
                { value: "import", label: t("Spreadsheet") },
              ]}
            />
          </>
        )}
        {step === "add" && (
          <Entry rows={posts} editing={editing} context={rows[0]} save={add} cancel={review} />
        )}
        {step === "import" && <Import rows={posts} save={add} cancel={review} />}
        {step === "review" && (
          <>
            {groups.size > 1 && (
              <Field label={t("Comparison group")}>
                <Select
                  value={current}
                  options={Array.from(groups, ([value, list]) => ({ value, label: label(list[0]!) }))}
                  onChange={(value) => save({ ...study, current: value })}
                />
              </Field>
            )}
            {groups.size === 1 ? (
              <p className="font-medium wrap-anywhere">{label(rows[0]!)}</p>
            ) : (
              <p className="text-fg2 wrap-anywhere">
                {t("{posts} posts across {groups} groups. Each group is compared separately.", {
                  posts: posts.length,
                  groups: groups.size,
                })}
              </p>
            )}
            <Review
              comparison={comparison}
              rows={rows}
              edit={(o) => {
                edit(o);
                go("add");
              }}
              remove={remove}
            />
          </>
        )}
        {step === "write" && (
          <>
            <p className="font-medium wrap-anywhere">{label(rows[0]!)}</p>
            <Experiment
              signal={comparison.signal}
              plan={plan}
              update={(p) => save({ ...study, plans: { ...plans, [current]: p } })}
            />
          </>
        )}
      </div>
    </Dialog>
  );
}
