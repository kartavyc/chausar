import { useMemo, useRef, useState } from "react";
import { Download, FileText, Plus, Trash2 } from "lucide-react";
import { t, tn } from "@/i18n";
import { Button, Checkbox, Field, Input, Tag, count, cx } from "@/kit";
import {
  buildActionPlan,
  categoryWord,
  exportActionPlanCsv,
  exportVisibilityMarkdown,
  priorityWord,
  type ActionPriority,
  type BusinessProfile,
  type SuggestedAction,
  type VisibilityAnalysis,
} from "./answer-analysis";

export type ActionEdit = {
  included: boolean;
  priority: ActionPriority;
  title: string;
  nextStep: string;
  targetUrl: string;
};

const priorityRank: Record<ActionPriority, number> = { high: 0, medium: 1, low: 2 };

function downloadText(filename: string, content: string, mime: string) {
  const href = URL.createObjectURL(new Blob([content], { type: mime }));
  const link = Object.assign(document.createElement("a"), { href, download: filename });
  link.click();
  window.setTimeout(() => URL.revokeObjectURL(href), 30_000);
}

export function ActionPlanPanel({
  analysis,
  profile,
  edits,
  onEdit,
  customActions,
  onAddCustom,
  onRemoveCustom,
}: {
  analysis: VisibilityAnalysis;
  profile: BusinessProfile;
  edits: Record<string, ActionEdit>;
  onEdit: (id: string, value: ActionEdit) => void;
  customActions: SuggestedAction[];
  onAddCustom: (action: SuggestedAction) => void;
  onRemoveCustom: (id: string) => void;
}) {
  const listRef = useRef<HTMLDivElement>(null);
  const [search, setSearch] = useState("");
  const [priorityFilter, setPriorityFilter] = useState<"all" | ActionPriority>("all");
  const [selectedOnly, setSelectedOnly] = useState(false);

  const [adding, setAdding] = useState(false);
  const [customTitle, setCustomTitle] = useState("");
  const [customQuestion, setCustomQuestion] = useState("");
  const [customStep, setCustomStep] = useState("");
  const [customUrl, setCustomUrl] = useState("");
  const [customPriority, setCustomPriority] = useState<ActionPriority>("medium");
  const [customError, setCustomError] = useState("");

  const suggested = useMemo(() => buildActionPlan(analysis, profile), [analysis, profile]);

  const rows = useMemo(() => {
    const combined = [...suggested, ...customActions];
    return combined
      .map((item) => {
        const current = edits[item.id] ?? {
          included: item.priority !== "low",
          priority: item.priority,
          title: item.title,
          nextStep: item.nextStep,
          targetUrl: item.targetUrl,
        };
        return { ...item, ...current };
      })
      .sort((a, b) => priorityRank[a.priority] - priorityRank[b.priority] || a.id.localeCompare(b.id));
  }, [suggested, customActions, edits]);

  const chosen = rows.filter((row) => row.included);
  const needsTitle = chosen.some((row) => !row.title.trim());

  const filtered = rows.filter((row) => {
    if (selectedOnly && !row.included) return false;
    if (priorityFilter !== "all" && row.priority !== priorityFilter) return false;
    const q = search.trim().toLowerCase();
    if (!q) return true;
    return (
      row.title.toLowerCase().includes(q) ||
      row.question.toLowerCase().includes(q) ||
      row.evidence.toLowerCase().includes(q) ||
      row.nextStep.toLowerCase().includes(q) ||
      row.targetUrl.toLowerCase().includes(q)
    );
  });

  function saveCustom() {
    setCustomError("");
    if (!customTitle.trim()) {
      setCustomError(t("Enter an action title before saving."));
      return;
    }
    const id = `custom_${Date.now()}_${customActions.length + 1}`;
    onAddCustom({
      id,
      priority: customPriority,
      category: "custom",
      question: customQuestion.trim() || t("General visibility"),
      title: customTitle.trim().slice(0, 180),
      nextStep: customStep.trim().slice(0, 500),
      targetUrl: customUrl.trim().slice(0, 300),
      evidence: t("Added manually by owner during review."),
      mentionSummary: t("{mentions} of {runs} runs", {
        mentions: analysis.businessMentions,
        runs: analysis.totalAnswers,
      }),
      competitorsNamed: [],
      citedUrls: [],
      answerIds: [],
    });
    setCustomTitle("");
    setCustomQuestion("");
    setCustomStep("");
    setCustomUrl("");
    setCustomPriority("medium");
    setAdding(false);
  }

  return (
    <section className="@container space-y-4">
      <div className="flex flex-wrap items-start justify-between gap-3">
        <div className="min-w-[14rem] flex-1 space-y-1">
          <h2 className="text-lg font-semibold">{t("Prioritised action plan")}</h2>
          <p className="max-w-[40rem] text-sm text-fg2">
            {t(
              "Every suggestion links back to your saved answers, flagged facts or cited sources. Adjust priority and wording before exporting.",
            )}
          </p>
        </div>
        <div className="flex flex-wrap items-center gap-2">
          <span role="status" className="text-sm">
            {t("{n} selected", { n: count(chosen.length) })}
          </span>
          <Button
            icon={Download}
            kind="primary"
            disabled={needsTitle || !chosen.length}
            onClick={() =>
              downloadText(
                "Chausar-ai-visibility-plan.csv",
                exportActionPlanCsv(chosen),
                "text/csv;charset=utf-8",
              )
            }
          >
            {t("Download CSV plan")}
          </Button>
          <Button
            icon={FileText}
            disabled={needsTitle || !chosen.length}
            onClick={() =>
              downloadText(
                "Chausar-ai-visibility-report.md",
                exportVisibilityMarkdown(analysis, profile, chosen),
                "text/markdown;charset=utf-8",
              )
            }
          >
            {t("Download report")}
          </Button>
        </div>
      </div>

      {needsTitle && (
        <div role="alert" className="flex flex-wrap items-center gap-3 text-fail">
          {t("Add an action title to every selected item.")}
          <Button
            onClick={() => {
              setSearch("");
              setPriorityFilter("all");
              setSelectedOnly(true);
              requestAnimationFrame(() =>
                listRef.current?.querySelector<HTMLInputElement>('input[aria-invalid="true"]')?.focus(),
              );
            }}
          >
            {t("Show missing text")}
          </Button>
        </div>
      )}

      <div className="flex flex-wrap items-center gap-x-3 gap-y-2">
        <Input
          type="search"
          className="min-w-0 max-w-full sm:max-w-[20rem]"
          aria-label={t("Find an action")}
          placeholder={t("Find an action")}
          value={search}
          onChange={(e) => setSearch(e.target.value)}
        />
        <select
          aria-label={t("Filter by priority")}
          value={priorityFilter}
          onChange={(e) => setPriorityFilter(e.target.value as "all" | ActionPriority)}
          className="h-8 rounded-md border border-field/70 bg-surface px-2.5 text-sm text-fg focus-visible:outline-2 focus-visible:outline-focus touch:h-10"
        >
          <option value="all">{t("All priorities")}</option>
          <option value="high">{t("High")}</option>
          <option value="medium">{t("Medium")}</option>
          <option value="low">{t("Low")}</option>
        </select>
        <Checkbox label={t("Selected only")} checked={selectedOnly} onChange={setSelectedOnly} />
        <span className="text-sm text-mute">
          {tn(filtered.length, "{n} action", "{n} actions", { n: count(filtered.length) })}
        </span>
        <div className="ml-auto">
          <Button size="sm" icon={Plus} onClick={() => setAdding((v) => !v)}>
            {adding ? t("Close custom action") : t("Add custom action")}
          </Button>
        </div>
      </div>

      {adding && (
        <div className="space-y-3 rounded-xl border border-line bg-inner p-4">
          <h3 className="font-medium">{t("Add custom action")}</h3>
          <div className="grid gap-3 sm:grid-cols-[minmax(0,2fr)_minmax(0,1fr)]">
            <Field label={t("Action")}>
              <Input
                value={customTitle}
                maxLength={180}
                placeholder={t("For example, Update Google Business Profile hours")}
                onChange={(e) => {
                  setCustomError("");
                  setCustomTitle(e.target.value);
                }}
              />
            </Field>
            <label className="flex min-w-0 flex-col gap-1.5 font-medium">
              {t("Priority")}
              <select
                aria-label={t("Custom action priority")}
                value={customPriority}
                onChange={(e) => setCustomPriority(e.target.value as ActionPriority)}
                className="h-8 w-full rounded-md border border-field/70 bg-surface px-2.5 text-fg focus-visible:outline-2 focus-visible:outline-focus touch:h-11"
              >
                <option value="high">{t("High")}</option>
                <option value="medium">{t("Medium")}</option>
                <option value="low">{t("Low")}</option>
              </select>
            </label>
          </div>
          <div className="grid gap-3 sm:grid-cols-2">
            <Field label={t("Question")} optional>
              <Input
                value={customQuestion}
                maxLength={300}
                placeholder={t("Which buyer question does this address?")}
                onChange={(e) => setCustomQuestion(e.target.value)}
              />
            </Field>
            <Field label={t("Page or listing")} optional>
              <Input
                value={customUrl}
                maxLength={300}
                placeholder="https://example.com/services"
                onChange={(e) => setCustomUrl(e.target.value)}
              />
            </Field>
          </div>
          <Field label={t("Next step")} optional>
            <Input
              value={customStep}
              maxLength={500}
              placeholder={t("What exact update will you make?")}
              onChange={(e) => setCustomStep(e.target.value)}
            />
          </Field>
          {customError && (
            <p role="alert" className="text-sm text-fail">
              {customError}
            </p>
          )}
          <div className="flex flex-wrap gap-2">
            <Button size="sm" onClick={saveCustom}>
              {t("Add to plan")}
            </Button>
            <Button size="sm" kind="ghost" onClick={() => setAdding(false)}>
              {t("Cancel")}
            </Button>
          </div>
        </div>
      )}

      <div ref={listRef} className="space-y-3">
        {filtered.map((row) => {
          const update = (patch: Partial<ActionEdit>) =>
            onEdit(row.id, {
              included: row.included,
              priority: row.priority,
              title: row.title,
              nextStep: row.nextStep,
              targetUrl: row.targetUrl,
              ...patch,
            });
          return (
            <article
              key={row.id}
              className={cx(
                "space-y-3 rounded-xl border p-4",
                row.included ? "border-accent-strong bg-surface" : "border-line bg-surface",
              )}
            >
              <div className="flex flex-wrap items-center justify-between gap-2">
                <div className="flex flex-wrap items-center gap-2">
                  <Checkbox
                    label={t("Include in plan")}
                    checked={row.included}
                    onChange={(v) => update({ included: v })}
                  />
                  <Tag>{t(categoryWord[row.category])}</Tag>
                  <span
                    className={cx(
                      "text-xs font-medium",
                      row.priority === "high"
                        ? "text-fail"
                        : row.priority === "medium"
                          ? "text-wait-strong"
                          : "text-mute",
                    )}
                  >
                    {t(priorityWord[row.priority])}
                  </span>
                </div>
                <div className="flex items-center gap-2">
                  <select
                    aria-label={t("Priority for {title}", { title: row.title || row.question })}
                    value={row.priority}
                    onChange={(e) => update({ priority: e.target.value as ActionPriority })}
                    className="h-7 rounded-md border border-field/70 bg-surface px-2 text-xs text-fg focus-visible:outline-2 focus-visible:outline-focus touch:h-9"
                  >
                    <option value="high">{t("High")}</option>
                    <option value="medium">{t("Medium")}</option>
                    <option value="low">{t("Low")}</option>
                  </select>
                  {row.category === "custom" && (
                    <Button
                      size="sm"
                      kind="ghost"
                      aria-label={t("Remove {name}", { name: row.title })}
                      onClick={() => onRemoveCustom(row.id)}
                    >
                      <Trash2 aria-hidden size={14} />
                    </Button>
                  )}
                </div>
              </div>

              <div className="space-y-1 rounded-lg bg-inner px-3 py-2 text-sm">
                <p className="font-medium wrap-anywhere">
                  {t("Question")}: {row.question}
                </p>
                <p className="text-fg2 wrap-anywhere">
                  <span className="font-medium text-fg">{t("Evidence")}:</span> {row.evidence}
                </p>
                {row.citedUrls.length > 0 && (
                  <p className="text-xs text-mute wrap-anywhere">
                    {t("Cited sources")}: <bdi dir="ltr">{row.citedUrls.join(" · ")}</bdi>
                  </p>
                )}
              </div>

              <div className="grid gap-3 @min-[42rem]:grid-cols-[minmax(0,2fr)_minmax(0,2fr)_minmax(0,1.4fr)]">
                <Field label={t("Action")}>
                  <Input
                    value={row.title}
                    maxLength={180}
                    aria-invalid={row.included && !row.title.trim()}
                    onChange={(e) => update({ title: e.target.value })}
                  />
                </Field>
                <Field label={t("Next step")}>
                  <Input
                    value={row.nextStep}
                    maxLength={500}
                    onChange={(e) => update({ nextStep: e.target.value })}
                  />
                </Field>
                <Field label={t("Page or listing")}>
                  <Input
                    value={row.targetUrl}
                    maxLength={300}
                    placeholder="https://example.com"
                    onChange={(e) => update({ targetUrl: e.target.value })}
                  />
                </Field>
              </div>
            </article>
          );
        })}

        {!filtered.length && (
          <p className="text-fg2">
            {rows.length
              ? t("No actions match these filters.")
              : t(
                  "No automatic gaps were detected in these saved answers. Flag a wrong or missing fact on any answer, or add a custom action.",
                )}
          </p>
        )}
      </div>

      <p className="text-sm text-mute">
        {t("Download your plan or report before leaving. Edits stay on this screen only.")}
      </p>
    </section>
  );
}
