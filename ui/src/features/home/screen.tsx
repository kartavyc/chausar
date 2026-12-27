import { NoAiYet } from "@/features/ai/no-ai-yet";
import { type RefObject, useEffect, useRef, useState } from "react";
import { useHas, useOp, useWorkspace } from "@/engine";
import { language, locale, t } from "@/i18n";
import { Page, prefs, useNow } from "@/kit";
import { agentName } from "@/features/agents/names";
import { PrimaryButton, type Primary, usePrimary } from "./primary";
import { AttachedUpdate, Updates } from "./updates";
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
import { Daily } from "./daily";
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
import { useCan } from "@/shell/role";
import { BackgroundLine, BackgroundTrouble } from "@/features/activity/background";

/** Task states that are over: nothing left for the person to do. */
const SETTLED = new Set(["done", "cancelled", "failed"]);

export default function Home() {
  const needs = useNeedsYou();
  const home = usePrimary();
  const updated = new Set(home.items.map((u) => u.source_id));
  const now = useNow();
  const can = useCan();
  const reminders = useReplyReminders(now);
  // Counted as the sections below show them, so the heading and the page tell one story.
  const week = useOp("plans.week", {}, { enabled: can("plans.week"), topics: ["plans", "tasks"] });
  const work = week.isEnabled ? (week.data?.work ?? []) : [];
  const people = useHas("tasks.people");
  const assigned = useOp(
    "tasks.board",
    { focus: "mine" },
    { enabled: people && can("tasks.board"), topics: ["devices", "runs"] },
  );
  const personal = useMyWork();
  const mine = assigned.isEnabled ? personal : [];
  const yours = work.filter((x) => !x.agent_id && !x.has_person && !SETTLED.has(x.state));
  const next = useOp(
    "insights.list",
    { states: ["open"], limit: 3 },
    { enabled: can("insights.list"), topics: ["insights"] },
  );
  const said = useOp(
    "notices.list",
    { language: language() },
    { enabled: can("notices.list"), topics: ["sites"] },
  );
  const aside = said.isEnabled ? (said.data?.list ?? []).filter((n) => n.kind === "enquiries").length : 0;
  const since = useSince();
  const talks = useHas("conversations.create") && can("conversations.create");
  const resume = usePlanStep();
  const fresh = useEmptyWorkspace() && talks && !resume;
  // Bring recent conversations into the main column on a quiet day only.
  // Active requests, the earning plan and the person's own tasks stay first.
  const recent =
    talks && !fresh && can("conversations.list") && can("conversations.get") && can("messages.list");
  const room =
    !resume &&
    !updated.size &&
    !needs.count &&
    !mine.length &&
    !yours.length &&
    !next.data?.length &&
    !aside &&
    !reminders.items.length;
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
              <Daily
                checks={[
                  ...needs.checks,
                  reminders.query,
                  week,
                  assigned,
                  next,
                  said,
                  home.settings,
                  home.updates,
                ]}
                counts={{
                  needs: needs.count,
                  yours: yours.length + mine.length,
                  next:
                    updated.size +
                    (next.isEnabled
                      ? (next.data ?? []).slice(0, 3).filter((i) => !i.evidence.some((id) => updated.has(id)))
                          .length
                      : 0),
                  aside: aside + reminders.items.length,
                }}
                fresh={fresh}
                continuing={Boolean(resume)}
              />
              {/* A slow check must not hide an already known request. */}
              <NeedsYou list={needs.list} />
              <ReplyReminders items={reminders.items} />
              {resume && <ContinuePlan step={resume} />}
              {/* A slow or failed briefing must never hide the composer or its draft. */}
              {talks && (
                <div className="mb-6 [&_textarea]:min-h-20">
                  <Updates home={home} box={box} />
                  <Ask box={box} home={home} />
                  {fresh ? <Begin box={box} /> : <Ideas box={box} />}
                </div>
              )}
              {recent && room && <ContinueWork />}
              <MyWork tasks={mine} />
              {said.isEnabled && <Notices />}
              {can("jobs.list") && <BackgroundTrouble />}
              {can("workflows.questions") && <OpenQuestions />}
            </div>
            <div className="order-3 min-w-0">
              {can("skills.list") && <SkillProposals className="mb-10" />}
              <MovedList className="mb-10" />
              {next.isEnabled && <Next updated={updated} />}
              <Briefing updated={updated} since={since} yours={yours} quiet={talks} />
              {week.isEnabled && <Week leave={[...yours.map((y) => y.task_id), ...mine.map((x) => x.id)]} />}
              {can("jobs.list") && <BackgroundLine />}
              {can("runs.list") && (
                <Finished earning={resume?.source} since={since} shown={work.map((x) => x.task_id)} />
              )}
            </div>
          </div>
          <div className="contents min-w-0 @min-[52rem]:block">
            {recent && !room && <ContinueWork earning={resume?.source} />}
            <div className="order-last min-w-0 border-t border-line pt-5 @min-[52rem]:border-t-0 @min-[52rem]:pt-0">
              <Desk />
            </div>
          </div>
        </div>
      </div>
    </Page>
  );
}

/** The Home default is for new drafts. A restored draft keeps its agent. */
function Ask({ box, home }: { box: RefObject<ComposerHandle | null>; home: Primary }) {
  const { active, target, choice } = home;
  const start = useStartChat();
  return (
    <>
      <Composer
        ref={box}
        draftKey="home"
        placeholder={
          target ? t("Ask {name} to do something", { name: agentName(target) }) : t("Ask for something")
        }
        team={active}
        recipients={target ? [target] : []}
        recent={<PrimaryButton home={home} />}
        homeSource={<AttachedUpdate home={home} />}
        onSend={async (d) => start(...(await home.prepare(d)))}
      />
      {choice && !target && (
        <p role="status" className="mt-1 text-sm text-fg2">
          {home.filled
            ? t("This draft’s agent is unavailable. Set it aside to start a new chat.")
            : t("Choose an active primary agent to start a chat.")}
        </p>
      )}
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
