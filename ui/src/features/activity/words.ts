import type { Agent, Event, Run } from "@/contracts";
import { t } from "@/i18n";
import { said } from "@/i18n/said";
import { agentName, cleanText } from "@/features/agents/names";
import { clock, date } from "@/kit/format";

const things: Record<string, string> = {
  workspaces: "Workspace",
  approvals: "Approval request",
  policies: "Standing permission",
  receipts: "Outside action",
  settings: "Settings",
  agents: "Agent",
  conversations: "Conversation",
  messages: "Message",
  runs: "Agent run",
  tasks: "Task",
  objects: "Record",
  workflows: "Workflow",
  workflow_runs: "Workflow",
  routines: "Routine",
  files: "File",
  connections: "Connection",
  providers: "AI connection",
  calendar: "Calendar",
  skills: "Skill",
  briefing_sends: "Daily briefing",
  invoices: "Invoice",
  payments: "Payment",
  posts: "Post",
  devices: "Device",
  inbox: "Inbox",
  insights: "Suggestion",
};
const verbs: Record<string, string> = {
  created: "Created",
  updated: "Updated",
  deleted: "Removed",
  archived: "Archived",
  restored: "Restored",
  linked: "Linked",
  received: "Received",
  sent: "Sent",
  cleared: "Cleared",
  synced: "Synced",
  refreshed: "Updated",
  interrupted: "Interrupted",
  reviewed: "Reviewed",
  plan: "Plan updated",
  question: "Question asked",
  waiting: "Waiting",
  overdue: "Overdue",
  set_aside: "Task set aside",
  restored_to_board: "Back on the task list",
  assigned_person: "Assigned",
  unassigned_person: "Unassigned",
  booked: "Appointment booked",
  booking_checked: "Booking checked",
  attendance_changed: "Attendance updated",
};
const states: Record<string, string> = {
  done: "Done",
  completed: "Done",
  stopped: "Stopped",
  working: "Working",
  waiting: "Waiting",
  queued: "In line",
  checking: "Checking the result",
  over_budget: "Reached its limit",
  failed: "Did not work",
  blocked: "Blocked",
  stuck: "Blocked",
  cancelled: "Cancelled",
  paused: "Paused",
  todo: "To do",
  pending: "Pending",
  declined: "Declined",
  approved: "Approved",
  expired: "Expired",
  withdrawn: "Withdrawn",
  uncertain: "Outcome unknown",
  sending: "Sending",
  sent: "Sent",
  confirmed: "Confirmed",
  not_done: "Not done",
  archived: "Archived",
  active: "Active",
  open: "Open now",
  draft: "Draft",
  ready: "Ready",
  published: "Published",
};

// Only translate keys we know. A new event must never print an operation name or a raw state.
function word(table: Record<string, string>, key: unknown) {
  return typeof key === "string" && Object.hasOwn(table, key) ? t(table[key]!) : undefined;
}

const machinery = new Set(["jobs", "usage", "skill_versions"]);
export function worthShowing(e: Event): boolean {
  if (machinery.has(e.topic)) return false;
  const system = e.actor === "system" || e.actor.startsWith("system:");
  if (e.topic === "briefing_sends" && (e.data as Data | null)?.to === "nothing") return false;
  if (system && e.topic === "skills") return false;
  return true;
}

type Data = {
  to?: unknown;
  state?: unknown;
  name?: unknown;
  title?: unknown;
  summary?: unknown;
  start_at?: unknown;
  conversation_id?: unknown;
};
export function detail(e: Event) {
  const data = (e.data ?? {}) as Data;
  const name = [data.name, data.title, data.summary].find(
    (v): v is string => typeof v === "string" && !!cleanText(v),
  );
  if (name) {
    if (e.topic === "agents") return agentName({ name });
    return cleanText(e.topic === "approvals" || e.topic === "receipts" ? said(name) : name);
  }
  const at = data.start_at;
  if (e.topic === "calendar" && typeof at === "number" && Number.isFinite(new Date(at).getTime())) {
    return date(at) + " · " + clock(at);
  }
}

// Unrecognised internal updates without a subject share one dated disclosure.
export function recordKey(e: Event) {
  const data = (e.data ?? {}) as Data;
  const state = data.to ?? data.state;
  const known =
    e.kind === "state"
      ? typeof state === "string" && Object.hasOwn(states, state)
      : Object.hasOwn(verbs, e.kind);
  if (!Object.hasOwn(things, e.topic) && !known && !detail(e)) return "other";
  return JSON.stringify([e.topic, conversationOf(e) || e.entity_id || e.seq]);
}

export function sentence(e: Event) {
  const data = (e.data ?? {}) as Data;
  const thing = word(things, e.topic);
  const action = e.kind === "state" ? word(states, data.to ?? data.state) : word(verbs, e.kind);
  if (
    e.topic === "calendar" &&
    action &&
    ["booked", "booking_checked", "attendance_changed"].includes(e.kind)
  )
    return action;
  if (e.topic === "approvals" && e.kind === "created") return t("Approval requested");
  if (e.topic === "tasks" && e.kind === "created") return t("Task added");
  if (e.topic === "tasks" && e.kind === "state" && data.to === "done") return t("Task marked done");
  if (e.topic === "runs" && e.kind === "state" && data.to === "done") return t("Agent finished work");
  if (e.topic === "messages" && e.kind === "created") return t("New message");
  if (!thing) return action ?? t("Other updates");
  return [thing, action ?? t("Updated")].join(" · ");
}

export function conversationOf(e: Event) {
  if (e.topic === "conversations") return e.entity_id;
  const id = (e.data as Data | null)?.conversation_id;
  return e.topic === "messages" && typeof id === "string" ? id : undefined;
}

export function by(
  actor: string,
  owner: boolean,
  agents: ReadonlyMap<string, Agent>,
  people: ReadonlyMap<string, string>,
) {
  const [kind, id] = actor.split(":");
  if (kind === "owner") return owner ? t("You") : t("Workspace owner");
  if (kind === "person") return people.get(id ?? "") || t("Someone on another device");
  if (kind === "agent") return agentName(agents.get(id ?? ""), { always: true });
  if (kind === "workflow") return t("A workflow");
  return "Chausar";
}

/** Opening the run only shows its details. Its current attempt and limits are checked there. */
export function runStep(run: Run, resume: boolean) {
  if (run.state === "done") return t("Review result");
  if (run.error?.code === "uncertain") return t("Check what happened");
  if (run.state === "over_budget") return t("Review the limit");
  if (run.state === "waiting") {
    if (run.waiting?.some((w) => w.kind === "owner")) return t("View question");
    if (run.waiting?.some((w) => w.kind === "approval")) return t("Waiting for approval");
    if (run.waiting?.some((w) => w.until != null)) return t("View progress");
    return t("See what’s missing");
  }
  if (run.state === "failed" || run.state === "blocked")
    return resume ? t("Review before resuming") : t("Check the problem");
  return t("View progress");
}
