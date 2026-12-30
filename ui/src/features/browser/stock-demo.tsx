import { type RefObject, useState } from "react";
import { t } from "@/i18n";
import { Button, Dialog, Field, Input, Select } from "@/kit";
import { LessonDialog } from "./lesson-dialog";
import {
  columnName,
  columns,
  example,
  instructions,
  reportName,
  reports,
  result,
  stockLesson,
  type Check,
  type Column,
} from "./stock-lesson";
import { Rehearsal } from "./stock-rehearsal";
import { StockTable } from "./stock-table";

type Capture =
  | { at: "order" }
  | { at: "stock"; mismatch?: boolean }
  | { at: "report"; column: Column }
  | { at: "complete" | "stopped"; check: Check };

type Props = {
  back: () => void;
  adapt: (prompt: string) => void;
  returnTo?: RefObject<HTMLElement | null>;
};

// Only buttons in this fictional page advance the demonstration. Leaving the
// page destroys it. Even a complete example needs an explicit stop and review.
export function StockDemo(props: Props) {
  const [capture, set] = useState<Capture>({ at: "order" });
  if (capture.at === "stopped") return <EditCheck {...props} initial={capture.check} />;
  const count = capture.at === "order" ? 0 : capture.at === "stock" ? 1 : capture.at === "report" ? 2 : 3;
  return (
    <Dialog
      open
      title={t("Demonstrating a stock check")}
      about={t("Only choices on this sample page are recorded. Leaving or reloading discards them.")}
      onOpenChange={(open) => {
        if (!open) props.back();
      }}
      actions={
        <>
          <Button onClick={props.back}>{t("Discard steps")}</Button>
          <Button
            kind="primary"
            disabled={capture.at !== "complete"}
            onClick={() => {
              if (capture.at === "complete") set({ at: "stopped", check: capture.check });
            }}
          >
            {t("Stop and edit")}
          </Button>
        </>
      }
    >
      <div className="grid gap-4">
        <p role="status" className="font-medium">
          {t("Recording · {n} of 3 steps", { n: count })}
        </p>
        <div className="grid gap-3 rounded-lg border border-line bg-inner p-3">
          <h3 className="font-semibold">{t("Print shop · Sample orders")}</h3>
          {capture.at === "order" ? (
            <Button className="justify-self-start" onClick={() => set({ at: "stock" })}>
              {t("Open order 104")}
            </Button>
          ) : (
            <StockTable
              order={example}
              choose={
                capture.at === "stock"
                  ? (item, column) => {
                      if (item !== example.item) set({ at: "stock", mismatch: true });
                      else set({ at: "report", column });
                    }
                  : undefined
              }
            />
          )}
          {capture.at === "stock" && (
            <>
              <p>{t("Choose a stock count in the row for the ordered size.")}</p>
              {capture.mismatch && (
                <p role="alert">{t("That size does not match the order. Choose again.")}</p>
              )}
            </>
          )}
          {capture.at === "report" && (
            <>
              <p>{t("Counting: {column}", { column: columnName(capture.column) })}</p>
              <div className="flex flex-wrap gap-2">
                {reports.map((report) => (
                  <Button
                    key={report}
                    onClick={() => set({ at: "complete", check: { column: capture.column, report } })}
                  >
                    {reportName(report)}
                  </Button>
                ))}
              </div>
            </>
          )}
          {capture.at === "complete" && <p>{result(example, capture.check)}</p>}
        </div>
      </div>
    </Dialog>
  );
}

function EditCheck({ initial, back, adapt, returnTo }: Props & { initial: Check }) {
  const [check, set] = useState(initial);
  const [name, rename] = useState(t("Check paper stock"));
  const { goal, body } = stockLesson(check);
  return (
    <LessonDialog
      name={name}
      goal={goal}
      body={body}
      ready
      words={{
        heading: t("Edit stock check"),
        reviewHeading: t("Review stock check"),
        about: t("Recording stopped. Correct the steps and check the sample result before saving."),
        askIntro: t(
          "Adapt this task lesson into a reusable checklist. Ask about missing details. Do not run it or save changes.",
        ),
        askNote: t(
          "Append a request to adapt this lesson to this chat draft. You decide whether to send it.",
        ),
        skillNote: t(
          "Save a draft to rehearse on another order. Acceptance is separate. Nothing runs or changes stock.",
        ),
      }}
      afterProposal={(skill) => <Rehearsal skill={skill} />}
      close={back}
      adapt={adapt}
      returnTo={returnTo}
      unsaved
    >
      <Field label={t("Lesson name")}>
        <Input maxLength={64} value={name} onChange={(e) => rename(e.target.value)} />
      </Field>
      <p>1. {instructions(check)[0]}</p>
      <Field label={t("2. Match the size and count sheets")}>
        <Select
          value={check.column}
          options={columns.map((value) => ({ value, label: columnName(value) }))}
          onChange={(column) => set({ ...check, column })}
        />
      </Field>
      <Field label={t("3. Compare with the order")}>
        <Select
          value={check.report}
          options={reports.map((value) => ({ value, label: reportName(value) }))}
          onChange={(report) => set({ ...check, report })}
        />
      </Field>
      <StockTable order={example} />
      <p role="status" className="font-medium">
        {result(example, check)}
      </p>
    </LessonDialog>
  );
}
