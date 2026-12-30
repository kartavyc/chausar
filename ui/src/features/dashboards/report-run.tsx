import { useState } from "react";
import type { ReportRunDraft, ReportRunSource } from "@/contracts";
import { t } from "@/i18n";
import { Checkbox, Field, Textarea } from "@/kit";
import { promptsFor, reportText } from "./report-starters";

export type CheckedReport = { source: ReportRunSource; draft: ReportRunDraft };

export function useCheckedReport(report?: CheckedReport) {
  const [omit, hide] = useState<number[]>([]);
  const [answers, set] = useState<Record<string, string>>({});
  if (!report) return;
  const { source, draft } = report;
  const rows = draft.rows.map((_, index) => index).filter((i) => !omit.includes(i));
  const notes = Object.entries(answers)
    .filter(([, answer]) => answer.trim())
    .map(([label, answer]) => "## " + label + "\n\n" + reportText(answer));
  return {
    report,
    answers,
    set,
    hide,
    omit,
    check: { source, revision: draft.revision, rows },
    body: [draft.heading + rows.map((i) => "\n- " + draft.rows[i]).join(""), ...notes].join("\n\n"),
  };
}

export function CheckedSources({ review }: { review: NonNullable<ReturnType<typeof useCheckedReport>> }) {
  const {
    report: { source, draft },
    answers,
    set,
    hide,
    omit,
  } = review;
  const { prompts } = promptsFor(source.topic, source.topic === "figures" ? { amounts: review.body } : {});
  return (
    <div className="grid min-w-0 grid-cols-1 gap-3 border-y border-line py-3 text-sm wrap-anywhere">
      <p>
        {t(
          "Only checked records go into the report. Review private details before saving. AI advice stays in chat.",
        )}
      </p>
      {draft.more && (
        <p>{t("Some matches are not shown. Ask a more specific question to narrow the list.")}</p>
      )}
      {draft.rows.map((text, i) => (
        <Checkbox
          key={i}
          checked={!omit.includes(i)}
          label={text.replace(/\\(.)/gu, "$1")}
          onChange={(include) => hide(include ? omit.filter((index) => index !== i) : [...omit, i])}
        />
      ))}
      {!review.check.rows.length && <p role="alert">{t("Choose at least one source.")}</p>}
      <details>
        <summary className="cursor-pointer font-medium text-link">{t("Fill in the sections")}</summary>
        <div className="mt-3 grid gap-3">
          {prompts.map((label) => (
            <Field key={label} label={label} optional>
              <Textarea
                rows={2}
                value={answers[label] ?? ""}
                onChange={(e) => set({ ...answers, [label]: e.target.value })}
              />
            </Field>
          ))}
        </div>
      </details>
    </div>
  );
}
