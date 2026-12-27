import { useMemo, useState } from "react";
import { Link2 } from "lucide-react";
import { t, tn } from "@/i18n";
import { Button, Input, Page, Progress, Segmented, Tag, Waiting, count, cx, percent } from "@/kit";
import { go } from "@/shell/router";
import { useDraftId } from "./draft";
import {
  analyzeVisibility,
  type FactFlag,
  type SuggestedAction,
  type VisibilityAnalysis,
} from "./answer-analysis";
import { SetupVisibility, type VisibilitySetupData } from "./answer-visibility-setup";
import { ActionPlanPanel, type ActionEdit } from "./answer-visibility-plan";
import { QuestionsPanel } from "./answer-visibility-questions";

export default function AnswerVisibility() {
  const key = useDraftId("answer-visibility");
  return (
    <Page
      title={t("AI answer visibility")}
      up={{ to: "/content", label: t("Content") }}
      width="wide"
      actions={
        <Button size="sm" kind="ghost" icon={Link2} onClick={() => go("/content/links")}>
          {t("SEO link review")}
        </Button>
      }
    >
      {key ? <WorkspaceVisibility key={key} /> : <Waiting />}
    </Page>
  );
}

function WorkspaceVisibility() {
  const [setup, setSetup] = useState<VisibilitySetupData>();
  const [editing, setEditing] = useState(true);
  const [generation, setGeneration] = useState(0);

  return (
    <>
      {editing && (
        <SetupVisibility
          initial={setup}
          back={setup ? () => setEditing(false) : undefined}
          onReady={(next) => {
            setSetup(next);
            setGeneration((n) => n + 1);
            setEditing(false);
          }}
        />
      )}
      {setup && (
        <div hidden={editing}>
          <ReviewWorkspace key={generation} setup={setup} openSetup={() => setEditing(true)} />
        </div>
      )}
    </>
  );
}

type Tab = "questions" | "citations" | "plan";

function ReviewWorkspace({ setup, openSetup }: { setup: VisibilitySetupData; openSetup: () => void }) {
  const [tab, setTab] = useState<Tab>("questions");
  const [flags, setFlags] = useState<FactFlag[]>([]);
  const [edits, setEdits] = useState<Record<string, ActionEdit>>({});
  const [customActions, setCustomActions] = useState<SuggestedAction[]>([]);

  const analysis = useMemo(
    () =>
      analyzeVisibility({
        profile: setup.profile,
        competitors: setup.competitors,
        answers: setup.answers,
        flags,
      }),
    [setup, flags],
  );

  function addFlag(flag: Omit<FactFlag, "id">) {
    setFlags((prev) => [...prev, { ...flag, id: `flag_${Date.now()}_${prev.length + 1}` }]);
  }

  function removeFlag(id: string) {
    setFlags((prev) => prev.filter((f) => f.id !== id));
  }

  return (
    <section className="@container space-y-5">
      <div className="flex flex-wrap items-center justify-between gap-3">
        <div className="min-w-0 space-y-0.5">
          <div className="flex flex-wrap items-center gap-x-3 gap-y-1">
            <span className="text-lg font-semibold wrap-anywhere">{setup.profile.name}</span>
            {analysis.ownHost && (
              <span className="text-sm text-mute wrap-anywhere">
                <bdi dir="ltr">{analysis.ownHost}</bdi>
              </span>
            )}
          </div>
          <p className="text-sm text-mute">
            {tn(analysis.totalAnswers, "{n} saved answer", "{n} saved answers", {
              n: count(analysis.totalAnswers),
            })}
            {" · "}
            {tn(analysis.questionCount, "{n} question", "{n} questions", {
              n: count(analysis.questionCount),
            })}
            {setup.dropped > 0
              ? ` · ${tn(setup.dropped, "{n} row skipped", "{n} rows skipped", { n: count(setup.dropped) })}`
              : ""}
          </p>
        </div>
        <Button onClick={openSetup}>{t("Edit setup and answers")}</Button>
      </div>

      <SummaryStrip analysis={analysis} businessName={setup.profile.name} />

      <div className="flex flex-wrap items-center justify-between gap-3 border-b border-line pb-3">
        <Segmented
          label={t("Review section")}
          value={tab}
          onChange={setTab}
          options={[
            { value: "questions", label: t("By question") },
            { value: "citations", label: t("Citations") },
            { value: "plan", label: t("Action plan") },
          ]}
        />
        <p className="text-xs text-mute">
          {t("Based on saved answers only. AI recommendations vary run to run.")}
        </p>
      </div>

      {tab === "questions" && (
        <QuestionsPanel
          analysis={analysis}
          businessName={setup.profile.name}
          onAddFlag={addFlag}
          onRemoveFlag={removeFlag}
          onOpenPlan={() => setTab("plan")}
        />
      )}

      {tab === "citations" && <CitationsPanel analysis={analysis} />}

      {tab === "plan" && (
        <ActionPlanPanel
          analysis={analysis}
          profile={setup.profile}
          edits={edits}
          onEdit={(id, value) => setEdits((prev) => ({ ...prev, [id]: value }))}
          customActions={customActions}
          onAddCustom={(action) => setCustomActions((prev) => [...prev, action])}
          onRemoveCustom={(id) => setCustomActions((prev) => prev.filter((a) => a.id !== id))}
        />
      )}
    </section>
  );
}

function SummaryStrip({ analysis, businessName }: { analysis: VisibilityAnalysis; businessName: string }) {
  return (
    <div className="space-y-4 rounded-xl border border-line bg-inner p-4">
      <dl className="nums grid grid-cols-2 gap-4 sm:grid-cols-4">
        <div>
          <dt className="text-xs text-mute">{t("Business mentions")}</dt>
          <dd className="mt-0.5 text-lg font-semibold">
            {count(analysis.businessMentions)} / {count(analysis.totalAnswers)}{" "}
            <span className="text-sm font-normal text-fg2">({percent(analysis.businessMentionRate)})</span>
          </dd>
        </div>
        <div>
          <dt className="text-xs text-mute">{t("Own website cited")}</dt>
          <dd className="mt-0.5 text-lg font-semibold">
            {count(analysis.businessSiteCitations)} / {count(analysis.totalAnswers)}
          </dd>
        </div>
        <div>
          <dt className="text-xs text-mute">{t("Competitor-only questions")}</dt>
          <dd
            className={cx(
              "mt-0.5 text-lg font-semibold",
              analysis.competitorOnlyQuestionCount > 0 && "text-wait-strong",
            )}
          >
            {count(analysis.competitorOnlyQuestionCount)} / {count(analysis.questionCount)}
          </dd>
        </div>
        <div>
          <dt className="text-xs text-mute">{t("Flagged facts")}</dt>
          <dd className={cx("mt-0.5 text-lg font-semibold", analysis.disputedFactCount > 0 && "text-fail")}>
            {count(analysis.disputedFactCount + analysis.missingFactCount)}
            {analysis.disputedFactCount > 0 && (
              <span className="ml-1.5 text-xs font-normal text-fail">
                ({t("{n} disputed", { n: count(analysis.disputedFactCount) })})
              </span>
            )}
          </dd>
        </div>
      </dl>

      {(analysis.competitors.length > 0 || analysis.assistants.length > 0) && (
        <div className="grid gap-4 border-t border-line pt-3 sm:grid-cols-2">
          {analysis.competitors.length > 0 && (
            <div className="space-y-2">
              <h3 className="text-xs font-medium text-mute">{t("Share of saved answers")}</h3>
              <ul className="space-y-2">
                <li className="space-y-1">
                  <div className="flex items-baseline justify-between gap-2 text-sm">
                    <span className="font-medium wrap-anywhere">{businessName}</span>
                    <span className="nums shrink-0 text-fg2">
                      {count(analysis.businessMentions)}/{count(analysis.totalAnswers)} (
                      {percent(analysis.businessMentionRate)})
                    </span>
                  </div>
                  <Progress
                    value={analysis.businessMentions}
                    of={analysis.totalAnswers}
                    label={t("{name} mention share", { name: businessName })}
                  />
                </li>
                {analysis.competitors.map((comp) => (
                  <li key={comp.id} className="space-y-1">
                    <div className="flex items-baseline justify-between gap-2 text-sm">
                      <span className="wrap-anywhere">{comp.name}</span>
                      <span className="nums shrink-0 text-fg2">
                        {count(comp.mentions)}/{count(analysis.totalAnswers)} ({percent(comp.rate)})
                      </span>
                    </div>
                    <Progress
                      value={comp.mentions}
                      of={analysis.totalAnswers}
                      label={t("{name} mention share", { name: comp.name })}
                    />
                  </li>
                ))}
              </ul>
            </div>
          )}

          {analysis.assistants.length > 0 && (
            <div className="space-y-2">
              <h3 className="text-xs font-medium text-mute">{t("Your mentions by AI assistant")}</h3>
              <ul className="space-y-2">
                {analysis.assistants.map((item) => (
                  <li key={item.assistant} className="space-y-1">
                    <div className="flex items-baseline justify-between gap-2 text-sm">
                      <span className="wrap-anywhere">{item.assistant}</span>
                      <span className="nums shrink-0 text-fg2">
                        {count(item.businessMentions)}/{count(item.total)} ({percent(item.rate)})
                      </span>
                    </div>
                    <Progress
                      value={item.businessMentions}
                      of={item.total}
                      label={t("{name} mention share", { name: item.assistant })}
                    />
                  </li>
                ))}
              </ul>
            </div>
          )}
        </div>
      )}
    </div>
  );
}

type CitationFilter = "all" | "competitor_only" | "own";

function CitationsPanel({ analysis }: { analysis: VisibilityAnalysis }) {
  const [query, setQuery] = useState("");
  const [scope, setScope] = useState<CitationFilter>("all");

  const filtered = analysis.sources.filter((source) => {
    if (scope === "competitor_only" && (source.isOwnSite || source.competitorOnlyCount === 0)) return false;
    if (scope === "own" && !source.isOwnSite) return false;
    const q = query.trim().toLowerCase();
    if (!q) return true;
    return source.host.toLowerCase().includes(q) || source.urls.some((u) => u.url.toLowerCase().includes(q));
  });

  return (
    <div className="space-y-4">
      <div className="flex flex-wrap items-center gap-x-3 gap-y-2">
        <Input
          type="search"
          className="min-w-0 max-w-full sm:max-w-[20rem]"
          aria-label={t("Find a cited domain or URL")}
          placeholder={t("Find a cited domain or URL")}
          value={query}
          onChange={(e) => setQuery(e.target.value)}
        />
        <select
          aria-label={t("Filter cited sources")}
          value={scope}
          onChange={(e) => setScope(e.target.value as CitationFilter)}
          className="h-8 rounded-md border border-field/70 bg-surface px-2.5 text-sm text-fg focus-visible:outline-2 focus-visible:outline-focus touch:h-10"
        >
          <option value="all">{t("All cited sources")}</option>
          <option value="competitor_only">{t("Cited when competitors win")}</option>
          <option value="own">{t("Your website only")}</option>
        </select>
        <span className="text-sm text-mute">
          {tn(filtered.length, "{n} domain", "{n} domains", { n: count(filtered.length) })}
        </span>
      </div>

      {filtered.length ? (
        <div className="space-y-3">
          {filtered.map((source) => (
            <article key={source.host} className="space-y-3 rounded-xl border border-line bg-surface p-4">
              <div className="flex flex-wrap items-baseline justify-between gap-2">
                <div className="flex flex-wrap items-center gap-2">
                  <h3 className="font-semibold wrap-anywhere">
                    <bdi dir="ltr">{source.host}</bdi>
                  </h3>
                  {source.isOwnSite ? <Tag>{t("Your site")}</Tag> : <Tag>{t("Third-party")}</Tag>}
                </div>
                <p className="nums text-sm text-fg2">
                  {tn(source.totalCitations, "{n} citation", "{n} citations", {
                    n: count(source.totalCitations),
                  })}
                  {" · "}
                  {tn(source.questionCount, "{n} question", "{n} questions", {
                    n: count(source.questionCount),
                  })}
                  {source.competitorOnlyCount > 0 &&
                    ` · ${t("{n} competitor-only", { n: count(source.competitorOnlyCount) })}`}
                </p>
              </div>
              <ul className="divide-y divide-line rounded-lg border border-line bg-inner">
                {source.urls.map((item) => (
                  <li key={item.url} className="space-y-0.5 px-3 py-2 text-sm">
                    <div className="flex flex-wrap items-baseline justify-between gap-2">
                      <bdi dir="ltr" className="min-w-0 flex-1 font-medium wrap-anywhere">
                        {item.url}
                      </bdi>
                      <span className="nums shrink-0 text-xs text-mute">
                        {tn(item.count, "{n} time", "{n} times", { n: count(item.count) })}
                      </span>
                    </div>
                    <p className="text-xs text-fg2 wrap-anywhere">{item.questions.join(" · ")}</p>
                  </li>
                ))}
              </ul>
            </article>
          ))}
        </div>
      ) : (
        <p className="text-fg2">
          {analysis.sources.length
            ? t("No cited sources match these filters.")
            : t("No cited URLs were found in these saved answers.")}
        </p>
      )}

      <div className="flex flex-wrap items-center justify-between gap-3 rounded-xl border border-line bg-inner p-4">
        <p className="text-sm text-fg2">
          {t("Want to strengthen internal links to the pages AI assistants should find on your website?")}
        </p>
        <Button size="sm" icon={Link2} onClick={() => go("/content/links")}>
          {t("Open SEO link review")}
        </Button>
      </div>
    </div>
  );
}
