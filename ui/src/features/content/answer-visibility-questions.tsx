import { useState } from "react";
import { Flag, Globe, MessageSquareQuote, Trash2 } from "lucide-react";
import { t, tn } from "@/i18n";
import { Button, Field, Input, Status, Tag, count, cx } from "@/kit";
import type {
  EvaluatedAnswer,
  FactFlag,
  FactFlagKind,
  QuestionSummary,
  VisibilityAnalysis,
} from "./answer-analysis";

type QuestionFilter = "all" | "missing" | "disputed" | "small";

export function QuestionsPanel({
  analysis,
  businessName,
  onAddFlag,
  onRemoveFlag,
  onOpenPlan,
}: {
  analysis: VisibilityAnalysis;
  businessName: string;
  onAddFlag: (flag: Omit<FactFlag, "id">) => void;
  onRemoveFlag: (id: string) => void;
  onOpenPlan: () => void;
}) {
  const [query, setQuery] = useState("");
  const [filter, setFilter] = useState<QuestionFilter>("all");
  const [assistantFilter, setAssistantFilter] = useState("all");

  const filtered = analysis.questions.filter((q) => {
    if (filter === "missing" && q.businessMentions > 0) return false;
    if (filter === "disputed" && q.disputedCount === 0) return false;
    if (filter === "small" && !q.smallSample) return false;
    if (assistantFilter !== "all" && !q.answers.some((a) => a.assistant === assistantFilter)) return false;
    const text = query.trim().toLowerCase();
    if (!text) return true;
    return (
      q.question.toLowerCase().includes(text) ||
      q.competitorCounts.some((c) => c.name.toLowerCase().includes(text)) ||
      q.citations.some((c) => c.url.toLowerCase().includes(text))
    );
  });

  return (
    <div className="space-y-4">
      <div className="flex flex-wrap items-center gap-x-3 gap-y-2">
        <Input
          type="search"
          className="min-w-0 max-w-full sm:max-w-[20rem]"
          aria-label={t("Find a question or source")}
          placeholder={t("Find a question or source")}
          value={query}
          onChange={(e) => setQuery(e.target.value)}
        />
        <select
          aria-label={t("Filter questions")}
          value={filter}
          onChange={(e) => setFilter(e.target.value as QuestionFilter)}
          className="h-8 rounded-md border border-field/70 bg-surface px-2.5 text-sm text-fg focus-visible:outline-2 focus-visible:outline-focus touch:h-10"
        >
          <option value="all">{t("All questions")}</option>
          <option value="missing">{t("Missing your business")}</option>
          <option value="disputed">{t("Has disputed facts")}</option>
          <option value="small">{t("Small sample (< 3 runs)")}</option>
        </select>
        {analysis.assistants.length > 1 && (
          <select
            aria-label={t("Filter by assistant")}
            value={assistantFilter}
            onChange={(e) => setAssistantFilter(e.target.value)}
            className="h-8 rounded-md border border-field/70 bg-surface px-2.5 text-sm text-fg focus-visible:outline-2 focus-visible:outline-focus touch:h-10"
          >
            <option value="all">{t("All assistants")}</option>
            {analysis.assistants.map((a) => (
              <option key={a.assistant} value={a.assistant}>
                {a.assistant}
              </option>
            ))}
          </select>
        )}
        <span className="text-sm text-mute">
          {tn(filtered.length, "{n} question", "{n} questions", { n: count(filtered.length) })}
        </span>
        <div className="ml-auto">
          <Button size="sm" onClick={onOpenPlan}>
            {t("Open action plan")}
          </Button>
        </div>
      </div>

      <div className="space-y-4">
        {filtered.map((q) => (
          <QuestionCard
            key={q.key}
            summary={q}
            businessName={businessName}
            assistantFilter={assistantFilter}
            onAddFlag={onAddFlag}
            onRemoveFlag={onRemoveFlag}
          />
        ))}
        {!filtered.length && <p className="text-fg2">{t("No questions match these filters.")}</p>}
      </div>
    </div>
  );
}

function QuestionStatusBadge({ summary }: { summary: QuestionSummary }) {
  if (summary.status === "disputed") return <Status tone="trouble">{t("Disputed fact flagged")}</Status>;
  if (summary.status === "absent") return <Status tone="needs">{t("Competitors named, not you")}</Status>;
  if (summary.status === "unmentioned") return <Status tone="quiet">{t("Not mentioned")}</Status>;
  if (summary.status === "partial") return <Status tone="needs">{t("Mentioned in some runs")}</Status>;
  return <Status tone="done">{t("Mentioned in all runs")}</Status>;
}

function QuestionCard({
  summary,
  businessName,
  assistantFilter,
  onAddFlag,
  onRemoveFlag,
}: {
  summary: QuestionSummary;
  businessName: string;
  assistantFilter: string;
  onAddFlag: (flag: Omit<FactFlag, "id">) => void;
  onRemoveFlag: (id: string) => void;
}) {
  const answers =
    assistantFilter === "all"
      ? summary.answers
      : summary.answers.filter((a) => a.assistant === assistantFilter);

  return (
    <article className="space-y-4 rounded-xl border border-line bg-surface p-4">
      <div className="flex flex-wrap items-start justify-between gap-2">
        <div className="min-w-[12rem] flex-1 space-y-1">
          <h3 className="text-base font-semibold wrap-anywhere">{summary.question}</h3>
          <div className="flex flex-wrap items-center gap-x-3 gap-y-1 text-sm text-fg2">
            <span className="nums">
              {businessName}:{" "}
              <strong className="font-medium text-fg">
                {count(summary.businessMentions)}/{count(summary.runCount)}
              </strong>
              {summary.businessSiteCitations > 0 &&
                ` · ${t("Site cited {n}", { n: count(summary.businessSiteCitations) })}`}
            </span>
            {summary.competitorCounts.length > 0 && (
              <span className="wrap-anywhere">
                {t("Competitors")}:{" "}
                {summary.competitorCounts.map((c) => `${c.name} (${c.count}/${summary.runCount})`).join(", ")}
              </span>
            )}
          </div>
        </div>
        <div className="flex flex-wrap items-center gap-2">
          <QuestionStatusBadge summary={summary} />
          {summary.smallSample && <Tag>{t("Small sample")}</Tag>}
        </div>
      </div>

      {summary.citations.length > 0 && (
        <div className="space-y-1.5 border-t border-line pt-3">
          <p className="text-xs font-medium text-mute">{t("Cited sources for this question")}</p>
          <ul className="flex flex-wrap gap-1.5">
            {summary.citations.map((cite) => (
              <li
                key={cite.url}
                className="inline-flex max-w-full items-center gap-1.5 rounded-md border border-line bg-inner px-2 py-1 text-xs"
              >
                <Globe aria-hidden size={12} className="shrink-0 text-mute" />
                <bdi dir="ltr" className="min-w-0 truncate">
                  {cite.url}
                </bdi>
                <span className="nums shrink-0 text-mute">({count(cite.count)})</span>
                {cite.isOwnSite && (
                  <span className="shrink-0 whitespace-nowrap">
                    <Tag>{t("Your site")}</Tag>
                  </span>
                )}
              </li>
            ))}
          </ul>
        </div>
      )}

      <div className="space-y-3 border-t border-line pt-3">
        {answers.map((ans) => (
          <SavedAnswerRow
            key={ans.id}
            answer={ans}
            businessName={businessName}
            onAddFlag={onAddFlag}
            onRemoveFlag={onRemoveFlag}
          />
        ))}
      </div>
    </article>
  );
}

function SavedAnswerRow({
  answer,
  businessName,
  onAddFlag,
  onRemoveFlag,
}: {
  answer: EvaluatedAnswer;
  businessName: string;
  onAddFlag: (flag: Omit<FactFlag, "id">) => void;
  onRemoveFlag: (id: string) => void;
}) {
  const [expanded, setExpanded] = useState(false);
  const [flagging, setFlagging] = useState(false);
  const [kind, setKind] = useState<FactFlagKind>("disputed");
  const [claim, setClaim] = useState("");
  const [truth, setTruth] = useState("");
  const [sourceUrl, setSourceUrl] = useState("");
  const [flagError, setFlagError] = useState("");

  const long = answer.answer.length > 260;
  const shownText = long && !expanded ? answer.answer.slice(0, 260).trimEnd() + "…" : answer.answer;

  function submitFlag() {
    setFlagError("");
    if (!claim.trim() || !truth.trim()) {
      setFlagError(t("Describe both what the answer got wrong or left out and the verified fact."));
      return;
    }
    onAddFlag({
      answerId: answer.id,
      question: answer.question,
      kind,
      claim: claim.trim().slice(0, 500),
      truth: truth.trim().slice(0, 500),
      sourceUrl: sourceUrl.trim().slice(0, 500),
    });
    setClaim("");
    setTruth("");
    setSourceUrl("");
    setFlagging(false);
  }

  return (
    <div className="space-y-2 rounded-lg bg-inner p-3 text-sm">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <div className="flex flex-wrap items-center gap-x-2 gap-y-1">
          <span className="font-medium">{answer.assistant}</span>
          {answer.recordedAt && <span className="text-xs text-mute">{answer.recordedAt}</span>}
          {answer.runLabel && <span className="text-xs text-mute">{answer.runLabel}</span>}
          <Tag>
            {answer.businessMentioned
              ? answer.businessCited
                ? t("{name} named and cited", { name: businessName })
                : t("{name} mentioned", { name: businessName })
              : t("{name} absent", { name: businessName })}
          </Tag>
          {answer.competitorsNamed.length > 0 && (
            <span className="text-xs text-fg2 wrap-anywhere">
              {t("Named competitors")}: {answer.competitorsNamed.join(", ")}
            </span>
          )}
        </div>
        <Button size="sm" kind="ghost" icon={Flag} onClick={() => setFlagging((v) => !v)}>
          {flagging ? t("Close flag form") : t("Flag fact")}
        </Button>
      </div>

      <p className="whitespace-pre-line text-fg2 wrap-anywhere">
        <MessageSquareQuote aria-hidden size={14} className="mr-1.5 inline text-mute" />
        {shownText}
      </p>
      {long && (
        <Button size="sm" kind="ghost" onClick={() => setExpanded((v) => !v)}>
          {expanded ? t("Show less") : t("Read full answer")}
        </Button>
      )}

      {answer.missingExpectedFacts.length > 0 && (
        <p className="text-xs text-wait-strong wrap-anywhere">
          {t("Missing expected facts in this answer")}: {answer.missingExpectedFacts.join(", ")}
        </p>
      )}

      {answer.flags.length > 0 && (
        <ul className="space-y-1.5 pt-1">
          {answer.flags.map((flag) => (
            <li
              key={flag.id}
              className={cx(
                "flex flex-wrap items-start justify-between gap-2 rounded-md border px-2.5 py-2 text-xs",
                flag.kind === "disputed"
                  ? "border-fail/30 bg-surface text-fail"
                  : "border-wait/40 bg-surface text-wait-strong",
              )}
            >
              <div className="min-w-0 flex-1 space-y-0.5 wrap-anywhere">
                <p className="font-medium">
                  {flag.kind === "disputed" ? t("Disputed fact") : t("Missing fact")}: {flag.claim}
                </p>
                <p className="text-fg2">
                  {t("Verified fact")}: {flag.truth}
                  {flag.sourceUrl ? ` · ${flag.sourceUrl}` : ""}
                </p>
              </div>
              <Button
                size="sm"
                kind="ghost"
                aria-label={t("Remove flag: {claim}", { claim: flag.claim })}
                onClick={() => onRemoveFlag(flag.id)}
              >
                <Trash2 aria-hidden size={13} />
              </Button>
            </li>
          ))}
        </ul>
      )}

      {flagging && (
        <div className="space-y-3 rounded-lg border border-line bg-surface p-3">
          <div className="grid gap-3 sm:grid-cols-2">
            <label className="flex min-w-0 flex-col gap-1.5 text-sm font-medium">
              {t("Fact issue type")}
              <select
                aria-label={t("Fact issue type")}
                value={kind}
                onChange={(e) => setKind(e.target.value as FactFlagKind)}
                className="h-8 rounded-md border border-field/70 bg-surface px-2.5 text-fg focus-visible:outline-2 focus-visible:outline-focus touch:h-11"
              >
                <option value="disputed">{t("Disputed fact")}</option>
                <option value="missing">{t("Missing fact")}</option>
              </select>
            </label>
            <Field label={t("Page or listing to update")} optional>
              <Input
                value={sourceUrl}
                maxLength={500}
                placeholder="https://example.com/about"
                onChange={(e) => setSourceUrl(e.target.value)}
              />
            </Field>
          </div>
          <Field
            label={
              kind === "disputed"
                ? t("What the answer stated wrongly")
                : t("What important fact was left out")
            }
          >
            <Input
              value={claim}
              maxLength={500}
              placeholder={
                kind === "disputed"
                  ? t("For example, Says the clinic is closed on Sundays")
                  : t("For example, Did not mention pediatric dental care")
              }
              onChange={(e) => {
                setFlagError("");
                setClaim(e.target.value);
              }}
            />
          </Field>
          <Field label={t("Verified fact")}>
            <Input
              value={truth}
              maxLength={500}
              placeholder={t("For example, Open Sunday 10 am to 4 pm at Kothrud branch")}
              onChange={(e) => {
                setFlagError("");
                setTruth(e.target.value);
              }}
            />
          </Field>
          {flagError && (
            <p role="alert" className="text-xs text-fail">
              {flagError}
            </p>
          )}
          <div className="flex flex-wrap gap-2">
            <Button size="sm" onClick={submitFlag}>
              {t("Save flag")}
            </Button>
            <Button size="sm" kind="ghost" onClick={() => setFlagging(false)}>
              {t("Cancel")}
            </Button>
          </div>
        </div>
      )}
    </div>
  );
}
