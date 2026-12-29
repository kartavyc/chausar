import { SquarePen } from "lucide-react";
import { useEffect, useEffectEvent, useRef, useState } from "react";
import { useHas, useOp, useWorkspace } from "@/engine";
import { language, locale, t } from "@/i18n";
import { Button, Page, Section, prefs, useNow } from "@/kit";
import { Ask, type HomeBox } from "./ask";
import { usePrimary } from "./primary";
import { ContinuePlan, usePlanStep } from "./continue-plan";
import { ContinueWork } from "./continue-work";
import { useReplyReminders, ReplyReminders } from "./reply-reminders";
import { Briefing } from "./briefing";
import { Finished } from "./finished";
import { Desk } from "./desk";
import { Daily } from "./daily";
import { useHomeActivity } from "./recent-chats";
import { Running } from "./running";
import { Notices } from "./notices";
import { OpenQuestions } from "@/features/workflows/waits";
import { SkillProposals } from "@/features/agents/skills";
import { NeedsYou } from "./needs-you";
import { Next } from "./next";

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
  const box = useRef<HomeBox>(null);
  const { timezone, id: ws } = useWorkspace();
  const localZone = new Intl.DateTimeFormat().resolvedOptions().timeZone;
  const away =
    localZone !== new Intl.DateTimeFormat(locale(), { timeZone: timezone }).resolvedOptions().timeZone;
  const activity = useHomeActivity();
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
  const [since] = useState(() => prefs.get().seen[ws] ?? 0);
  const talks = useHas("conversations.create") && can("conversations.create");
  const resume = usePlanStep();
  const customers = useOp(
    "objects.query",
    { type: "customer", limit: 1 },
    {
      enabled: talks && activity.empty && can("objects.query"),
    },
  );
  const suggestions = next.isEnabled
    ? (next.data ?? [])
        .slice(0, 3)
        .filter((i) => i.state === "review" || !i.evidence.some((id) => updated.has(id)))
    : [];
  const named = new Set([...updated, ...suggestions.flatMap((i) => i.evidence)]);
  // This read returns figures only. Recheck while Home stays open across
  // the workspace's evening cutoff or midnight, even without record edits.
  const today = useOp(
    "briefings.home",
    { since: since || null },
    {
      enabled: can("briefings.home"),
      every: 60_000,
      topics: ["objects", "money", "inbox", "insights", "briefings", "workspaces"],
    },
  );
  useRememberVisit(ws, today.isEnabled ? today.dataUpdatedAt : 0);
  const data = today.isEnabled && !today.error ? today.data : undefined;
  const briefing = data && {
    ...data,
    commitments: data.commitments.filter((i) => !named.has(i.id)),
    appointments: data.appointments.filter((i) => !named.has(i.id)),
  };
  const scheduled = briefing
    ? briefing.commitments.length +
      briefing.appointments.length +
      briefing.invoices_due.length +
      briefing.drafts_to_issue.length
    : 0;
  const counts = {
    needs: needs.count,
    yours: yours.length + mine.length,
    next: updated.size + suggestions.length,
    aside: aside + reminders.items.length + dueMeetings.length,
  };
  const room = !resume && !scheduled && !Object.values(counts).some(Boolean);
  const fresh = talks && room && activity.empty && (!customers.isEnabled || customers.data?.total === 0);
  const recent = (
    <ContinueWork
      chats={activity.recent}
      earning={resume?.source}
      waiting={can("approvals.answer") ? needs.conversations : undefined}
    />
  );
  const busy = needs.count > 0 || !!(mine.length || reminders.items.length || dueMeetings.length);
  return (
    <Page title={t("Home")} width={fresh ? "reading" : "wide"}>
      <div className="@container">
        <div className="grid items-start gap-7 pt-4 narrow:pt-1 @min-[52rem]:grid-cols-[minmax(0,1fr)_18rem] @min-[52rem]:gap-9 @min-[59rem]:grid-cols-[minmax(0,1fr)_19rem] @min-[59rem]:gap-12">
          <div className="contents min-w-0 @min-[52rem]:block">
            <div className="min-w-0">
              <div className="mb-1 flex min-h-7 flex-wrap items-center gap-2">
                <p className="mr-auto text-sm font-medium text-fg2">
                  {new Intl.DateTimeFormat(locale(), {
                    timeZone: timezone,
                    weekday: "long",
                    day: "numeric",
                    month: "long",
                  }).format(now)}
                  {away && <span className="font-normal text-mute"> · {timezone}</span>}
                </p>
                {talks && busy && (
                  <Button size="sm" kind="ghost" icon={SquarePen} onClick={() => box.current?.focus()}>
                    {home.filled ? t("Edit draft") : t("New request")}
                  </Button>
                )}
              </div>
              <Daily
                activity={activity}
                scheduled={scheduled > 0}
                checks={[
                  ...needs.checks,
                  reminders.query,
                  meetings,
                  customers,
                  today,
                  week,
                  assigned,
                  next,
                  said,
                  home.settings,
                  home.updates,
                ]}
                counts={counts}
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
              {talks && <Ask home={home} box={box} fresh={fresh} />}
              {room && activity.recent.length > 0 && <div className="mb-7">{recent}</div>}
              {said.isEnabled && <Notices />}
            </div>
            <div className="order-3 min-w-0 empty:hidden @min-[52rem]:mt-7">
              {can("skills.list") && <SkillProposals className="mb-10" />}
              <MovedList className="mb-10" />
              <Briefing b={briefing} yours={yours} quiet={talks || !room} />
              <Next items={suggestions} />
              {week.isEnabled && <Week leave={[...yours.map((y) => y.task_id), ...mine.map((x) => x.id)]} />}
              {can("jobs.list") && <BackgroundLine />}
              {activity.finished.length > 0 && (
                <Finished
                  runs={activity.finished}
                  recent={new Set(activity.recent.map((c) => c.id))}
                  earning={resume?.source}
                  since={since}
                  shown={work.map((x) => x.task_id)}
                />
              )}
            </div>
          </div>
          <div className="contents min-w-0 @min-[52rem]:block">
            <div className="peer order-2 min-w-0 space-y-7 empty:hidden @min-[52rem]:mb-7">
              <Running {...activity.current} />
              {!room && recent}
            </div>
            <div className="order-last min-w-0 border-t border-line pt-4 @min-[52rem]:peer-empty:border-t-0 @min-[52rem]:peer-empty:pt-0">
              <Desk fresh={fresh} talks={talks} />
            </div>
          </div>
        </div>
      </div>
    </Page>
  );
}

/** An outage shouldn't mark the missed briefing as seen on the next visit. */
function useRememberVisit(ws: string, checked: number) {
  const remember = useEffectEvent(() => {
    // Don't move the cursor behind a newer visit in a second window.
    if (checked > (prefs.get().seen[ws] ?? 0)) {
      prefs.set((p) => ({ ...p, seen: { ...p.seen, [ws]: checked } }));
    }
  });
  useEffect(() => {
    const leave = () => remember();
    window.addEventListener("pagehide", leave);
    return () => {
      window.removeEventListener("pagehide", leave);
      leave();
    };
  }, []);
}
