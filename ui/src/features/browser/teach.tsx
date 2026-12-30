import { GraduationCap } from "lucide-react";
import { type RefObject, useState } from "react";
import { draftStore, useDraftKey } from "@/features/chat/drafts";
import { t, tn } from "@/i18n";
import { Button, Checkbox, Field, Input, Textarea } from "@/kit";
import { useOwner } from "@/shell/role";
import { go } from "@/shell/router";
import { closePanel } from "@/shell/panel";
import { type RecordedStep, actionName, limit, recordedStep, type LessonStep } from "./lesson";
import { LessonDialog, type LessonTeacher } from "./lesson-dialog";

export function TeachRecording({ steps }: { steps: RecordedStep[] }) {
  const [chosen, set] = useState<LessonStep[]>();
  const owner = useOwner();
  if (!owner) return null;
  return (
    <>
      <Button
        icon={GraduationCap}
        disabled={!steps.length}
        onClick={() => set(steps.slice(0, limit).map(recordedStep))}
      >
        {t("Teach this task")}
      </Button>
      {chosen && <Lesson steps={chosen} more={steps.length > chosen.length} close={() => set(undefined)} />}
    </>
  );
}

const needsDetail = (step: LessonStep) => !["scroll", "back", "stop"].includes(step.action);

export function Lesson({ steps, more, close }: { steps: LessonStep[]; more: boolean; close: () => void }) {
  const key = useDraftKey("new");
  return (
    <BrowserLesson
      steps={steps}
      more={more}
      close={close}
      newChat
      adapt={(prompt) => {
        draftStore(key).set((d) => ({
          ...d,
          text: d.text.endsWith(prompt) ? d.text : [d.text, prompt].filter(Boolean).join("\n\n"),
        }));
        close();
        closePanel();
        go("/chat/new");
      }}
    />
  );
}

export function BrowserLesson({
  steps,
  more,
  close,
  adapt,
  newChat,
  teacher,
  returnTo,
}: {
  steps: LessonStep[];
  more: boolean;
  close: () => void;
  adapt: (prompt: string) => void;
  newChat?: boolean;
  teacher?: LessonTeacher & { finish: () => void };
  returnTo?: RefObject<HTMLElement | null>;
}) {
  const [name, setName] = useState("");
  const [goal, setGoal] = useState("");
  const [rows, setRows] = useState(() =>
    steps.map((step) => ({ ...step, keep: true, what: step.site ?? "" })),
  );
  const selected = rows.filter((r) => r.keep);
  const parts = selected.map(
    (r, i) => i + 1 + ". " + [actionName(r.action), r.what.trim()].filter(Boolean).join(" — "),
  );
  const body = [
    t("Goal"),
    goal.trim(),
    "",
    ...parts,
    "",
    t(
      "Verify the site and account first. If the page differs, stop and ask. Let me enter private details. Stop before sending, publishing, applying, paying or deleting.",
    ),
  ].join("\n");
  const edit = (n: number, patch: { keep?: boolean; what?: string }) =>
    setRows((prev) => prev.map((r, i) => (i === n ? { ...r, ...patch } : r)));
  return (
    <LessonDialog
      teacher={teacher}
      name={name}
      goal={goal}
      body={body}
      ready={!!selected.length && !selected.some((r) => needsDetail(r) && !r.what.trim())}
      words={{
        heading: t("Teach this task"),
        reviewHeading: t("Review browser lesson"),
        about: t(
          "Describe what to do, not the values you entered. Page text, typed values and screenshots are left out.",
        ),
        askIntro: t(
          "Adapt this browser lesson into a reusable checklist. Ask about missing details. Do not run it or save changes.",
        ),
        askNote: newChat
          ? t("Append a request to adapt this lesson to your new chat draft. You decide whether to send it.")
          : t("Append a request to adapt this lesson to this chat draft. You decide whether to send it."),
        workflowNote: newChat
          ? t(
              "A manual workflow for the lead agent. Review and publish separately. No recorded clicks are replayed.",
            )
          : undefined,
      }}
      adapt={adapt}
      close={close}
      unsaved={!!(name || goal || rows.some((r) => !r.keep || r.what !== (r.site ?? "")))}
      returnTo={returnTo}
    >
      <Field label={t("Lesson name")}>
        <Input
          maxLength={64}
          value={name}
          onChange={(e) => setName(e.target.value)}
          placeholder={t("Check new job openings")}
        />
      </Field>
      <Field label={t("What should the agent achieve?")}>
        <Textarea
          rows={2}
          maxLength={320}
          value={goal}
          onChange={(e) => setGoal(e.target.value)}
          placeholder={t("Shortlist suitable roles and explain why each fits.")}
        />
      </Field>
      <div>
        <h3 className="font-semibold">{tn(selected.length, "One step included", "{n} steps included")}</h3>
        {more && (
          <p className="text-sm text-warn">
            {t("Only the first {n} steps are shown. Check that the lesson is complete.", { n: limit })}
          </p>
        )}
        <ol className="mt-2 divide-y rounded-lg border border-line px-3">
          {rows.map((r, i) => (
            <li key={i} className="grid gap-2 py-3">
              <Checkbox
                label={i + 1 + ". " + actionName(r.action)}
                checked={r.keep}
                onChange={(v) => edit(i, { keep: v })}
              />
              {r.keep && (
                <Input
                  aria-label={t("Step {n} instructions", { n: i + 1 })}
                  placeholder={
                    r.action === "input"
                      ? t("Field purpose only, such as job title")
                      : needsDetail(r)
                        ? t("Describe the target or purpose")
                        : t("Optional instructions")
                  }
                  maxLength={180}
                  value={r.what}
                  onChange={(e) => edit(i, { what: e.target.value })}
                />
              )}
            </li>
          ))}
        </ol>
      </div>
    </LessonDialog>
  );
}
