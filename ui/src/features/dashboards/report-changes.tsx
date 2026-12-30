import { useEffect, useState, type ReactNode } from "react";
import type { ReportPreview } from "@/contracts";
import { useCall } from "@/engine";
import { t } from "@/i18n";
import { Button } from "@/kit";
import { readingText } from "./report-reading";

type Source = { title: string; format: string; body: string };

// Trim the unchanged edges once. A large pasted table must not make comparing
// two revisions quadratic. Show the entire span, including any lines in common.
function sharedEdges(before: string[], after: string[]) {
  let start = 0;
  while (start < before.length && before[start] === after[start]) start++;
  let end = 0;
  while (end < Math.min(before.length, after.length) - start && before.at(-1 - end) === after.at(-1 - end))
    end++;
  return { start, end };
}

export function changedSpan(a: string, b: string) {
  const before = a.split("\n");
  const after = b.split("\n");
  const { start, end } = sharedEdges(before, after);
  return {
    line: start + 1,
    before: before.slice(start, before.length - end),
    after: after.slice(start, after.length - end),
  };
}

// Keep a changed amount beside its label. Use whole words so a Devanagari
// syllable, a currency sign or a group of digits is never split for emphasis.
function wording(lines: string[], other: string[]) {
  if (lines.length !== 1 || other.length !== 1) return lines.join("\n");
  const words = lines[0]!.split(/(\s+)/u);
  const { start, end } = sharedEdges(words, other[0]!.split(/(\s+)/u));
  const stop = words.length - end;
  if ((!start && !end) || start === stop) return lines[0];
  return (
    <>
      {words.slice(0, start).join("")}
      <strong className="font-semibold">{words.slice(start, stop).join("")}</strong>
      {words.slice(stop).join("")}
    </>
  );
}

export function ReportDetails({ label, children }: { label: string; children: ReactNode }) {
  const [open, show] = useState(false);
  return (
    <details onToggle={(event) => show(event.currentTarget.open)} className="space-y-3 text-sm">
      <summary className="cursor-pointer font-medium text-link">{label}</summary>
      {open && children}
    </details>
  );
}

type Pair = { before: Source; after: Source; from: string; to: string };
type Reading = { before: string; after: string; samePreview: boolean };

export function SourceChanges({ preview, ...pair }: Pair & { preview?: ReportPreview }) {
  const { before, after } = pair;
  if (before.body === after.body && before.format === after.format) {
    return <ReportComparison {...pair} />;
  }
  return <CompareText {...pair} preview={preview} />;
}

// History mounts a fresh comparison for each checked revision. The editor
// mounts one only while reviewing the exact draft it has already previewed.
function CompareText({ preview, ...pair }: Pair & { preview?: ReportPreview }) {
  const call = useCall();
  const [reading, setReading] = useState<Reading | null>();
  const [attempt, retry] = useState(0);
  const { format: oldFormat, body: oldBody } = pair.before;
  const { format, body } = pair.after;
  useEffect(() => {
    const guard = new AbortController();
    const compare = async () => {
      const [a, b] = await Promise.all([
        call("dashboards.report_preview", { format: oldFormat, body: oldBody }, guard.signal),
        preview ?? call("dashboards.report_preview", { format, body }, guard.signal),
      ]);
      if (guard.signal.aborted) return;
      // Never interpret source as markup, even if an old preview fails.
      const before = readingText(a.html);
      const after = readingText(b.html);
      setReading(before && after ? { before, after, samePreview: a.html === b.html } : null);
    };
    void compare().catch(() => {
      if (!guard.signal.aborted) setReading(null);
    });
    return () => guard.abort();
  }, [attempt, call, oldFormat, oldBody, format, body, preview]);
  return (
    <ReportComparison
      {...pair}
      reading={reading}
      onRetry={() => {
        setReading(undefined);
        retry(attempt + 1);
      }}
    />
  );
}

function textSummary(reading: Reading, text?: ReturnType<typeof changedSpan>) {
  if (!text)
    return reading.samePreview
      ? t("The preview is unchanged. See the source for details.")
      : t("The words and figures match. Formatting, charts or other details changed.");
  if (!text.before.length) return t("Text added");
  if (!text.after.length) return t("Text removed");
  return t("Changed wording or figures");
}

export function ReportComparison({
  reading,
  onRetry,
  ...pair
}: Pair & { reading?: Reading | null; onRetry?: () => void }) {
  const { before, after, from, to } = pair;
  const title = before.title !== after.title;
  const format = before.format !== after.format;
  const body = before.body !== after.body;
  const compare = format || body;
  // A soft wrap or a different amount of HTML indentation isn't a wording change.
  const words = (value: string) => value.replace(/\s+/gu, " ").trim();
  const text =
    reading && words(reading.before) !== words(reading.after)
      ? changedSpan(reading.before, reading.after)
      : undefined;
  const sides = [
    { label: from, source: before, lines: text?.before, other: text?.after },
    { label: to, source: after, lines: text?.after, other: text?.before },
  ];
  return (
    <div className="space-y-3 text-sm">
      {!title && (
        <h3 className="font-semibold wrap-anywhere" dir="auto">
          {before.title}
        </h3>
      )}
      <div role="status" className="text-fg2">
        {title && <p>{compare ? t("The title changed.") : t("Only the title changed.")}</p>}
        {format && <p>{t("The report format changed.")}</p>}
        {!compare && !title && <p>{t("The title, format and source are unchanged.")}</p>}
        {compare && reading === undefined && <p>{t("Comparing report text…")}</p>}
        {reading && <p>{textSummary(reading, text)}</p>}
      </div>
      {reading === null && (
        <div role="alert" className="flex flex-wrap items-center gap-2">
          {t("Couldn’t compare the report text.")}
          <Button size="sm" onClick={onRetry}>
            {t("Try again")}
          </Button>
        </div>
      )}
      {!title && !format && !text ? (
        <p className="flex flex-wrap gap-x-5 gap-y-1 font-medium">
          <span>{from}</span>
          <span>{to}</span>
        </p>
      ) : (
        <div className="grid gap-3 sm:grid-cols-2">
          {sides.map(({ label, source, lines, other }) => (
            <section
              key={label}
              aria-label={label}
              className="min-w-0 space-y-2 rounded-lg border border-line p-3"
            >
              <h4 className="font-medium text-fg2">{label}</h4>
              {title && (
                <p className="font-semibold wrap-anywhere" dir="auto">
                  {source.title}
                </p>
              )}
              {format && <p>{source.format === "html" ? "HTML" : "Markdown"}</p>}
              {lines &&
                (lines.length ? (
                  <div
                    dir="auto"
                    tabIndex={0}
                    className="max-h-64 overflow-auto text-base leading-relaxed whitespace-pre-wrap tabular-nums wrap-anywhere"
                  >
                    {wording(lines, other!)}
                  </div>
                ) : (
                  <p className="text-mute">{t("No text here")}</p>
                ))}
            </section>
          ))}
        </div>
      )}
      {body && (
        <ReportDetails label={t("Show source changes")}>
          <SourceLines {...pair} />
        </ReportDetails>
      )}
    </div>
  );
}

export function SourceLines({ before, after, from, to }: Pair) {
  const change = changedSpan(before.body, after.body);
  return (
    <div className="space-y-2">
      <p>{t("Changed section from line {n}", { n: change.line })}</p>
      <div className="grid gap-3 sm:grid-cols-2">
        {[
          { label: from, source: before, lines: change.before },
          { label: to, source: after, lines: change.after },
        ].map(({ label, source, lines }) => (
          <section key={label} className="min-w-0 rounded-lg border border-line p-3">
            <h4 className="font-medium wrap-anywhere">
              {label} · {source.format === "html" ? "HTML" : "Markdown"}
            </h4>
            {lines.length ? (
              <pre
                dir="auto"
                tabIndex={0}
                className="mt-2 max-h-64 overflow-auto whitespace-pre-wrap wrap-anywhere"
              >
                {lines.join("\n")}
              </pre>
            ) : (
              <p>{t("No lines here")}</p>
            )}
          </section>
        ))}
      </div>
    </div>
  );
}
