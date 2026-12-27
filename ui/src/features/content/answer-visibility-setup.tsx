import { useMemo, useState } from "react";
import { Check, FilePlus2, Plus, Trash2, Upload, X } from "lucide-react";
import { useOp } from "@/engine";
import { t, tn } from "@/i18n";
import { Button, Field, Input, Textarea, count, cx } from "@/kit";
import { useCan } from "@/shell/role";
import { TOPICS } from "./common";
import {
  ANSWER_LIMIT,
  extractUrls,
  parseCompetitors,
  parseListItems,
  parseSavedAnswersFile,
  type BusinessProfile,
  type Competitor,
  type SavedAnswer,
} from "./answer-analysis";

export type VisibilitySetupData = {
  profile: BusinessProfile;
  competitors: Competitor[];
  competitorText: string;
  aliasesText: string;
  expectedFactsText: string;
  answers: SavedAnswer[];
  dropped: number;
};

const ASSISTANTS = ["ChatGPT", "Gemini", "Perplexity", "Google AI Overviews", "Claude", "Other"] as const;

export function SetupVisibility({
  initial,
  back,
  onReady,
}: {
  initial?: VisibilitySetupData;
  back?: () => void;
  onReady: (data: VisibilitySetupData) => void;
}) {
  const can = useCan();
  const canBrands = can("content.brands");
  const brands = useOp("content.brands", {}, { enabled: canBrands, topics: TOPICS });

  const [name, setName] = useState(initial?.profile.name ?? "");
  const [website, setWebsite] = useState(initial?.profile.website ?? "");
  const [aliasesText, setAliasesText] = useState(initial?.aliasesText ?? "");
  const [competitorText, setCompetitorText] = useState(initial?.competitorText ?? "");
  const [expectedFactsText, setExpectedFactsText] = useState(initial?.expectedFactsText ?? "");

  const [fileAnswers, setFileAnswers] = useState<SavedAnswer[]>(initial?.answers ?? []);
  const [manualAnswers, setManualAnswers] = useState<SavedAnswer[]>([]);
  const [fileName, setFileName] = useState("");
  const [dropped, setDropped] = useState(initial?.dropped ?? 0);
  const [working, setWorking] = useState(false);
  const [error, setError] = useState("");
  const [showAll, setShowAll] = useState(false);

  // Paste / add one saved answer fields
  const [question, setQuestion] = useState("");
  const [assistantChoice, setAssistantChoice] = useState<(typeof ASSISTANTS)[number]>("ChatGPT");
  const [customAssistant, setCustomAssistant] = useState("");
  const [runLabel, setRunLabel] = useState("");
  const [answerText, setAnswerText] = useState("");
  const [citationsText, setCitationsText] = useState("");
  const [pasteError, setPasteError] = useState("");

  const allAnswers = useMemo(() => {
    const combined = [...fileAnswers, ...manualAnswers];
    return combined.map((item, idx) => ({ ...item, id: item.id || `ans_${idx + 1}` }));
  }, [fileAnswers, manualAnswers]);

  const existingQuestions = useMemo(() => {
    const seen = new Set<string>();
    const out: string[] = [];
    for (const item of allAnswers) {
      const k = item.question.toLowerCase();
      if (seen.has(k)) continue;
      seen.add(k);
      out.push(item.question);
      if (out.length >= 6) break;
    }
    return out;
  }, [allAnswers]);

  async function importFile(file: File) {
    if (working) return;
    setError("");
    if (file.size > 8 * 1024 * 1024) {
      setError(t("Each file must be 8 MB or smaller."));
      return;
    }
    setWorking(true);
    try {
      const buffer = await file.arrayBuffer();
      const bytes = new Uint8Array(buffer);
      const encoding =
        bytes[0] === 255 && bytes[1] === 254
          ? "utf-16le"
          : bytes[0] === 254 && bytes[1] === 255
            ? "utf-16be"
            : "utf-8";
      const text = new TextDecoder(encoding, { fatal: true }).decode(buffer);
      if (!text.trim()) {
        setError(t("The selected file is empty."));
        return;
      }
      const parsed = parseSavedAnswersFile(file.name, text);
      if (parsed.answers.length + manualAnswers.length > ANSWER_LIMIT) {
        setError(t("Import up to 2,000 saved answers at a time."));
        return;
      }
      const prefixed = parsed.answers.map((a, i) => ({ ...a, id: `file_${i + 1}_${Date.now()}` }));
      setFileAnswers(prefixed);
      setFileName(file.name);
      setDropped(parsed.dropped);
    } catch (e) {
      setError(
        e instanceof Error ? e.message : t("Couldn’t read the file. Choose a CSV, TSV or JSON export."),
      );
    } finally {
      setWorking(false);
    }
  }

  function addManualAnswer() {
    setPasteError("");
    setError("");
    const q = question.trim();
    const body = answerText.trim();
    if (!q || !body) {
      setPasteError(t("Enter both the buyer question and the saved answer text."));
      return;
    }
    if (allAnswers.length >= ANSWER_LIMIT) {
      setPasteError(t("Import up to 2,000 saved answers at a time."));
      return;
    }
    const assistant =
      assistantChoice === "Other" ? customAssistant.trim() || t("Saved answer") : assistantChoice;
    const citations = extractUrls(citationsText, body);
    const next: SavedAnswer = {
      id: `paste_${Date.now()}_${manualAnswers.length + 1}`,
      question: q.slice(0, 500),
      assistant: assistant.slice(0, 80),
      answer: body.slice(0, 20_000),
      citations,
      recordedAt: "",
      runLabel: runLabel.trim().slice(0, 120),
    };
    setManualAnswers((prev) => [...prev, next]);
    setAnswerText("");
    setCitationsText("");
    setRunLabel("");
  }

  function removeAnswer(id: string) {
    setFileAnswers((prev) => prev.filter((a) => a.id !== id));
    setManualAnswers((prev) => prev.filter((a) => a.id !== id));
  }

  function submit() {
    setError("");
    const trimmedName = name.trim();
    if (!trimmedName) {
      setError(t("Enter your business name to compare mentions."));
      return;
    }
    if (!allAnswers.length) {
      setError(t("Import a file or paste at least one saved AI answer to review."));
      return;
    }
    onReady({
      profile: {
        name: trimmedName,
        aliases: parseListItems(aliasesText),
        website: website.trim(),
        expectedFacts: parseListItems(expectedFactsText),
      },
      competitors: parseCompetitors(competitorText),
      competitorText,
      aliasesText,
      expectedFactsText,
      answers: allAnswers,
      dropped,
    });
  }

  const brandKits = (brands.data ?? []).filter((b) => b.kit.name?.trim());
  const visibleAnswers = showAll ? allAnswers : allAnswers.slice(0, 5);

  return (
    <section className="mx-auto max-w-[52rem] space-y-6">
      <div className="space-y-2">
        <h2 className="text-xl font-semibold">{t("Compare how AI assistants describe your business")}</h2>
        <p className="text-fg2">
          {t(
            "Import a saved answers log or paste real replies you collected from ChatGPT, Gemini, Perplexity or Google AI Overviews. Compare mentions, check cited sources, flag wrong or missing facts and export an action plan.",
          )}
        </p>
      </div>

      <div className="space-y-4 rounded-xl border border-line bg-surface p-4 sm:p-5">
        <div className="flex flex-wrap items-center justify-between gap-2">
          <h3 className="font-semibold">{t("Your business and competitors")}</h3>
          {brandKits.length > 0 && (
            <div className="flex flex-wrap items-center gap-1.5">
              <span className="text-xs text-mute">{t("Fill from brand kit")}</span>
              {brandKits.slice(0, 3).map((b) => (
                <Button
                  key={b.id}
                  size="sm"
                  kind="plain"
                  onClick={() => {
                    if (b.kit.name) setName(b.kit.name);
                    if (b.kit.website) setWebsite(b.kit.website);
                    if (b.kit.handle && !aliasesText.trim()) setAliasesText(b.kit.handle);
                  }}
                >
                  {b.kit.name}
                </Button>
              ))}
            </div>
          )}
        </div>

        <div className="grid gap-4 sm:grid-cols-2">
          <Field label={t("Business name")}>
            <Input
              value={name}
              maxLength={140}
              placeholder={t("For example, Sharma Dental")}
              onChange={(e) => {
                setError("");
                setName(e.target.value);
              }}
            />
          </Field>
          <Field
            label={t("Your website")}
            optional
            hint={t("Used to spot when answers cite your own pages versus third-party sites.")}
          >
            <Input
              value={website}
              maxLength={300}
              placeholder="https://example.com"
              onChange={(e) => setWebsite(e.target.value)}
            />
          </Field>
        </div>

        <Field
          label={t("Alternate names")}
          optional
          hint={t("Add spellings, short names or Hindi names separated by commas.")}
        >
          <Input
            value={aliasesText}
            maxLength={500}
            placeholder={t("For example, Sharma Dental Clinic, शर्मा डेंटल")}
            onChange={(e) => setAliasesText(e.target.value)}
          />
        </Field>

        <div className="grid gap-4 sm:grid-cols-2">
          <Field
            label={t("Competitors")}
            optional
            hint={t("One per line or separated by commas. Optional: Name | alias | website.")}
          >
            <Textarea
              value={competitorText}
              maxLength={2000}
              placeholder={t("For example, SmileCare Clinic, Crest Dental")}
              onChange={(e) => setCompetitorText(e.target.value)}
            />
          </Field>
          <Field
            label={t("Key facts to check")}
            optional
            hint={t("Important details you expect answers to mention, such as city, core service or hours.")}
          >
            <Textarea
              value={expectedFactsText}
              maxLength={1000}
              placeholder={t("For example, Pune, root canal, open Sunday")}
              onChange={(e) => setExpectedFactsText(e.target.value)}
            />
          </Field>
        </div>
      </div>

      <div className="divide-y divide-line rounded-xl border border-line bg-surface">
        <div className="flex flex-wrap items-center gap-3 p-4 sm:p-5">
          <span
            className={cx(
              "grid size-10 shrink-0 place-items-center rounded-lg",
              fileName ? "bg-accent-soft text-accent-text" : "bg-wash text-fg2",
            )}
          >
            <Upload aria-hidden size={20} />
          </span>
          <div className="min-w-[10rem] flex-1 space-y-1">
            <h3 className="font-medium">{t("Import saved answers file")}</h3>
            <p className="max-w-[34rem] text-sm text-mute">
              {t(
                "Upload a CSV, TSV or JSON log with question and answer columns. Optional columns: assistant, citations, date and run.",
              )}
            </p>
            {fileName && (
              <p className="flex min-w-0 items-center gap-1.5 text-sm text-accent-text">
                <Check aria-hidden className="shrink-0" size={14} />
                <bdi className="wrap-anywhere">
                  {fileName} ·{" "}
                  {tn(fileAnswers.length, "{n} answer", "{n} answers", { n: count(fileAnswers.length) })}
                </bdi>
              </p>
            )}
          </div>
          <div className="flex w-full items-center gap-1 pl-[3.25rem] sm:w-auto sm:pl-0">
            <label className="relative inline-flex min-h-8 items-center gap-2 rounded-md border border-field px-3 py-1 font-medium hover:bg-hover focus-within:outline-2 focus-within:outline-focus">
              <FilePlus2 aria-hidden size={15} />
              {fileName ? t("Replace file") : t("Choose file")}
              <input
                type="file"
                aria-label={t("Import saved answers file")}
                accept=".csv,.tsv,.json,.txt"
                disabled={working}
                className="absolute inset-0 w-full opacity-0"
                onChange={(e) => {
                  const selected = e.target.files?.[0];
                  if (selected) void importFile(selected);
                  e.target.value = "";
                }}
              />
            </label>
            {fileName && (
              <Button
                kind="ghost"
                disabled={working}
                aria-label={t("Remove {name}", { name: fileName })}
                onClick={() => {
                  setFileAnswers([]);
                  setFileName("");
                  setDropped(0);
                }}
              >
                <X aria-hidden size={15} />
              </Button>
            )}
          </div>
        </div>

        <div className="space-y-4 p-4 sm:p-5">
          <div className="space-y-1">
            <h3 className="font-medium">{t("Paste a saved answer")}</h3>
            <p className="text-sm text-mute">
              {t(
                "Add individual answers you copied from an AI search session. Web links in the answer are detected automatically.",
              )}
            </p>
          </div>

          <div className="grid gap-3 sm:grid-cols-[minmax(0,2fr)_minmax(0,1fr)]">
            <Field label={t("Buyer question")}>
              <Input
                value={question}
                maxLength={500}
                placeholder={t("For example, Best dental clinic in Pune for root canal")}
                onChange={(e) => {
                  setPasteError("");
                  setQuestion(e.target.value);
                }}
              />
            </Field>
            <label className="flex min-w-0 flex-col gap-1.5 font-medium">
              {t("AI assistant")}
              <select
                value={assistantChoice}
                aria-label={t("AI assistant")}
                className="h-8 w-full min-w-0 rounded-md border border-field/70 bg-surface px-2.5 text-fg focus-visible:outline-2 focus-visible:outline-focus touch:h-11"
                onChange={(e) => setAssistantChoice(e.target.value as (typeof ASSISTANTS)[number])}
              >
                {ASSISTANTS.map((item) => (
                  <option key={item} value={item}>
                    {item === "Other" ? t("Other assistant") : item}
                  </option>
                ))}
              </select>
            </label>
          </div>

          {existingQuestions.length > 0 && (
            <div className="flex flex-wrap items-center gap-1.5">
              <span className="text-xs text-mute">{t("Reuse question")}</span>
              {existingQuestions.map((q) => (
                <button
                  key={q}
                  type="button"
                  onClick={() => setQuestion(q)}
                  className="max-w-full truncate rounded-md border border-line bg-inner px-2 py-0.5 text-xs text-fg2 hover:bg-hover focus-visible:outline-2 focus-visible:outline-focus"
                >
                  {q}
                </button>
              ))}
            </div>
          )}

          <div className="grid gap-3 sm:grid-cols-2">
            {assistantChoice === "Other" && (
              <Field label={t("Assistant name")}>
                <Input
                  value={customAssistant}
                  maxLength={80}
                  placeholder={t("For example, Copilot")}
                  onChange={(e) => setCustomAssistant(e.target.value)}
                />
              </Field>
            )}
            <Field label={t("Date or run note")} optional>
              <Input
                value={runLabel}
                maxLength={120}
                placeholder={t("For example, 2026-12-20 · Run 1")}
                onChange={(e) => setRunLabel(e.target.value)}
              />
            </Field>
          </div>

          <Field label={t("Saved answer text")}>
            <Textarea
              value={answerText}
              maxLength={20_000}
              placeholder={t("Paste the full reply saved from the AI assistant.")}
              onChange={(e) => {
                setPasteError("");
                setAnswerText(e.target.value);
              }}
            />
          </Field>

          <Field
            label={t("Cited URLs")}
            optional
            hint={t("Paste any source links shown beside the answer, one per line or separated by spaces.")}
          >
            <Input
              value={citationsText}
              maxLength={4000}
              placeholder="https://directory.example/pune-clinics"
              onChange={(e) => setCitationsText(e.target.value)}
            />
          </Field>

          {pasteError && (
            <p role="alert" className="text-sm text-fail">
              {pasteError}
            </p>
          )}

          <div className="flex flex-wrap items-center gap-3">
            <Button icon={Plus} onClick={addManualAnswer}>
              {t("Add saved answer")}
            </Button>
            {allAnswers.length > 0 && (
              <span role="status" className="text-sm text-mute">
                {tn(allAnswers.length, "{n} saved answer ready", "{n} saved answers ready", {
                  n: count(allAnswers.length),
                })}
              </span>
            )}
          </div>
        </div>

        {allAnswers.length > 0 && (
          <div className="space-y-3 p-4 sm:p-5">
            <div className="flex flex-wrap items-center justify-between gap-2">
              <div className="flex flex-wrap items-center gap-x-3 gap-y-1">
                <h3 className="font-medium">
                  {tn(allAnswers.length, "{n} saved answer", "{n} saved answers", {
                    n: count(allAnswers.length),
                  })}
                </h3>
                {dropped > 0 && (
                  <span className="text-sm text-mute">
                    {tn(dropped, "{n} row skipped", "{n} rows skipped", { n: count(dropped) })}
                  </span>
                )}
              </div>
              <Button
                size="sm"
                kind="ghost"
                onClick={() => {
                  setFileAnswers([]);
                  setManualAnswers([]);
                  setFileName("");
                  setDropped(0);
                }}
              >
                {t("Clear all")}
              </Button>
            </div>
            <ul className="divide-y divide-line rounded-lg border border-line bg-inner">
              {visibleAnswers.map((item, idx) => (
                <li key={item.id} className="flex items-start justify-between gap-3 px-3 py-2.5 text-sm">
                  <div className="min-w-0 flex-1 space-y-0.5">
                    <p className="font-medium wrap-anywhere">{item.question}</p>
                    <p className="text-xs text-mute wrap-anywhere">
                      {item.assistant}
                      {item.recordedAt ? ` · ${item.recordedAt}` : ""}
                      {item.runLabel ? ` · ${item.runLabel}` : ""}
                      {item.citations.length > 0
                        ? ` · ${tn(item.citations.length, "{n} citation", "{n} citations", { n: count(item.citations.length) })}`
                        : ""}
                    </p>
                  </div>
                  <Button
                    size="sm"
                    kind="ghost"
                    aria-label={t("Remove saved answer {n}", { n: idx + 1 })}
                    onClick={() => removeAnswer(item.id)}
                  >
                    <Trash2 aria-hidden size={14} />
                  </Button>
                </li>
              ))}
            </ul>
            {allAnswers.length > 5 && (
              <Button size="sm" kind="ghost" onClick={() => setShowAll((v) => !v)}>
                {showAll ? t("Show fewer") : t("Show all {n} answers", { n: count(allAnswers.length) })}
              </Button>
            )}
          </div>
        )}
      </div>

      {error && (
        <p role="alert" className="text-fail">
          {error}
        </p>
      )}

      <div className="flex flex-wrap items-center gap-3">
        <Button
          kind="primary"
          busy={working}
          disabled={working || !name.trim() || !allAnswers.length}
          onClick={submit}
        >
          {t("Review visibility")}
        </Button>
        {back && (
          <Button onClick={back} disabled={working}>
            {t("Return to review")}
          </Button>
        )}
        <p className="text-sm text-mute">
          {t("Answers stay on this device. No live AI searches or website requests are made.")}
        </p>
      </div>
    </section>
  );
}
