import { SquarePen } from "lucide-react";
import { useEffect, useEffectEvent, useRef, useState } from "react";
import { useHas, useOp, useWorkspace } from "@/engine";
import { language, locale, t } from "@/i18n";
import { Button, Page, Section, cx, prefs, useNow } from "@/kit";
import { Ask, type HomeBox } from "./ask";
import { usePrimary } from "./primary";
import { ContinuePlan, usePlanStep } from "./continue-plan";
import { ContinueWork } from "./continue-work";
import { useReplyReminders } from "./reply-reminders";
import { Briefing } from "./briefing";
import { Finished } from "./finished";
import { Desk } from "./desk";
import { Daily } from "./daily";
import { useHomeActivity } from "./recent-chats";
import { Running } from "./running";
import { homeNotices } from "./notices";
import { Goal } from "./goal";
import { Updates } from "./updates";
import { NeedsYou } from "./needs-you";
import { suggestionsFor } from "./priority";

import { boardPage, boardTopics, remainingAssignments } from "./attention-tasks";
import { useNeedsYou } from "./use-needs-you";
import { MyWork } from "@/features/work/mine";
import { Week } from "@/features/plans/week";
import { useCan } from "@/shell/role";
import { BackgroundLine } from "@/features/activity/background";
import { MeetingReminderRows, useCalendarReminders } from "@/features/calendar/reminders";
import { Link } from "@/shell/router";

/** Task states that are over: nothing left for the person to do. */
const SETTLED = new Set(["done", "cancelled", "failed"]);

export default function Home() {
  const box = useRef<HomeBox>(null);
  const { timezone, id: ws, state } = useWorkspace();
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
  const dueMeetings =
    meetings.isEnabled && meetings.isSuccess ? (meetings.data?.reminders ?? []).filter((row) => row.due) : [];
  // Counted as the sections below show them, so the heading and the page tell one story.
  const week = useOp("plans.week", {}, { enabled: can("plans.week"), topics: ["plans", "tasks"] });
  const work = week.isEnabled ? (week.data?.work ?? []) : [];
  const people = useHas("tasks.people");
  const assigned = useOp(
    "tasks.board",
    { focus: "mine" },
    { enabled: state === "active" && people && can("tasks.board"), topics: boardTopics },
  );
  const assignments = boardPage(assigned);
  const mine = remainingAssignments(ws, needs.taskIds, assignments?.tasks);
  const shown = new Set([...needs.taskIds, ...mine.map((task) => task.id)]);
  const yours = work.filter(
    (x) => !shown.has(x.task_id) && !x.agent_id && !x.has_person && !SETTLED.has(x.state),
  );
  const next = useOp(
    "insights.list",
    { states: ["open", "review"], limit: 3 },
    { enabled: can("insights.list"), topics: ["insights"] },
  );
  const said = useOp(
    "notices.list",
    { language: language() },
    {
      enabled: can("notices.list"),
      topics: ["sites", "providers", "routines", "workflow_runs"],
      every: 30_000,
    },
  );
  const notices =
    said.isEnabled && said.isSuccess && said.data.workspace_id === ws ? homeNotices(said.data.list) : [];
  const month = useOp(
    "money.goal",
    {},
    { enabled: can("money.goal"), every: 60_000, topics: ["objects", "money", "workspaces"] },
  );
  const goal = month.isEnabled && month.isSuccess ? month.data : undefined;
  const hasGoal = !!(goal?.goal_minor || goal?.paid.minor || goal?.owed.minor);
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
  const suggestions = next.isEnabled ? suggestionsFor(next.data ?? [], needs.list, updated) : [];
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
    moreTasks: needs.moreTasks || needs.moreOverdue || !!assignments?.more,
    yours: yours.length + mine.length,
    next: home.items.length + suggestions.length,
    aside: notices.length + reminders.items.length + dueMeetings.length,
  };
  const busy = Object.values(counts).some(Boolean);
  const hasBriefing = !!(
    scheduled ||
    data?.since?.messages ||
    data?.happened.length ||
    [data?.received, data?.outstanding, data?.since?.received].some((figures) =>
      Object.values(figures ?? {}).some((f) => f.minor !== 0),
    )
  );
  const side = !!(
    hasBriefing ||
    hasGoal ||
    mine.length ||
    assignments?.more ||
    yours.length ||
    activity.current.working.length ||
    activity.current.pending.length
  );
  const fresh =
    talks &&
    !busy &&
    !side &&
    !resume &&
    !(week.isEnabled && week.data) &&
    activity.empty &&
    (!customers.isEnabled || customers.data?.total === 0);
  const desktop = window.__CHAUSAR__?.platform === "desktop";
  return (
    <Page title={desktop ? t("Today") : t("Home")} width={side ? "wide" : "reading"}>
      <div className="@container">
        <div
          className={cx(
            "grid grid-cols-1 items-start gap-y-6",
            fresh ? "pt-[clamp(1rem,14dvh,9rem)] narrow:pt-[6dvh]" : "pt-3 narrow:pt-0",
            side &&
              "@min-[50rem]:grid-cols-[minmax(0,1fr)_17rem] @min-[50rem]:gap-x-9 @min-[59rem]:grid-cols-[minmax(0,1fr)_18rem] @min-[59rem]:gap-x-12",
          )}
        >
          <div className="min-w-0">
            <div className="mb-1 flex min-h-7 flex-wrap items-center gap-2">
              <p className="mr-auto min-w-0 text-sm font-medium wrap-anywhere text-fg2">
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
              scheduled={hasBriefing || hasGoal}
              checks={[
                ...needs.checks,
                reminders.query,
                meetings,
                customers,
                today,
                month,
                week,
                assigned,
                next,
                said,
                home.settings,
                home.updates,
              ]}
              counts={counts}
              fresh={fresh}
              continuing={!!resume || !!activity.recent.length}
            />
            {/* An alert that is due stays visible even while another request is being reviewed. */}
            {dueMeetings.length > 0 && (
              <Section
                className="mb-4! [&>header]:flex-wrap [&>header]:gap-y-1"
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
            <NeedsYou needs={needs} suggestions={suggestions} notices={notices} reminders={reminders.items} />
            {talks && <Updates home={home} box={box} />}
            {resume ? (
              <ContinuePlan step={resume} />
            ) : (
              <ContinueWork
                chats={activity.recent}
                waiting={can("approvals.answer") ? needs.conversations : undefined}
              />
            )}
            {talks && <Ask home={home} box={box} fresh={fresh} />}
            <div className={fresh ? "mt-10" : "mt-4"}>
              <Desk fresh={fresh} talks={talks} goal={hasGoal ? undefined : goal} />
            </div>
          </div>
          <div className="min-w-0 space-y-6 empty:hidden @min-[50rem]:row-span-2 @min-[50rem]:pt-1 [&>section]:mb-0">
            <Running {...activity.current} />
            <MyWork tasks={mine} />
            {!mine.length && assignments?.more && (
              <Link className="text-sm text-link hover:underline" to="/work?focus=mine">
                {t("See my tasks")}
              </Link>
            )}
            <Briefing b={briefing} yours={yours} />
            {hasGoal && <Goal goal={goal} />}
          </div>
          <div className="min-w-0 empty:hidden">
            {week.isEnabled && <Week leave={[...yours.map((y) => y.task_id), ...shown]} />}
            {can("jobs.list") && <BackgroundLine />}
            {activity.finished.length > 0 && (
              <Finished
                runs={activity.finished}
                recent={new Set(resume ? [] : activity.recent.map((c) => c.id))}
                earning={resume?.source}
                since={since}
                shown={work.map((x) => x.task_id)}
              />
            )}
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
