/**
 * Teach from examples or reviewed action types on a live or recorded browser tab.
 */
import { lazy, type RefObject, useRef, useState } from "react";
import { useCurrentServer, useHasAll, useOp, useWorkspace } from "@/engine";
import { StockDemo } from "@/features/browser/stock-demo";
import { SavedChecks } from "@/features/browser/stock-rehearsal";
import { TeachingDialog, teachingOps } from "@/features/agents/skill-teaching";
import { LessonDialog, type LessonTeacher } from "@/features/browser/lesson-dialog";
import { LessonRecording, type RecordingLesson } from "@/features/browser/lesson-recording";
import { BrowserLesson } from "@/features/browser/teach";
import { t } from "@/i18n";
import { Button, Dialog, Field, Input, Textarea } from "@/kit";
import { useOwner, useMay } from "@/shell/role";
import { stepLines, taskLesson, taskStepLimit } from "./teach-task-lesson";

const ShowTask = lazy(() => import("@/features/browser/show-task"));

export function TeachTask({
  teacher,
  adapt,
  close,
  returnTo,
}: {
  teacher?: LessonTeacher;
  adapt: (prompt: string) => void;
  close: () => void;
  returnTo?: RefObject<HTMLElement | null>;
}) {
  const owner = useOwner();
  const ws = useWorkspace();
  const scope = JSON.stringify([useCurrentServer().id, ws.id, teacher?.agent.id, teacher?.conversationId]);
  const canDraft = useHasAll([...teachingOps, "skills.draft_lesson"]);
  const mayDraft = useMay("skills.draft_lesson");
  const assistant =
    owner && canDraft && mayDraft && teacher?.agent.workspace_id === ws.id ? teacher : undefined;
  const me = useOp("people.me", {}, { topics: ["devices", "workspaces"] });
  const live = useHasAll([
    "browser.tabs",
    "browser.tab",
    "browser.watch",
    "browser.profiles",
    "browser.take",
    "browser.hand_back",
    "browser.input",
    "browser.select_tab",
  ]);
  const canShow = owner && !me.error && me.data?.host_owner && live;
  const [showing, show] = useState<string>();
  const [interrupted, interrupt] = useState(false);
  const available = useHasAll(["skills.propose_lesson", "skills.list", "skills.get"]);
  const mayPropose = useMay("skills.propose_lesson");
  const supported = owner && available && mayPropose;
  const [demo, setDemo] = useState<{ workspace: string; page: "record" | "saved" | "interrupted" }>();
  const [recording, setRecording] = useState<RecordingLesson & { scope: string; live: boolean }>();
  const [name, setName] = useState("");
  const [goal, setGoal] = useState("");
  const [example, setExample] = useState("");
  const [typed, setTyped] = useState("");
  const [result, setResult] = useState("");
  const steps = stepLines(typed);
  const tooMany = steps.length > taskStepLimit;
  if (showing || recording || interrupted) {
    if (
      interrupted ||
      !owner ||
      (showing ?? recording?.scope) !== scope ||
      ((showing || recording?.live) && !canShow)
    ) {
      if (!interrupted) {
        interrupt(true);
        setRecording(undefined);
        show(undefined);
      }
      return (
        <Dialog
          open
          title={t("Task interrupted")}
          about={t(
            "Unsaved steps were discarded. Check the workspace and owner access before starting again.",
          )}
          onOpenChange={(open) => {
            if (!open) close();
          }}
          returnTo={returnTo}
          actions={<Button onClick={close}>{t("Back to chat")}</Button>}
        />
      );
    }
    if (showing)
      return (
        <ShowTask
          back={() => show(undefined)}
          choose={(lesson) => {
            setRecording({ ...lesson, scope, live: true });
            show(undefined);
          }}
        />
      );
  }
  if (demo) {
    const back = () => setDemo(undefined);
    if (!supported || demo.workspace !== ws.id || demo.page === "interrupted") {
      if (demo.page !== "interrupted") setDemo({ ...demo, page: "interrupted" });
      return (
        <Dialog
          open
          title={t("Stock check interrupted")}
          about={t(
            "Unsaved steps were discarded. Check the workspace and owner access before starting again.",
          )}
          onOpenChange={(open) => {
            if (!open) close();
          }}
          returnTo={returnTo}
          actions={<Button onClick={close}>{t("Back to chat")}</Button>}
        />
      );
    }
    if (demo.page === "saved") return <SavedChecks close={back} />;
    return <StockDemo back={back} adapt={adapt} returnTo={returnTo} />;
  }
  if (recording && owner) {
    return (
      <BrowserLesson
        {...recording}
        teacher={assistant && { ...assistant, finish: close }}
        adapt={adapt}
        close={() => setRecording(undefined)}
        returnTo={returnTo}
      />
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
          "Teach with an example. Use made-up details and leave out passwords and private information.",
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
      {assistant && <ResumeLesson key={scope} teacher={assistant} />}
      {owner && (
        <LessonRecording
          choose={(lesson) => setRecording({ ...lesson, scope, live: false })}
          show={canShow ? () => show(scope) : undefined}
          sample={supported ? (page) => setDemo({ workspace: ws.id, page }) : undefined}
        />
      )}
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

function ResumeLesson({ teacher }: { teacher: LessonTeacher }) {
  const trigger = useRef<HTMLButtonElement>(null);
  const [opened, open] = useState<string>();
  const session = useOp("skills.teaching_session", { id: teacher.agent.id }, { topics: ["conversations"] });
  const current = session.data;
  return (
    <>
      {current && !session.error && (
        <Button ref={trigger} className="justify-self-start" onClick={() => open(current.id)}>
          {t("Resume teaching")}
        </Button>
      )}
      {opened && (
        <TeachingDialog
          returnTo={trigger}
          agent={teacher.agent}
          opened={opened}
          close={() => open(undefined)}
        />
      )}
    </>
  );
}
