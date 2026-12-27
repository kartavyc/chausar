import { NoAiYet } from "@/features/ai/no-ai-yet";
import { type RefObject, useEffect, useRef, useState } from "react";
import { useHas, useOp, useWorkspace } from "@/engine";
import { language, locale, t } from "@/i18n";
import { ErrorNote, Page, Waiting, prefs, useNow } from "@/kit";
import { useAgents } from "@/features/agents/use-agents";
import { Composer, type ComposerHandle } from "@/features/chat/composer";
import { useStartChat } from "@/features/chat/send";
import { UseComputer } from "@/features/computer/start";
import { ContinuePlan, usePlanStep } from "./continue-plan";
import { ContinueWork } from "./continue-work";
import { Begin } from "./begin";
import { useReplyReminders, ReplyReminders } from "./reply-reminders";
import { Briefing } from "./briefing";
import { Finished } from "./finished";
import { Desk } from "./desk";
import { headline } from "./headline";
import { Ideas, useEmptyWorkspace } from "./ideas";
import { Notices } from "./notices";
import { OpenQuestions } from "@/features/workflows/waits";
import { SkillProposals } from "@/features/agents/skills";
import { NeedsYou } from "./needs-you";
import { Next } from "./next";
import { WorkReview } from "./work-review";

import { useNeedsYou } from "./use-needs-you";
import { MovedList } from "@/features/connections/moved";
import { MyWork, useMyWork } from "@/features/work/mine";
import { Week } from "@/features/plans/week";
import { useMay } from "@/shell/role";
import { BackgroundLine, BackgroundTrouble } from "@/features/activity/background";

/** Task states that are over: nothing left for the person to do. */
const SETTLED = new Set(["done", "cancelled", "failed"]);

export default function Home() {
  const needs = useNeedsYou();
  const now = useNow();
  const reminders = useReplyReminders(now);
  // The running plan's work: the person's own open to-dos need them today; the rest is the plan's.
  const work = useOp("plans.week", {}, { topics: ["plans", "tasks"] }).data?.work ?? [];
  const mine = useMyWork();
  const yours = work.filter((x) => !x.agent_id && !x.has_person && !SETTLED.has(x.state));
  // Counted as the sections below show them, so the heading and the page tell one story.
  const next = useOp("insights.list", { states: ["open"], limit: 3 }, { topics: ["insights"] });
  const said = useOp("notices.list", { language: language() }, { topics: ["sites"] });
  const aside = (said.data?.list ?? []).filter((n) => n.kind === "enquiries").length;
  const since = useSince();
  const may = useMay("conversations.create");
  const talks = useHas("conversations.create") && may;
  const resume = usePlanStep();
  const fresh = useEmptyWorkspace() && talks && !resume;
  const box = useRef<ComposerHandle>(null);
  return (
    <Page title={t("Home")} width="wide">
      <div className="@container">
        <div className="grid items-start gap-8 pt-2 @min-[52rem]:grid-cols-[minmax(0,1fr)_16rem] @min-[59rem]:grid-cols-[minmax(0,1fr)_17rem] @min-[59rem]:gap-12">
          <div className="contents min-w-0 @min-[52rem]:block">
            <div className="min-w-0">
              <div className="mb-2 flex flex-wrap items-center gap-2">
                <p className="mr-auto text-sm font-medium text-fg2">
                  {new Intl.DateTimeFormat(locale(), {
                    weekday: "long",
                    day: "numeric",
                    month: "long",
                  }).format(now)}
                </p>
                <div className="flex flex-wrap items-center gap-2">
                  {(!fresh || !!next.data?.length) && <WorkReview />}
                  {talks && <UseComputer />}
                </div>
              </div>
              <h2 className="mb-5 min-h-10 text-[2rem] leading-tight font-semibold tracking-[-.04em] text-balance narrow:text-2xl">
                {headline(
                  needs.ready && !next.isLoading
                    ? {
                        needs: needs.count,
                        yours: yours.length + mine.length,
                        next: Math.min(next.data?.length ?? 0, 3),
                        aside: aside + reminders.length,
                      }
                    : null,
                  fresh,
                  Boolean(resume),
                ) ?? " "}
              </h2>
              {/* Keep the first actionable request beside the headline and keep the
                  composer mounted as questions arrive and finish. */}
              {needs.ready && <NeedsYou list={needs.list} />}
              <ReplyReminders items={reminders} />
              {needs.ready && resume && <ContinuePlan step={resume} />}
              {/* A slow or failed briefing must never hide the composer or its draft. */}
              {talks && (
                <div className="mb-6 [&_textarea]:min-h-20">
                  <Ask box={box} />
                  {fresh ? <Begin box={box} /> : <Ideas box={box} />}
                </div>
              )}
              {needs.error && !needs.ready && (
                <ErrorNote className="mb-8" error={needs.error} onRetry={needs.retry} />
              )}
              {!needs.ready && !needs.error ? (
                <Waiting rows={3} />
              ) : (
                <>
                  <MyWork tasks={mine} />
                  <Notices />
                  <BackgroundTrouble />
                  <OpenQuestions />
                </>
              )}
            </div>
            {needs.ready && (
              <div className="order-3 min-w-0">
                <SkillProposals className="mb-10" />
                <MovedList className="mb-10" />
                <Next />
                <Briefing since={since} yours={yours} quiet={talks} />
                <Week leave={[...yours.map((y) => y.task_id), ...mine.map((x) => x.id)]} />

                <BackgroundLine />
                <Finished earning={resume?.source} since={since} shown={work.map((x) => x.task_id)} />
              </div>
            )}
          </div>
          <div className="contents min-w-0 @min-[52rem]:block">
            {talks && !fresh && <ContinueWork earning={resume?.source} />}
            <div className="order-last min-w-0 border-t border-line pt-5 @min-[52rem]:border-t-0 @min-[52rem]:pt-0">
              <Desk />
            </div>
          </div>
        </div>
      </div>
    </Page>
  );
}

/** Writing here starts a conversation with the lead agent. */
function Ask({ box }: { box: RefObject<ComposerHandle | null> }) {
  const { team, lead } = useAgents();
  const start = useStartChat();
  return (
    <>
      <Composer
        ref={box}
        draftKey="home"
        placeholder={lead ? t("Ask {name} to do something", { name: lead.name }) : t("Ask for something")}
        team={team}
        onSend={(d) => start(d)}
      />
      <NoAiYet />
    </>
  );
}

/** When the person last left Home. Kept as it was while they are here, so nothing turns old as they look. */
function useSince(): number {
  const ws = useWorkspace().id;
  const [since] = useState(() => prefs.get().seen[ws] ?? 0);
  useEffect(() => {
    const leave = () => prefs.set((p) => ({ ...p, seen: { ...p.seen, [ws]: Date.now() } }));
    window.addEventListener("pagehide", leave);
    return () => {
      window.removeEventListener("pagehide", leave);
      leave();
    };
  }, [ws]);
  return since;
}
