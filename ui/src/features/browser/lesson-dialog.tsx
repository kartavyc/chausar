/**
 * The one review a lesson goes through, however it was demonstrated. The owner reads the exact
 * words, then chooses a skill proposal, an unpublished manual workflow or a chat draft. Nothing
 * runs or accepts a skill. Only an explicit draft request sends the review to an agent.
 */
import { BookOpen, MessagesSquare, Workflow } from "lucide-react";
import { type ReactNode, type RefObject, useRef, useState } from "react";
import type { Agent, Skill } from "@/contracts";
import { useAction, useHasAll, useOp, useWorkspace } from "@/engine";
import { agentName } from "@/features/agents/names";
import { TeachingDialog } from "@/features/agents/skill-teaching";
import { SkillWindow } from "@/features/agents/skills";
import { language, t } from "@/i18n";
import { Button, Dialog, ErrorNote, confirm } from "@/kit";
import { useMay } from "@/shell/role";
import { go } from "@/shell/router";
import { closePanel } from "@/shell/panel";
import { routine } from "./lesson";

export type LessonTeacher = { agent: Agent; conversationId?: string };

const template = /\{[{%#]/;

/** What differs between a browser demonstration and a typed one. */
export type LessonWords = {
  heading: string;
  reviewHeading: string;
  about: string;
  askIntro: string;
  askNote: string;
  workflowNote?: string;
  skillNote?: string;
};

export function LessonDialog({
  teacher,
  name,
  goal,
  body,
  ready,
  words,
  adapt,
  close,
  unsaved,
  returnTo,
  children,
  afterProposal,
}: {
  teacher?: LessonTeacher & { finish: () => void };
  name: string;
  goal: string;
  body: string;
  /** The demonstration itself is complete enough to review. */
  ready: boolean;
  words: LessonWords;
  /** Put the request in a chat draft. It is never sent from here. */
  adapt: (prompt: string) => void;
  close: () => void;
  /** Closing now would lose typed words, so ask first. */
  unsaved?: boolean;
  returnTo?: RefObject<HTMLElement | null>;
  /** The fields that describe the demonstration. */
  children: ReactNode;
  afterProposal?: (skill: Skill) => ReactNode;
}) {
  // The engine creates at most one workflow for this origin, so a retry cannot make a copy.
  const [origin] = useState(
    () =>
      "browser-lesson:" +
      Array.from(crypto.getRandomValues(new Uint8Array(16)), (b) => b.toString(16).padStart(2, "0")).join(""),
  );
  const [review, setReview] = useState<{ agentUpdatedAt?: number }>();
  const [proposal, show] = useState<string | null>(null);
  const [skill, setSkill] = useState<Skill>();
  const [saved, setSaved] = useState<string>();
  const supportsProposals = useHasAll(["skills.propose_lesson"]);
  const mayPropose = useMay("skills.propose_lesson") && supportsProposals;
  const maySave = useMay("workflows.save");
  const mayAsk = useMay("messages.send");
  const ws = useWorkspace();
  const create = useAction("skills.propose_lesson");
  const save = useAction("workflows.save");
  const draft = useAction("skills.draft_lesson", { quiet: true });
  const [started, start] = useState<string>();
  const [previous, resume] = useState<string>();
  const session = useOp(
    "skills.teaching_session",
    { id: teacher?.agent.id ?? "" },
    { enabled: !!teacher && !!review, topics: ["conversations"] },
  );
  const current = session.data;
  const changed = teacher?.agent.updated_at !== review?.agentUpdatedAt;
  const lock = useRef(false);
  const busy = create.isPending || save.isPending || draft.isPending;
  const title = name.trim();
  const blocked = busy || !/[\p{L}\p{N}]/u.test(title) || !goal.trim() || !ready;
  const invalid = template.test(title + body) || body.length > 12000;
  const leave = async () => {
    if (
      unsaved &&
      !skill &&
      !saved &&
      !(await confirm({
        title: t("Discard this lesson?"),
        about: t("Your lesson has not been saved."),
        action: t("Discard"),
        danger: true,
      }))
    )
      return;
    close();
  };
  const run = (kind: "workflow" | "skill" | "ask" | "draft") => {
    if (!review || blocked || invalid || lock.current) return;
    lock.current = true;
    const unlock = () => {
      lock.current = false;
    };
    if (kind === "ask") {
      adapt([words.askIntro, title, body].join("\n\n").replace(/(^|\s)@/g, "$1＠"));
      return;
    }
    if (kind === "draft") {
      if (!teacher || changed || current !== null || session.error) return unlock();
      draft.mutate(
        {
          name: title,
          body,
          agent_id: teacher.agent.id,
          agent_updated_at: teacher.agent.updated_at,
          conversation_id: teacher.conversationId,
          hindi: language() === "hi",
        },
        {
          onSuccess: (result) => start(result.id),
          onSettled: () => {
            unlock();
            void session.refetch();
          },
        },
      );
    } else if (kind === "skill") {
      create.mutate(
        { name: title, body, description: goal.trim() },
        { onSuccess: (s) => setSkill(s), onSettled: unlock },
      );
    } else {
      save.mutate(
        { origin, title, description: goal.trim(), definition: routine(title, body) },
        { onSuccess: (w) => setSaved(w.id), onSettled: unlock },
      );
    }
  };
  if (teacher && started)
    return <TeachingDialog agent={teacher.agent} opened={started} close={teacher.finish} />;
  return (
    <>
      <Dialog
        open={!proposal}
        width="lg"
        returnTo={returnTo}
        title={review ? words.reviewHeading : words.heading}
        about={review ? t("Check the exact instructions before saving. Nothing runs now.") : words.about}
        onOpenChange={(open) => {
          if (!open && !busy && !proposal) void leave();
        }}
        actions={
          <>
            {review && !saved && !skill && (
              <Button
                disabled={busy}
                onClick={() => {
                  draft.reset();
                  setReview(undefined);
                }}
              >
                {t("Edit steps")}
              </Button>
            )}
            {!review ? (
              <Button
                kind="primary"
                disabled={blocked || invalid}
                onClick={() => setReview({ agentUpdatedAt: teacher?.agent.updated_at })}
              >
                {t("Review lesson")}
              </Button>
            ) : (
              <Button onClick={() => void leave()} disabled={busy}>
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
            {teacher && !skill && (
              <div className="grid min-w-0 gap-2 border-t border-line pt-3">
                {changed ? (
                  <p role="alert" className="text-sm text-fg2">
                    {t("The agent changed. Choose Edit steps and review the lesson again.")}
                  </p>
                ) : session.error ? (
                  <ErrorNote error={session.error} onRetry={() => void session.refetch()} />
                ) : current ? (
                  <>
                    <p className="text-sm text-fg2">
                      {t("Finish or cancel the earlier lesson first. These steps stay here.")}
                    </p>
                    <Button
                      className="justify-self-start"
                      disabled={busy}
                      onClick={() => resume(current.id)}
                    >
                      {t("Resume teaching")}
                    </Button>
                  </>
                ) : (
                  <>
                    <p className="text-sm text-fg2 wrap-anywhere">
                      {t(
                        "Send the lesson above to {name}’s AI in a separate teaching chat. You can edit the draft before accepting. Nothing runs or changes access.",
                        { name: agentName(teacher.agent, { always: true }) },
                      )}
                    </p>
                    <Button
                      kind="primary"
                      className="justify-self-start"
                      disabled={busy || current !== null}
                      busy={draft.isPending}
                      onClick={() => run("draft")}
                    >
                      {t("Ask for a skill draft")}
                    </Button>
                    {draft.error && <ErrorNote error={draft.error} />}
                  </>
                )}
                {previous && (
                  <TeachingDialog agent={teacher.agent} opened={previous} close={() => resume(undefined)} />
                )}
              </div>
            )}
            {mayPropose && (
              <Choice
                text={
                  teacher && !skill
                    ? t(
                        "Propose these steps without AI. After acceptance, agents using all workspace skills can follow them.",
                      )
                    : !skill && words.skillNote
                      ? words.skillNote
                      : t(
                          "After acceptance, agents using all workspace skills can follow this. Tool access stays the same.",
                        )
                }
              >
                {skill ? (
                  <Button icon={BookOpen} onClick={() => show(skill.id)}>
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
            {skill && afterProposal?.(skill)}
            {maySave && words.workflowNote && (
              <Choice text={words.workflowNote}>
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
              <Choice text={words.askNote}>
                <Button icon={MessagesSquare} disabled={busy} onClick={() => run("ask")}>
                  {t("Adapt in chat")}
                </Button>
              </Choice>
            )}
          </div>
        ) : (
          <div className="grid gap-4">
            {children}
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

function Choice({ text, children }: { text: string; children: ReactNode }) {
  return (
    <div className="flex flex-wrap items-center gap-3 border-t border-line pt-3">
      <div className="min-w-48">{children}</div>
      <p className="min-w-0 flex-1 basis-56 text-sm text-fg2">{text}</p>
    </div>
  );
}
