/** Words and small helpers shared by the job-search screens. */
import { CircleSlash, Clock } from "lucide-react";
import type {
  ApplicationState,
  CutoverState,
  Candidate,
  DocumentState,
  Grade,
  Flag,
  Todo,
  InterviewState,
  OpportunityState,
  RoleState,
  SourceState,
  Stage,
  Term,
  WaitingOn,
} from "@/contracts";
import { t } from "@/i18n";
import type { StateWords, Tone } from "@/kit";

/** Everything the service announces, and the outreach it starts. Its screens follow all of it. */
export const TOPICS = [
  "careers_candidates",
  "careers_flags",
  "careers_todos",
  "careers_questions",
  "careers_evidence",
  "careers_opportunities",
  "careers_applications",
  "careers_documents",
  "careers_interviews",
  "careers_pages",
  "careers_sources",
  "careers_roles",
  "careers_leads",
  "careers_imports",
  "careers_shadows",
  "careers_cutovers",
  "careers_notices",
  "careers_strangers",
  "careers_policies",
  "careers_terms",
  "outreach",
  "outreach_sequences",
  "outreach_steps",
  "consent",
];

/** Stages in the order a person goes through them, which is the order of the list. */
export const STAGES: Stage[] = [
  "picked",
  "opted_in",
  "onboarded",
  "targets_proposed",
  "targets_refine",
  "targets_approved",
  "drafting",
  "awaiting_approval",
  "sent",
  "replied",
  "interview",
  "closed",
];
export const STAGE: Record<Stage, string> = {
  picked: "Invited",
  opted_in: "Building their profile",
  onboarded: "Finding jobs",
  targets_proposed: "Choosing jobs",
  targets_refine: "Wants other jobs",
  targets_approved: "Preparing applications",
  drafting: "Preparing applications",
  awaiting_approval: "Has something to approve",
  sent: "Applied",
  replied: "An employer replied",
  interview: "Interviewing",
  closed: "Finished",
};

export const WAITING: Record<WaitingOn, string> = {
  candidate: "Waiting for them",
  us: "Waiting for us",
  third_party: "Waiting for an employer",
};

/** A deadline that has passed, for someone whose clock runs. */
export const isLate = (c: Candidate, now = Date.now()) =>
  c.clock === "running" && c.stage !== "closed" && !!c.deadline_at && c.deadline_at < now;

export const GRADE: Record<Grade, [Tone, string]> = {
  strong: ["done", "Strong fit"],
  good: ["done", "Good fit"],
  stretch: ["quiet", "A stretch"],
  no: ["quiet", "Does not fit"],
};

export const OPPORTUNITY = {
  found: ["quiet", "Found"],
  eligible: ["quiet", "Not shown yet"],
  shown: ["needs", "With them to choose"],
  accepted: ["done", "Chosen"],
  working: ["working", "Being worked on"],
  replied: ["done", "Employer replied"],
  interview: ["done", "Interview"],
  resting: ["quiet", "Resting", Clock],
  declined: ["quiet", "They said no", CircleSlash],
  unsuitable: ["quiet", "Does not fit", CircleSlash],
  won: ["done", "Offer"],
  closed: ["quiet", "Closed", CircleSlash],
} satisfies Record<OpportunityState, StateWords[string]>;

export const APPLICATION = {
  preparing: ["working", "Being prepared"],
  ready: ["needs", "Waiting for their yes"],
  approved: ["done", "Approved"],
  handed_over: ["done", "With them to send"],
  submitting: ["working", "Sending"],
  uncertain: ["needs", "Please check"],
  submitted: ["done", "Sent, confirmed"],
  reported: ["done", "They say they applied"],
  withdrawn: ["quiet", "Withdrawn", CircleSlash],
  closed: ["quiet", "Closed", CircleSlash],
} satisfies Record<ApplicationState, StateWords[string]>;

export const DOCUMENT = {
  rejected: ["trouble", "Does not pass the check"],
  ready: ["needs", "Waiting for their yes"],
  approved: ["done", "Approved"],
  replaced: ["quiet", "Replaced", CircleSlash],
} satisfies Record<DocumentState, StateWords[string]>;

export const INTERVIEW = {
  proposed: ["needs", "Times offered"],
  scheduled: ["done", "Booked"],
  confirmed: ["done", "Confirmed"],
  attended: ["done", "Went"],
  finished: ["done", "Finished"],
  missed: ["trouble", "Missed"],
  rescheduled: ["quiet", "Moved", Clock],
  cancelled: ["quiet", "Cancelled", CircleSlash],
} satisfies Record<InterviewState, StateWords[string]>;

export const SOURCE = {
  active: ["done", "Reading"],
  failing: ["trouble", "Cannot read"],
  blocked: ["needs", "Asked if we are human"],
  off: ["quiet", "Off", CircleSlash],
} satisfies Record<SourceState, StateWords[string]>;

export const ROLE = {
  open: ["done", "Open now"],
  stale: ["quiet", "Old"],
  closed: ["quiet", "Closed", CircleSlash],
} satisfies Record<RoleState, StateWords[string]>;

export const TERMS: Term[] = ["price", "interview_promise", "deadline", "guarantee", "refund", "renewal"];
export const TERM: Record<Term, string> = {
  price: "Price",
  interview_promise: "Interview promise",
  deadline: "Deadline",
  guarantee: "Guarantee",
  refund: "Refunds",
  renewal: "Renewal",
};

/** What a flag is about, in a word or two. */
export const FLAG: Record<string, string> = {
  money: "Money",
  complaint: "Complaint",
  injection: "Odd instructions in a message",
  stuck: "Late",
  ops: "Our work",
  terms: "Terms not decided",
  interview: "Interview",
  person: "Wants a person",
  data: "Their data",
  under_18: "May be under 18",
  overseas: "Abroad",
  reply_match: "Unclear reply",
  alert_test: "Test",
  paused: "Paused",
  whose_reply: "Unclear reply",
  consent: "Consent",
  left_out: "Left out of the move",
  distress: "May be in distress",
  identity: "Sent a private number",
  personal: "Something private",
  number: "Wrong number",
  unknown_sender: "Unknown number",
  enquiry: "A question",
  conflict: "Two different answers",
  wording: "Our wording",
  sending: "Sending is off",
  put_back: "Put back from a copy",
  served_by_nobody: "Looked after by nobody",
};
export const flagWord = (kind: string) => t(FLAG[kind] ?? "Needs a decision");

/** The messages the service sends by itself, by the name the engine keeps them under. */
const MESSAGE: Record<string, string> = {
  invite: "Invitation",
  opt_in_reminder: "Reminder of the invitation",
  holding: "A person will look at it",
  question: "A question for them",
  shortlist_ready: "Jobs to choose from",
  role_closed: "A job has closed",
  application_ready: "An application to approve",
  apply_yourself: "The employer wants them to apply",
  contact_declined: "An employer asked us to stop",
  interview_confirm: "An interview to confirm",
  interview_prep: "Interview preparation",
  nudge_opted_in: "Reminder: their profile",
  nudge_targets_proposed: "Reminder: jobs to choose",
  nudge_awaiting_approval: "Reminder: an application",
  nudge_interview: "Reminder: an interview",
};
export const messageWord = (kind: string) => t(MESSAGE[kind] ?? "A message");

/** To-dos only a person may do, with what happens when they say yes. */
export const OWNER_WORK = new Set([
  "release_email",
  "submit",
  "check_application",
  "calendar",
  "interview_review",
]);

/** One interrupted application has both a task and an alert. Show its actionable row once. */
export function openDecisions(flags: Flag[] = [], todos: Todo[] = []) {
  const covered = new Map<string, string>();
  for (const todo of todos) {
    if (todo.state !== "open" || todo.kind !== "check_application" || !todo.candidate_id) continue;
    const id = (todo.data as { flag_id?: string } | null)?.flag_id;
    if (id) covered.set(id, todo.candidate_id);
  }
  return flags.filter(
    (f) =>
      f.state === "open" && !(f.kind === "ops" && f.candidate_id && covered.get(f.id) === f.candidate_id),
  );
}

/** Where somebody's words came from. */
export const SOURCE_OF: Record<string, string> = {
  chat: "In a chat",
  form: "On the sign-up form",
  page: "On their page",
  call: "On a call",
  cv: "In their CV",
  owner: "You noted it",
  inferred: "Our guess",
  import: "From the old service",
  email: "In an email",
};

export const SLOT: Record<string, string> = {
  roles: "Jobs",
  keywords: "Words to look for",
  cities: "Cities",
  remote_ok: "Remote work",
  levels: "Level",
  salary_min: "Lowest pay",
  notice_days: "Notice period",
  not_this: "Not these",
  excluded_company: "Not these companies",
  freelance_only: "Freelance only",
  worldwide_remote_only: "Worldwide remote only",
  field: "Field",
};

/** First name, for sentences about someone. */
export const first = (name: string) => name.trim().split(/\s+/)[0] ?? name;

/** The steps of the move, each named for the decision taken there. */
export const CUT_STEPS = [
  "planned",
  "frozen",
  "backed_up",
  "imported",
  "verified",
  "rotated",
  "templates_checked",
  "alerts_tested",
  "terms_confirmed",
  "enabling",
  "live",
] as const satisfies readonly CutoverState[];
export const CUT: Record<string, string> = {
  planned: "Stop the old service",
  frozen: "Copy its databases",
  backed_up: "Bring in the copies",
  imported: "Check that what came in is safe",
  verified: "Change keys, links and where messages arrive",
  rotated: "Check the message templates",
  templates_checked: "Test that questions reach you",
  alerts_tested: "Confirm the terms",
  terms_confirmed: "Check the old service is still stopped",
  enabling: "Turn people on",
  live: "Archive the old service",
  rolling_back: "Load the files into the old service",
  rolled_back: "Gone back to the old service",
  finished: "Moved over",
};

/** How a person is reached, as the consent records name it. */
export const CHANNEL: Record<string, string> = {
  email: "Email",
  whatsapp: "WhatsApp",
  sms: "SMS",
  telegram: "Telegram",
  phone: "Phone",
};

/** What a person agreed to be contacted about. */
export const PURPOSE: Record<string, string> = {
  service: "Messages about their job search",
  invite: "An invitation to join",
};
