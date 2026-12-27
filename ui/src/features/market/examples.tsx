import { CreativeLaunch } from "./creative-starts";
import {
  ArrowRight,
  CircleCheck,
  ReceiptText,
  ClipboardCheck,
  NotebookPen,
  Headset,
  Send,
  ChartNoAxesCombined,
  type LucideIcon,
  ArrowUpRight,
  ChartColumn,
  ChartPie,
  Clapperboard,
  FileText,
  Inbox,
  ListChecks,
  Network,
  ScrollText,
  Workflow,
} from "lucide-react";
import { AppMark } from "@/features/connections/app-mark";
import { t } from "@/i18n";
import { Avatar, cx } from "@/kit";
import { openPanel } from "@/shell/panel";
import { ours } from "./catalog-hi";
import { packageRef } from "./index";
import { type Listing, kindName } from "./words";

// Editorial examples for the shipped packages only. A package imported under the same
// name may do something very different. Never attach our examples or badges to it.
export function prompt(x: Listing) {
  if (x.identity.kind !== "built_in") return;
  switch (x.kind + "/" + x.id) {
    case "agent/bookkeeper":
      return t("Who owes us money, and how late is each payment?");
    case "skill/bug-triage":
      return t("Saving a second tab loses the first draft. Write a reproducible report.");
    case "skill/change-review":
      return t("We changed the default sort order. What could break in pagination?");
    case "skill/release-notes":
      return t("We shipped CSV export. Android support is pending. Draft release notes.");
    case "skill/interface-critique":
      return t("Review a checkout with three equally prominent final buttons.");
    case "skill/accessibility-review":
      return t("Plan keyboard and screen-reader checks for a date picker inside a dialog.");
    case "skill/image-descriptions":
      return t("A chart shows bookings rising from 12 to 18. Write alt text for a monthly report.");
    case "skill/daily-brief":
      return t("A client review is tomorrow and design approval is pending. Plan today.");
    case "skill/project-plan":
      return t("Plan a product photo shoot that depends on samples and client approval.");
    case "skill/internal-update":
      return t("The pilot slipped. Finance needs a revised estimate. Draft a team note.");
    case "skill/data-audit":
      return t("Two rows share an order ID. How can I tell if this is a duplicate?");
    case "skill/metric-definition":
      return t("Define repeat bookings when customers sometimes cancel and rebook.");
    case "skill/report-review":
      return t("A report claims sales grew but compares a week with a month. Review it.");
    case "skill/evidence-brief":
      return t("Our survey claims faster onboarding. Check what the responses actually support.");
    case "skill/competitor-comparison":
      return t("Compare two support plans for a small retailer.");
    case "skill/decision-check":
      return t("Should we rent a studio or use a shared space?");
    case "skill/account-brief":
      return t("The manager wants a demo but finance signs off. Prepare a buyer brief.");
    case "skill/call-review":
      return t("The buyer questioned delivery time. What should I follow up on?");
    case "skill/outreach-draft":
      return t("Draft an introduction to a shop that needs product photos.");
    case "skill/recurring-costs":
      return t("Which charges renew before the next billing cycle?");
    case "skill/spend-audit":
      return t("Two courier charges look identical. What should I verify?");
    case "skill/payment-match":
      return t("The bank transfer has no invoice number. How should I match it?");
    case "agent/front-desk":
      return t("Which new enquiries still need a reply? Draft the first one.");
    case "agent/project-coordinator":
      return t("Turn my meeting notes into tasks with owners and dates.");
    case "agent/sales-follow-up":
      return t("Which open offers need a follow-up this week?");
    case "agent/weekly-reporter":
      return t("Summarise this week’s sales and unpaid invoices.");
    case "skill/role-fit":
      return t(
        "The role needs Excel and SQL. I built weekly Excel reports. What should I clarify before applying?",
      );
    case "skill/resume-evidence":
      return t(
        "I maintained a weekly support dashboard. Tailor that bullet for an analyst role without inventing impact.",
      );
    case "skill/interview-practice":
      return t(
        "Practise a customer support interview with me. Ask one question about a difficult escalation.",
      );
    case "skill/sponsor-fit":
      return t(
        "A shoe brand wants a reel during my sportswear partnership. What should I check before the pitch?",
      );
    case "skill/campaign-rights":
      return t("A brief asks for two reels and unlimited ad use. Which rights and dates need clarifying?");
    case "skill/creator-results":
      return t(
        "One reel shows 800 plays and 500 accounts reached. Draft a sponsor update and flag missing proof.",
      );
    case "skill/listing-audit":
      return t(
        "A listing says 900 sq ft carpet area but the brochure says built-up area. What can I publish?",
      );
    case "skill/tour-shot-list":
      return t(
        "Plan a two-bedroom flat walkthrough. I have entrance and kitchen photos but no balcony footage.",
      );
    case "skill/viewing-handoff":
      return t(
        "A buyer needs lift access and a Saturday visit. The unit is occupied. Prepare the broker handoff.",
      );
    case "skill/scope-change":
      return t(
        "Our quote covers one landing page. The client added a blog. Draft a change request with options.",
      );
    case "skill/delivery-acceptance":
      return t("The website is delivered but mobile checkout is untested. Build a sign-off checklist.");
    case "skill/renewal-brief":
      return t(
        "We delivered six reports. The client used two in reviews. Draft a renewal brief without assuming savings.",
      );
    case "skill/complaint-reply":
      return t("Draft a response to a late delivery complaint.");
    case "skill/enquiry-reply":
      return t("Reply to a first enquiry about my services.");
    case "skill/lead-qualifying":
      return t("How promising is this enquiry and why?");
    case "skill/meeting-notes-to-tasks":
      return t("Pull assignments and deadlines out of these meeting notes.");
    case "skill/payment-reminder":
      return t("Draft a friendly reminder for an invoice due last week.");
    case "skill/quote-from-brief":
      return t("Turn this brief into an itemised quote.");
    case "skill/weekly-summary":
      return t("What changed this week and what needs attention?");
  }
}

function preview(x: Listing) {
  if (x.identity.kind !== "built_in") return;
  switch (x.kind + "/" + x.id) {
    case "workflow/new-lead-first-reply":
      return [t("New lead"), t("Reply task")];
    case "workflow/month-end-close":
      return [t("First of the month"), t("Three tasks")];
    case "workflow/late-invoices-weekly":
      return [t("Monday"), t("14+ days late"), t("Payment tasks")];
    case "workflow/friday-money-note":
      return [t("Friday"), t("Money summary"), t("Board note")];
    case "dashboard/cash-collection":
      return [t("Still owed"), t("Received by week"), t("How customers paid")];
    case "dashboard/lead-sources":
      return [t("By source"), t("New by week"), t("Still new")];
    case "dashboard/spending-watch":
      return [t("Spent by month"), t("By category"), t("Paid most")];
  }
}

export function matches(x: Listing) {
  return prompt(x) ?? preview(x)?.join(" ");
}

const agents: Record<string, [LucideIcon, string]> = {
  bookkeeper: [ReceiptText, "bg-sales-tint text-sales"],
  "project-coordinator": [ClipboardCheck, "bg-prod-tint text-prod"],
  "front-desk": [Headset, "bg-mkt-tint text-mkt"],
  "sales-follow-up": [Send, "bg-accent-soft text-accent-text"],
  "weekly-reporter": [ChartNoAxesCombined, "bg-wash text-fg2"],
};
export function Mark({ x }: { x: Listing }) {
  if (x.kind === "agent") {
    const agent = x.identity.kind === "built_in" && Object.hasOwn(agents, x.id) ? agents[x.id] : undefined;
    if (!agent) return <Avatar name={x.title} size={36} />;
    const [Icon, tint] = agent;
    return (
      <span aria-hidden className={cx("grid size-9 shrink-0 place-items-center rounded-xl", tint)}>
        <Icon size={19} />
      </span>
    );
  }
  if (x.kind === "connection" || x.kind === "mcp")
    return <AppMark id={x.identity.kind === "built_in" ? x.id : ""} />;
  const [Icon, tint] = (
    {
      skill: [ScrollText, "text-sales bg-sales-tint"],
      workflow: [Workflow, "text-mkt bg-mkt-tint"],
      dashboard: [ChartColumn, "text-prod bg-prod-tint"],
      creative: [Clapperboard, "text-mkt bg-mkt-tint"],
      playbook: [FileText, "text-fg2 bg-wash"],
    } as const
  )[x.kind];
  return (
    <span aria-hidden className={cx("grid size-9 shrink-0 place-items-center rounded-xl", tint)}>
      <Icon size={18} />
    </span>
  );
}

export function Example({ x }: { x: Listing }) {
  const ask = prompt(x);
  const parts = preview(x);
  if (ask)
    return (
      <span className="flex items-center gap-3 text-sm leading-5">
        <NotebookPen size={18} aria-hidden className="shrink-0 text-sales" />
        <span>“{ask}”</span>
      </span>
    );
  if (parts && x.kind === "workflow")
    return (
      <span className="flex flex-wrap items-center gap-2 text-sm font-medium">
        {parts.map((part, i) => {
          const Icon = i === 0 ? Inbox : i === parts.length - 1 ? ListChecks : Network;
          return (
            <span key={part} className="inline-flex items-center gap-2">
              {i !== 0 && <ArrowRight size={15} className="text-mute" aria-hidden />}
              <Icon size={17} className="text-mkt" aria-hidden />
              {part}
            </span>
          );
        })}
      </span>
    );
  if (parts)
    return (
      <span className="flex flex-wrap items-center gap-x-3 gap-y-1 text-sm">
        {parts.map((part, i) => {
          const Icon = [ChartColumn, ChartPie, ListChecks][i] ?? ChartColumn;
          return (
            <span key={part} className="inline-flex items-center gap-1.5">
              <Icon size={16} className="text-prod" aria-hidden />
              {part}
            </span>
          );
        })}
      </span>
    );
  return null;
}

function purpose(x: Listing) {
  switch (x.id) {
    case "higgsfield":
    case "fal":
    case "replicate":
    case "openai":
    case "gemini":
      return t("Create an image or video");
    case "model-whisper-base":
      return t("Turn speech into captions");
    case "model-u2netp":
      return t("Cut out a subject");
    case "elevenlabs":
      return t("Prepare a voiceover");
    case "instagram":
    case "facebook_page":
      return t("Share a finished post");
    case "jobboards":
    case "rss":
      return t("Read open roles");
    case "web":
    case "monid":
    case "exa":
    case "firecrawl":
    case "fetch":
      return t("Check a source");
    case "notion":
    case "sheets":
      return t("Keep a shortlist");
    case "gcal":
    case "outlook_calendar":
      return t("Find a time");
    case "razorpay":
    case "stripe":
      return t("Prepare a payment link");
    case "gmail":
    case "whatsapp":
    case "outlook":
    case "slack":
      return t("Check a conversation");
    default:
      return kindName(x.kind);
  }
}

/** No made-up totals or activity. Show what to ask, the actual route from
 * trigger to completion, or which views the dashboard will give the user. */
function Artwork({ x }: { x: Listing }) {
  const parts = preview(x);
  if (x.kind === "skill" || x.kind === "connection" || x.kind === "creative" || x.kind === "mcp") {
    const ask = prompt(x);
    return (
      <span
        className={cx(
          "flex min-h-32 w-full items-center justify-center gap-3 px-5 py-4",
          x.kind === "connection" ? "bg-prod-tint" : x.kind === "skill" ? "bg-sales-tint" : "bg-mkt-tint",
        )}
      >
        <span className="grid size-12 shrink-0 place-items-center rounded-xl bg-surface shadow-sm">
          <Mark x={x} />
        </span>
        {ask ? (
          <span className="rounded-xl rounded-bl-sm bg-surface px-3 py-2 text-sm leading-5 shadow-sm">
            {ask}
          </span>
        ) : (
          <span className="min-w-0 text-base font-semibold text-balance wrap-anywhere">{purpose(x)}</span>
        )}
      </span>
    );
  }
  if (x.kind === "agent")
    return (
      <span className="flex min-h-32 w-full items-center justify-center gap-3 bg-sales-tint px-5 py-4">
        <span className="grid size-11 shrink-0 place-items-center rounded-xl bg-surface text-sales shadow-sm">
          <Mark x={x} />
        </span>
        <span className="max-w-56 rounded-xl rounded-bl-sm bg-surface px-3 py-2.5 text-sm leading-5 shadow-sm">
          {prompt(x)}
        </span>
      </span>
    );
  if (x.kind === "workflow")
    return (
      <span className="flex min-h-32 w-full items-center justify-center bg-mkt-tint px-4 py-4">
        {[...(parts ?? []), t("Done")].map((label, i) => {
          const Icon = [Inbox, ListChecks, CircleCheck][i] ?? ListChecks;
          return (
            <span key={label} className="contents">
              {i !== 0 && (
                <span
                  className="flex h-10 min-w-3 max-w-14 flex-1 items-center self-center pb-10 text-mkt"
                  aria-hidden
                >
                  <span className="h-px grow bg-current" />
                  <ArrowRight size={15} className="-ml-1 shrink-0" />
                </span>
              )}
              <span className="flex w-16 min-w-0 flex-col items-center gap-2 text-center">
                <span className="grid size-10 place-items-center rounded-xl bg-surface text-mkt shadow-sm">
                  <Icon size={20} aria-hidden />
                </span>
                <span className="min-h-8 text-xs font-medium">{label}</span>
              </span>
            </span>
          );
        })}
      </span>
    );
  return (
    <span className="flex min-h-32 w-full items-center justify-center gap-2 bg-prod-tint px-3 py-4">
      {parts?.map((label, i) => {
        const Icon = [ChartColumn, ChartPie, ListChecks][i] ?? ChartColumn;
        return (
          <span key={label} className="flex min-w-0 max-w-24 flex-1 flex-col items-center gap-2 text-center">
            <Icon size={30} strokeWidth={1.7} className="text-prod" aria-hidden />
            <span className="min-h-8 text-xs font-medium">{label}</span>
          </span>
        );
      })}
    </span>
  );
}

export function Featured({
  items,
  title,
  badge,
}: {
  items: Listing[];
  title: string;
  badge: (x: Listing) => string | undefined;
}) {
  return (
    <section className="mb-7">
      <h2 className="sr-only">{title}</h2>
      <div className="grid grid-cols-[repeat(auto-fit,minmax(min(100%,16rem),1fr))] gap-3">
        {items.map((x) => {
          const name = ours(true, x.title);
          const state = badge(x);
          return (
            <div
              key={packageRef(x)}
              className="flex min-w-0 flex-col overflow-hidden rounded-xl border border-line bg-surface transition-colors hover:border-line-strong"
            >
              <button
                type="button"
                aria-label={t("Preview {title}", { title: name })}
                className="group flex min-w-0 flex-1 flex-col rounded-xl text-left transition-colors hover:bg-hover focus-visible:-outline-offset-2"
                onClick={() => openPanel("package", packageRef(x))}
              >
                <Artwork x={x} />
                <span className="flex w-full items-center justify-between gap-2 px-4 pt-3">
                  <span className="text-base font-semibold leading-5">{name}</span>
                  <ArrowUpRight size={16} className="shrink-0 text-mute group-hover:text-fg" aria-hidden />
                </span>
                <span className="grow px-4 pt-1 text-sm leading-5 text-fg2">{ours(true, x.summary)}</span>
                <span className="flex w-full flex-wrap items-center justify-between gap-2 px-4 pb-3 pt-2 text-xs font-medium text-mute">
                  <span>{kindName(x.kind)}</span>
                  {state && <span className="rounded-md bg-inner px-2 py-1 text-fg2">{state}</span>}
                </span>
              </button>
              {x.kind === "creative" && x.installed && (
                <div className="px-4 pb-3 empty:hidden">
                  <CreativeLaunch x={x} />
                </div>
              )}
            </div>
          );
        })}
      </div>
    </section>
  );
}
