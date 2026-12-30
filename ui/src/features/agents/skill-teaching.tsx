import { lazy, Suspense, type RefObject, useRef, useState } from "react";
import type { Agent } from "@/contracts";
import { useAction, useHasAll, useOp, useWorkspace } from "@/engine";
import { t } from "@/i18n";
import { Button, Dialog, ErrorNote, Waiting, confirm } from "@/kit";
import { useOwner } from "@/shell/role";
import { agentName } from "./names";
import { SkillWindow } from "./skills";

export const teachingOps = [
  "skills.teaching_session",
  "skills.start_teaching",
  "skills.cancel_teaching",
  "skills.get",
  "skills.accept",
  "skills.reject",
  "conversations.get",
  "messages.list",
  "messages.send",
] as const;

const Chat = lazy(() =>
  import("@/features/chat/conversation").then(({ ConversationView }) => ({ default: ConversationView })),
);

export function SkillTeaching({ agent }: { agent: Agent }) {
  const owner = useOwner();
  const workspace = useWorkspace();
  const available = useHasAll(teachingOps);
  if (owner !== true || !available || workspace.id !== agent.workspace_id) return null;
  return <TeachingSession key={`${workspace.id}/${agent.id}`} agent={agent} />;
}

function TeachingSession({ agent }: { agent: Agent }) {
  const [opened, open] = useState<string | null>(null);
  const session = useOp("skills.teaching_session", { id: agent.id }, { topics: ["conversations", "skills"] });
  const start = useAction("skills.start_teaching", {
    quiet: true,
    onSuccess: (lesson) => {
      open(lesson.id);
      void session.refetch();
    },
  });
  const current = session.data;
  const title = t("Teach {name} a skill", { name: agentName(agent, { always: true }) });
  return (
    <div className="mb-3 space-y-2">
      {current ? (
        <Button size="sm" onClick={() => open(current.id)}>
          {t("Resume teaching")}
        </Button>
      ) : agent.state === "active" && !agent.hidden ? (
        <Button
          size="sm"
          disabled={session.data === undefined || !!session.error}
          busy={start.isPending}
          onClick={() => start.mutate({ agent_id: agent.id, title })}
        >
          {t("Learn a skill")}
        </Button>
      ) : null}
      {session.error && <ErrorNote error={session.error} onRetry={() => void session.refetch()} />}
      {start.error && <ErrorNote error={start.error} />}
      {opened && <TeachingDialog agent={agent} opened={opened} close={() => open(null)} />}
    </div>
  );
}

export function TeachingDialog({
  agent,
  opened,
  close,
  returnTo,
}: {
  agent: Agent;
  opened: string;
  returnTo?: RefObject<HTMLElement | null>;
  close: () => void;
}) {
  const trigger = useRef<HTMLButtonElement>(null);
  const [proposal, review] = useState<string | null>(null);
  const session = useOp("skills.teaching_session", { id: agent.id }, { topics: ["conversations", "skills"] });
  const cancel = useAction("skills.cancel_teaching", {
    quiet: true,
    onSuccess: () => {
      close();
      void session.refetch();
    },
  });
  const ask = useAction("messages.send", { quiet: true });
  const chat = useOp(
    "conversations.get",
    { id: opened },
    {
      topics: ["conversations", "messages", "runs"],
    },
  );
  const current = session.data;
  const lesson =
    chat.data?.id === opened &&
    chat.data.workspace_id === agent.workspace_id &&
    chat.data.kind === "work" &&
    chat.data.origin === `skill-teaching:${agent.id}`
      ? chat.data
      : undefined;
  const closed =
    lesson?.state === "archived" || (!!chat.data && !lesson) || (!!current && current.id !== opened);
  const ready = !!lesson && !closed && current?.id === opened && !chat.error && !session.error;
  const pending = ready ? current.proposal_id : null;
  const working = lesson?.active.some((r) => ["working", "queued", "checking"].includes(r.state));
  const title = t("Teach {name} a skill", { name: agentName(agent, { always: true }) });

  async function cancelLesson(id: string) {
    const yes = await confirm({
      title: t("Cancel this teaching session?"),
      about: t("This stops the lesson and turns down any proposal still waiting for review."),
      action: t("Cancel lesson"),
    });
    if (yes) cancel.mutate({ id });
  }

  return (
    <>
      <Dialog
        open
        returnTo={returnTo}
        title={title}
        about={t("Describe the steps and checks in chat. Keep private details out of this workspace chat.")}
        width="lg"
        onOpenChange={(visible) => {
          if (!visible && !cancel.isPending) close();
        }}
        actions={
          <>
            {pending && (
              <Button
                ref={trigger}
                kind="primary"
                disabled={cancel.isPending}
                onClick={() => review(pending)}
              >
                {t("Review skill proposal")}
              </Button>
            )}
            {!pending && ready && (
              <Button
                kind="primary"
                busy={ask.isPending}
                disabled={cancel.isPending || !lesson.preview || !!lesson.active.length}
                onClick={() =>
                  ask.mutate({
                    conversation_id: lesson.id,
                    expected_agents: [agent.id],
                    text: t(
                      "Propose a new skill from the steps and checks we discussed. Ask me first if anything essential is missing.",
                    ),
                  })
                }
              >
                {t("Ask for a proposal")}
              </Button>
            )}
            {!closed && (
              <Button busy={cancel.isPending} onClick={() => void cancelLesson(opened)}>
                {t("Cancel lesson")}
              </Button>
            )}
            <Button kind="ghost" disabled={cancel.isPending} onClick={close}>
              {t(closed ? "Done" : "Continue later")}
            </Button>
          </>
        }
      >
        {session.error && <ErrorNote error={session.error} onRetry={() => void session.refetch()} />}
        {ready && (
          <p role="status" className="mb-2 text-sm text-fg2 wrap-anywhere">
            {pending
              ? t("Your draft is ready. You can edit it before accepting. Access stays the same.")
              : working
                ? t("Preparing your skill draft. You can continue later.")
                : t("No draft yet. Answer any questions here or ask for a proposal.")}
          </p>
        )}
        {ask.error && <ErrorNote error={ask.error} />}
        {cancel.error && <ErrorNote error={cancel.error} />}
        {chat.error ? (
          <ErrorNote error={chat.error} onRetry={() => void chat.refetch()} />
        ) : closed ? (
          <p role="status">{t("This teaching session has ended.")}</p>
        ) : ready ? (
          <div className="h-[min(55dvh,32rem)] min-h-0">
            <Suspense fallback={<Waiting />}>
              <Chat conversation={lesson} beside />
            </Suspense>
          </div>
        ) : (
          <Waiting />
        )}
      </Dialog>
      <SkillWindow returnTo={trigger} id={proposal} teachingChat={opened} onClose={() => review(null)} />
    </>
  );
}
