import { useEffect, useState } from "react";
import { useHas, useOp, useWorkspace } from "@/engine";
import { language, locale, t } from "@/i18n";
import { Page, Section, prefs, useNow } from "@/kit";
import { Ask } from "./ask";
import { usePrimary } from "./primary";
import { UseComputer } from "@/features/computer/start";
import { ContinuePlan, usePlanStep } from "./continue-plan";
import { ContinueWork } from "./continue-work";
import { useReplyReminders, ReplyReminders } from "./reply-reminders";
import { Briefing } from "./briefing";
import { Finished } from "./finished";
import { Desk } from "./desk";
import { Daily } from "./daily";
import { useEmptyWorkspace } from "./ideas";
import { Notices } from "./notices";
import { OpenQuestions } from "@/features/workflows/waits";
import { SkillProposals } from "@/features/agents/skills";
import { NeedsYou } from "./needs-you";
import { Next } from "./next";
import { WorkReview } from "./work-review";
import { FollowUps } from "./follow-ups";

import { useNeedsYou } from "./use-needs-you";
import { MovedList } from "@/features/connections/moved";
import { MyWork, useMyWork } from "@/features/work/mine";
import { Week } from "@/features/plans/week";
import { useCan } from "@/shell/role";
import { BackgroundLine, BackgroundTrouble } from "@/features/activity/background";
import { MeetingReminderRows, useCalendarReminders } from "@/features/calendar/reminders";
import { Link } from "@/shell/router";

/** Task states that are over: nothing left for the person to do. */
const SETTLED = new Set(["done", "cancelled", "failed"]);

export default function Home() {
  const needs = useNeedsYou();
  const home = usePrimary();
  const updated = new Set(home.items.map((u) => u.source_id));
  const now = useNow();
  const can = useCan();
  const reminders = useReplyReminders(now);
  const meetings = useCalendarReminders();
  const dueMeetings = meetings.isEnabled ? (meetings.data?.reminders ?? []).filter((row) => row.due) : [];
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
    { states: ["open", "review"], limit: 3 },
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
  const room =
    !resume &&
    !updated.size &&
    !needs.count &&
    !mine.length &&
    !yours.length &&
    !next.data?.length &&
    !aside &&
    !reminders.items.length &&
    !dueMeetings.length;
  const fresh = useEmptyWorkspace() && talks && room;
  // Bring recent conversations into the main column on a quiet day only.
  // Active requests, the earning plan and the person's own tasks stay first.
  const recent =
    talks && !fresh && can("conversations.list") && can("conversations.get") && can("messages.list");
  return (
    <Page title={t("Home")} width={fresh ? "reading" : "wide"}>
      <div className="@container">
        <div className="grid items-start gap-6 pt-2 @min-[52rem]:grid-cols-[minmax(0,1fr)_16rem] @min-[52rem]:gap-8 @min-[59rem]:grid-cols-[minmax(0,1fr)_17rem] @min-[59rem]:gap-12">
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
                  <FollowUps />
                  <WorkReview fresh={fresh} />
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
                      ? (next.data ?? [])
                          .slice(0, 3)
                          .filter((i) => i.state === "review" || !i.evidence.some((id) => updated.has(id)))
                          .length
                      : 0),
                  aside: aside + reminders.items.length + dueMeetings.length,
                }}
                fresh={fresh}
                continuing={Boolean(resume)}
              />
              {/* A slow check must not hide an already known request. */}
              <NeedsYou list={needs.list} />
              {can("workflows.questions") && <OpenQuestions />}
              {can("jobs.list") && <BackgroundTrouble />}
              <ReplyReminders items={reminders.items} />
              {dueMeetings.length > 0 && (
                <Section
                  title={t("Meeting reminders due")}
                  aside={
                    <Link to="/calendar?reminders=1" className="text-accent-text hover:underline">
                      {t("Private meeting reminders")}
                    </Link>
                  }
                >
                  <MeetingReminderRows reminders={dueMeetings} />
                </Section>
              )}
              {resume && <ContinuePlan step={resume} />}
              <MyWork tasks={mine} />
              {talks && <Ask home={home} fresh={fresh} />}
              {recent && room && <ContinueWork />}
              {said.isEnabled && <Notices />}
            </div>
            <div className="order-3 min-w-0 empty:hidden">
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
