/** What the engine's names are called on screen. */
import { CirclePause, CircleSlash } from "lucide-react";
import type {
  Effect,
  PlanSection,
  PlanUnsettled,
  PlanWarning,
  ProfileFact,
  ProfileValue,
  PlanBody,
  Shown,
  PlanCustomers,
  PlanParts,
} from "@/contracts";
import { t } from "@/i18n";
import { type StateWords, date, money } from "@/kit";

export const planWords: StateWords = {
  draft: ["quiet", "Being written"],
  ready: ["needs", "Ready to switch on"],
  active: ["working", "Running"],
  paused: ["quiet", "Paused", CirclePause],
  ended: ["quiet", "Over", CircleSlash],
};
export const wayWords: StateWords = {
  proposed: ["quiet", "To look at"],
  challenged: ["needs", "You doubt it"],
  revised: ["quiet", "Changed after what you said"],
  chosen: ["done", "You chose this"],
  put_aside: ["quiet", "Not for now", CircleSlash],
};

type Kind = ProfileFact["kind"];
export const kinds: Record<Kind, string> = {
  skill: "Can do",
  experience: "Has done",
  interest: "Likes",
  asset: "What you have",
  revenue: "Comes in now",
  income_goal: "Wants to earn",
  time: "Time",
  place: "Place",
  constraint: "Rules something out",
  network: "People you can reach",
  means: "Money and tools",
  risk: "Risk you would take",
};
/** In the order a person would tell them. */
export const kindOrder = Object.keys(kinds) as Kind[];

const every: Record<string, string> = {
  once: "{amount} once",
  hour: "{amount} an hour",
  day: "{amount} a day",
  week: "{amount} a week",
  month: "{amount} a month",
  year: "{amount} a year",
};
export function valueWords(v: ProfileValue | null | undefined): string | undefined {
  if (!v) return undefined;
  if (v.kind === "hours") return t("{n} hours a week", { n: v.a_week });
  return t(every[v.every] ?? "{amount}", { amount: money(v.money) });
}

/** Why something is only a guess, as a question the person can answer. */
export const doubts: Record<string, string> = {
  nobody_said_it: "You have not said this.",
  not_their_words: "You have not said this in those words.",
  not_in_document: "The document does not say this.",
  document_cannot_know: "A document cannot know what you want today.",
  number_not_said: "You have not given this number.",
  private: "This is private, so it was not taken from your words.",
};

export const sections: Record<PlanSection, string> = {
  title: "Name",
  problem: "The problem",
  offer: "What you offer",
  customers: "Your customers",
  reach: "How you reach them",
  why_you: "Why you",
  delivery: "How the work goes",
  pricing: "How it is paid",
  figures: "The sums",
  milestones: "Steps and their days",
  duties: "Who does what",
  risks: "What speaks against it, and what then",
  quality: "What has to be right",
  week: "Goals for a week",
  day: "Every working day",
  numbers: "Numbers to watch",
  first_task: "The first piece of work",
};
/** Names of what changed between two versions: sections, and the figures one by one. */
const changed: Record<string, string> = {
  ...sections,
  tools: "What you need for it",
  depends: "What depends on what",
  claims: "Where the facts are from",
  facts: "What it rests on about you",
  parts: "What switching on creates",
  playbook: "Playbook",
  answers: "Answers for the playbook",
  price: "What one customer pays",
  customers: "Customers",
  hours_each: "Your hours for one customer",
  hours_other: "Your other hours in a month",
  costs_each: "Costs for each customer",
  costs_monthly: "Costs every month",
  costs_start: "Costs to start",
  takes: "What it takes",
  against: "What speaks against it",
  must_be_true: "What must be true",
  first_customer: "The first customer",
  first_money: "The first money",
};
export const sectionName = (s: string) => t(changed[s] ?? s.replaceAll("_", " "));

export const effects: Record<Effect, string> = {
  read: "read what is here",
  fetch: "look things up",
  write: "write things down here",
  act: "work in the browser and on files",
  send: "send a message",
  publish: "publish something",
  spend: "spend money",
  delete: "delete something",
  admin: "change settings and powers",
};
export const list = (all: Effect[]) => all.map((e) => t(effects[e])).join(", ");

const tenths = (n: number) => String(Math.round(n) / 10);
export const hours = tenths;
export function warning(w: PlanWarning): string {
  switch (w.kind) {
    case "loses_on_each":
      return t("Every customer costs more than they pay.");
    case "loses_monthly":
      return t("A month like this leaves nothing.");
    case "half_leaves_nothing":
      return t("With half the customers, nothing is left.");
    case "too_many_hours":
      return t("This takes {needs} hours a week. You have {has}.", {
        needs: tenths(w.needs_tenths),
        has: w.has,
      });
    case "below_goal":
      return t("This is less than you want to earn.");
    case "goal_needs_more_hours":
      return t("What you want to earn would take {needs} hours a week this way. You have {has}.", {
        needs: tenths(w.needs_tenths),
        has: w.has,
      });
  }
}

export function unsettled(u: PlanUnsettled): { title: string; sub?: string; stops: boolean } {
  switch (u.kind) {
    case "section":
      return { title: t("Still empty: {section}", { section: t(sections[u.section]) }), stops: true };
    case "price":
      return {
        title: t("The price is an estimate"),
        sub: t("Settle it with your first customers, or write in your own."),
        stops: false,
      };
    case "question":
      return { title: u.question, stops: true };
    case "playbook":
      return { title: t("The playbook cannot be added yet"), sub: u.why, stops: true };
    case "connection":
      return { title: t("{name} is not connected", { name: u.title }), sub: u.why, stops: false };
    case "name_taken":
      return {
        title: t("You already have an agent called {name}", { name: u.name }),
        sub: t("Give the one in the plan another name."),
        stops: true,
      };
  }
}

/** The settings of an agent whose value is one of Chausar's own words, and those words. What somebody
 * wrote (a role, an instruction, a name) is never among them and is shown as it is. */
export const settings: Record<string, string[]> = {
  Level: [
    "Suggest: looks and recommends, changes nothing",
    "Prepare: does the work inside Chausar, asks before anything leaves it",
    "Within limits: also acts outside Chausar where a rule allows it",
    "Autonomous: asks only for spending, deleting and new permissions",
  ],
  "May use": ["Everything its permissions allow"],
  Skills: ["Every skill you have accepted", "All active skills except playbook skills", "None"],
  "Internet for its commands": ["Yes", "No"],
  "Folders on this computer": ["Its own folder"],
  "Browser profile": ["None"],
  "AI account": ["the workspace's default"],
  "Budget for each piece of work": ["No limit"],
  "Before long work": ["Shows its plan and waits for your yes", "Starts without showing a plan"],
  "Tells you about": ["Everything it does", "Only when it needs you", "Nothing"],
  "New messages": ["Join the work in progress", "Wait their turn"],
};
/** A line of the list before a yes, with Chausar's own words and days in the reader's language. */
export function inOwnWords(s: Shown): Shown {
  if (s.written || s.display) return s;
  if (s.label === "Due" && /^\d{4}-\d\d-\d\d$/.test(s.text))
    return { ...s, text: date(Date.parse(`${s.text}T12:00:00`)) };
  return settings[s.label]?.includes(s.text) ? { ...s, text: t(s.text) } : s;
}

/** A body as the engine keeps it. The contract calls its parts optional because whoever writes one may
 * leave some out; what comes back has every one of them. */
export type Body = Required<PlanBody> & { parts: Required<PlanParts>; customers: Required<PlanCustomers> };
export const bodyOf = (p: { body: PlanBody }) => p.body as Body;
