import { t } from "@/i18n";
import { Button, Field, Input } from "@/kit";
import { ResearchReview, researchLimit, type useResearchCheck } from "./report-research";
import { MoneySources, ReportSources, type MoneyEvidence } from "./report-sources";
import { type Notes, type Topic, promptsFor } from "./report-starters";

export function ReportBuilder({
  topic,
  notes,
  change,
  track,
  research,
}: {
  topic: Topic;
  notes: Notes;
  change: (next: Notes) => void;
  track: (item: MoneyEvidence) => void;
  research: ReturnType<typeof useResearchCheck>;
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
          {topic === "research" && !!records.length && (
            <>
              <p className="text-fg2">
                {records.length >= researchLimit
                  ? t("Five sources included. Remove one to choose another.")
                  : t(
                      "We check the selected records before preview and save. Editing the full text stops these checks.",
                    )}
              </p>
              <ResearchReview
                check={research}
                replace={(old, latest) =>
                  change({
                    ...notes,
                    records: records.flatMap((row) => (row !== old ? [row] : latest ? [latest] : [])),
                  })
                }
              />
            </>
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
            <div key={key} className="min-w-0 space-y-1 wrap-anywhere">
              <Field label={t("Finding from {source}", { source: text })} optional>
                <Input
                  value={notes.findings?.[key] ?? ""}
                  onChange={(event) =>
                    change({ ...notes, findings: { ...notes.findings, [key]: event.target.value } })
                  }
                />
              </Field>
              <Button
                size="sm"
                kind="ghost"
                onClick={() => change({ ...notes, records: records.filter((r) => r.key !== key) })}
              >
                {t("Remove source")}
              </Button>
            </div>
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
