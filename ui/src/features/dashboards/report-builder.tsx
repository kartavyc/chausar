import { t } from "@/i18n";
import { Field, Input } from "@/kit";
import { MoneySources, ReportSources, type MoneyEvidence } from "./report-sources";
import { type Notes, type Topic, promptsFor } from "./report-starters";

export function ReportBuilder({
  topic,
  notes,
  change,
  track,
}: {
  topic: Topic;
  notes: Notes;
  change: (next: Notes) => void;
  track: (item: MoneyEvidence) => void;
}) {
  const { records = [], answers = {}, amounts } = notes;
  return (
    <div className="space-y-3 border-y border-line py-3 text-sm">
      {topic === "figures" ? (
        !amounts && (
          <MoneySources
            insert={(item) => {
              track(item);
              change({ ...notes, amounts: item.text });
            }}
          />
        )
      ) : (
        <>
          <p className="text-fg2">
            {t("Choose what readers can see. Only the lines you include will be copied.")}
          </p>
          <div className="max-h-60 overflow-y-auto">
            <ReportSources
              topic={topic}
              picker={{
                selected: records,
                toggle: (item) => {
                  const rest = records.filter((row) => row.key !== item.key);
                  change({ ...notes, records: rest.length === records.length ? [...rest, item] : rest });
                },
              }}
            />
          </div>
          {!!records.length && (
            <p role="status" className="font-medium">
              {t("Included in this draft · {n}", { n: records.length })}
            </p>
          )}
        </>
      )}
      <details>
        <summary className="cursor-pointer py-1 font-medium text-link">{t("Fill in the sections")}</summary>
        <p className="mt-1 text-fg2">
          {t(
            "For each figure, name the source, date, period and unit. Leave anything you can’t check blank.",
          )}
        </p>
        <div className="mt-3 grid gap-3">
          {records.map(({ key, text }) => (
            <Field
              className="min-w-0 wrap-anywhere"
              key={key}
              label={t("Finding from {source}", { source: text })}
              optional
            >
              <Input
                value={notes.findings?.[key] ?? ""}
                onChange={(event) =>
                  change({ ...notes, findings: { ...notes.findings, [key]: event.target.value } })
                }
              />
            </Field>
          ))}
          {promptsFor(topic, notes).prompts.map((heading) => (
            <Field key={heading} label={heading}>
              <Input
                value={answers[heading] ?? ""}
                onChange={(event) =>
                  change({ ...notes, answers: { ...answers, [heading]: event.target.value } })
                }
              />
            </Field>
          ))}
        </div>
      </details>
      <p className="text-fg2">
        {t("Editing the report source below keeps your text and closes these choices.")}
      </p>
    </div>
  );
}
