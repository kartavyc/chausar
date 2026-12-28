/**
 * Review a worked example or the action categories from an existing in-app recording.
 */
import { type RefObject, useState } from "react";
import { LessonDialog } from "@/features/browser/lesson-dialog";
import { LessonRecording, type RecordingLesson } from "@/features/browser/lesson-recording";
import { BrowserLesson } from "@/features/browser/teach";
import { t } from "@/i18n";
import { Field, Input, Textarea } from "@/kit";
import { useOwner } from "@/shell/role";
import { stepLines, taskLesson, taskStepLimit } from "./teach-task-lesson";

export function TeachTask({
  adapt,
  close,
  returnTo,
}: {
  adapt: (prompt: string) => void;
  close: () => void;
  returnTo?: RefObject<HTMLElement | null>;
}) {
  const owner = useOwner();
  const [recording, setRecording] = useState<RecordingLesson>();
  const [name, setName] = useState("");
  const [goal, setGoal] = useState("");
  const [example, setExample] = useState("");
  const [typed, setTyped] = useState("");
  const [result, setResult] = useState("");
  const steps = stepLines(typed);
  const tooMany = steps.length > taskStepLimit;
  if (recording && owner) {
    return (
      <BrowserLesson {...recording} adapt={adapt} close={() => setRecording(undefined)} returnTo={returnTo} />
    );
  }
  return (
    <LessonDialog
      name={name}
      goal={goal}
      body={taskLesson({ goal, example, steps, result })}
      ready={!!steps.length && !tooMany}
      words={{
        heading: t("Teach a task"),
        reviewHeading: t("Review task lesson"),
        about: t(
          "Type a worked example. Nothing is recorded or run. Use made-up details, not passwords or private information.",
        ),
        askIntro: t(
          "Adapt this task lesson into a reusable checklist. Ask about missing details. Do not run it or save changes.",
        ),
        askNote: t(
          "Append a request to adapt this lesson to this chat draft. You decide whether to send it.",
        ),
        workflowNote: t(
          "A manual workflow for the lead agent. Review and publish separately. Saving does not run it.",
        ),
      }}
      adapt={adapt}
      close={close}
      unsaved={!!(name || goal || example || typed || result)}
      returnTo={returnTo}
    >
      {owner && <LessonRecording choose={setRecording} />}
      <Field label={t("Lesson name")}>
        <Input
          maxLength={64}
          value={name}
          onChange={(e) => setName(e.target.value)}
          placeholder={t("Answer a new enquiry")}
        />
      </Field>
      <Field label={t("What should the agent achieve?")}>
        <Textarea
          rows={2}
          maxLength={320}
          value={goal}
          onChange={(e) => setGoal(e.target.value)}
          placeholder={t("Draft a clear reply with the price and the next step.")}
        />
      </Field>
      <Field label={t("Example you started with (optional)")}>
        <Textarea
          rows={2}
          maxLength={2000}
          value={example}
          onChange={(e) => setExample(e.target.value)}
          placeholder={t("A made-up customer asks the price of ten printed banners.")}
        />
      </Field>
      <Field label={t("Steps you took, one per line")}>
        <Textarea
          rows={5}
          maxLength={8000}
          value={typed}
          onChange={(e) => setTyped(e.target.value)}
          placeholder={[t("Read what was asked"), t("Check the price list"), t("Write the reply")].join("\n")}
        />
      </Field>
      {tooMany && (
        <p role="alert" className="text-fail">
          {t("Use no more than {n} steps.", { n: taskStepLimit })}
        </p>
      )}
      <Field label={t("What a good result looks like (optional)")}>
        <Textarea
          rows={2}
          maxLength={2000}
          value={result}
          onChange={(e) => setResult(e.target.value)}
          placeholder={t("A short reply with the total, delivery date and one question.")}
        />
      </Field>
    </LessonDialog>
  );
}
