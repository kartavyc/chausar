import { BookOpen, GraduationCap, MessagesSquare, Workflow } from "lucide-react";
import { useRef, useState } from "react";
import { useAction, useWorkspace } from "@/engine";
import { SkillWindow } from "@/features/agents/skills";
import { draftStore, useDraftKey } from "@/features/chat/drafts";
import { t, tn } from "@/i18n";
import { Button, Checkbox, Dialog, Field, Input, Textarea } from "@/kit";
import { useMay, useOwner } from "@/shell/role";
import { go } from "@/shell/router";
import { closePanel } from "@/shell/panel";
import { type RecordedStep, actionName, limit, recordedStep, routine, type LessonStep } from "./lesson";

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

const template = /\{[{%#]/;
const needsDetail = (step: LessonStep) => !["scroll", "back", "stop"].includes(step.action);

export function Lesson({ steps, more, close }: { steps: LessonStep[]; more: boolean; close: () => void }) {
  const [origin] = useState(
    () =>
      "browser-lesson:" +
      Array.from(crypto.getRandomValues(new Uint8Array(16)), (b) => b.toString(16).padStart(2, "0")).join(""),
  );
  const [name, setName] = useState("");
  const [goal, setGoal] = useState("");
  const [rows, setRows] = useState(() =>
    steps.map((step) => ({ ...step, keep: true, what: step.site ?? "" })),
  );
  const [review, setReview] = useState(false);
  const [proposal, show] = useState<string | null>(null);
  const [skill, setSkill] = useState<string>();
  const [saved, setSaved] = useState<string>();
  const mayPropose = useMay("skills.propose_lesson");
  const maySave = useMay("workflows.save");
  const mayAsk = useMay("messages.send");
  const ws = useWorkspace();
  const key = useDraftKey("new");
  const create = useAction("skills.propose_lesson");
  const save = useAction("workflows.save");
  const lock = useRef(false);
  const busy = create.isPending || save.isPending;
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
  const title = name.trim();
  const blocked =
    busy ||
    !/[\p{L}\p{N}]/u.test(title) ||
    !goal.trim() ||
    !selected.length ||
    selected.some((r) => needsDetail(r) && !r.what.trim());
  const invalid = template.test(title + body) || body.length > 12000;
  const edit = (n: number, patch: { keep?: boolean; what?: string }) =>
    setRows((prev) => prev.map((r, i) => (i === n ? { ...r, ...patch } : r)));
  const run = (kind: "workflow" | "skill" | "ask") => {
    if (!review || blocked || invalid || lock.current) return;
    lock.current = true;
    const unlock = () => {
      lock.current = false;
    };
    if (kind === "ask") {
      const prompt = [
        t(
          "Adapt this browser lesson into a reusable checklist. Ask about missing details. Do not run it or save changes.",
        ),
        title,
        body,
      ]
        .join("\n\n")
        .replace(/(^|\s)@/g, "$1＠");
      draftStore(key).set((d) => ({
        ...d,
        text: d.text.endsWith(prompt) ? d.text : [d.text, prompt].filter(Boolean).join("\n\n"),
      }));
      close();
      closePanel();
      go("/chat/new");
      return;
    }
    if (kind === "skill") {
      create.mutate(
        { name: title, body, description: goal.trim() },
        { onSuccess: (s) => setSkill(s.id), onSettled: unlock },
      );
    } else {
      save.mutate(
        { origin, title, description: goal.trim(), definition: routine(title, body) },
        { onSuccess: (w) => setSaved(w.id), onSettled: unlock },
      );
    }
  };
  return (
    <>
      <Dialog
        open={!proposal}
        width="lg"
        title={review ? t("Review browser lesson") : t("Teach this task")}
        about={
          review
            ? t("Check the exact instructions before saving. Nothing runs now.")
            : t(
                "Describe what to do, not the values you entered. Page text, typed values and screenshots are left out.",
              )
        }
        onOpenChange={(open) => {
          if (!open && !busy && !proposal) close();
        }}
        actions={
          <>
            {review && !saved && !skill && (
              <Button disabled={busy} onClick={() => setReview(false)}>
                {t("Edit steps")}
              </Button>
            )}
            {!review ? (
              <Button kind="primary" disabled={blocked || invalid} onClick={() => setReview(true)}>
                {t("Review lesson")}
              </Button>
            ) : (
              <Button onClick={close} disabled={busy}>
                {t("Done")}
              </Button>
            )}
          </>
        }
      >
        {review ? (
          <div className="grid gap-4">
            <div className="rounded-lg border border-line bg-inner p-4">
              <h3 className="text-lg font-semibold wrap-anywhere">{title}</h3>
              <div className="mt-2 text-sm whitespace-pre-wrap wrap-anywhere">{body}</div>
            </div>
            <p className="text-sm text-fg2">
              {t("Workspace: {name}", { name: ws.name })} ·{" "}
              {t("Saved lessons may be visible to teammates. Keep personal information out.")}
            </p>
            {mayPropose && (
              <Choice
                text={t(
                  "After acceptance, agents using all workspace skills can follow this. Tool access stays the same.",
                )}
              >
                {skill ? (
                  <Button icon={BookOpen} onClick={() => show(skill)}>
                    {t("Review skill")}
                  </Button>
                ) : (
                  <Button
                    icon={BookOpen}
                    busy={create.isPending}
                    disabled={busy}
                    onClick={() => run("skill")}
                  >
                    {t("Propose a skill")}
                  </Button>
                )}
              </Choice>
            )}
            {maySave && (
              <Choice
                text={t(
                  "A manual workflow for the lead agent. Review and publish separately. No recorded clicks are replayed.",
                )}
              >
                {saved ? (
                  <Button
                    icon={Workflow}
                    onClick={() => {
                      close();
                      closePanel();
                      go("/workflows/" + saved);
                    }}
                  >
                    {t("Open workflow")}
                  </Button>
                ) : (
                  <Button
                    icon={Workflow}
                    busy={save.isPending}
                    disabled={busy}
                    onClick={() => run("workflow")}
                  >
                    {t("Save workflow draft")}
                  </Button>
                )}
              </Choice>
            )}
            {mayAsk && (
              <Choice
                text={t(
                  "Append a request to adapt this lesson to your new chat draft. You decide whether to send it.",
                )}
              >
                <Button icon={MessagesSquare} disabled={busy} onClick={() => run("ask")}>
                  {t("Adapt in chat")}
                </Button>
              </Choice>
            )}
          </div>
        ) : (
          <div className="grid gap-4">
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
              <h3 className="font-semibold">
                {tn(selected.length, "One step included", "{n} steps included")}
              </h3>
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
            {invalid && (
              <p role="alert" className="text-fail">
                {t("Use short, plain instructions without template expressions.")}
              </p>
            )}
          </div>
        )}
      </Dialog>
      {proposal && <SkillWindow id={proposal} onClose={() => show(null)} />}
    </>
  );
}
function Choice({ text, children }: { text: string; children: React.ReactNode }) {
  return (
    <div className="flex flex-wrap items-center gap-3 border-t border-line pt-3">
      <div className="min-w-48">{children}</div>
      <p className="min-w-0 flex-1 basis-56 text-sm text-fg2">{text}</p>
    </div>
  );
}
