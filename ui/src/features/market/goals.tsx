import {
  BriefcaseBusiness,
  CalendarCheck,
  ChartNoAxesCombined,
  Images,
  MessagesSquare,
  Wallet,
  type LucideIcon,
} from "lucide-react";
import type { ReactNode } from "react";
import { useOp } from "@/engine";
import { useAppAccess } from "@/features/connections/app-access";
import { t } from "@/i18n";
import { cx } from "@/kit";
import { useCan } from "@/shell/role";
import { healthWord, type Listing } from "./words";

// Lists name the actual built-in packages. A similarly named import can have
// different permissions or provenance and must never inherit our recommendation.
type Goal = {
  id: string;
  label: string;
  outcome: string;
  icon: LucideIcon;
  skills?: string;
  steps: string[][];
};
export function goals(): Goal[] {
  return [
    {
      id: "leads",
      label: t("Follow up on leads"),
      icon: MessagesSquare,
      outcome: t("Sort new enquiries, prepare a reply and see where leads came from."),
      steps: [
        [
          "skill/lead-qualifying",
          "agent/front-desk",
          "connection/gmail",
          "connection/whatsapp",
          "connection/outlook",
        ],
        [
          "workflow/new-lead-first-reply",
          "skill/enquiry-reply",
          "agent/sales-follow-up",
          "skill/quote-from-brief",
        ],
        ["dashboard/lead-sources", "connection/sheets"],
      ],
    },
    {
      id: "payments",
      label: t("Get paid"),
      icon: Wallet,
      outcome: t("Find unpaid invoices, draft reminders and track what came in."),
      steps: [
        ["agent/bookkeeper", "workflow/late-invoices-weekly"],
        ["skill/payment-reminder", "connection/razorpay", "connection/stripe", "mcp/stripe"],
        ["dashboard/cash-collection", "workflow/friday-money-note"],
      ],
    },
    {
      id: "content",
      skills: "partnerships",
      label: t("Create content"),
      icon: Images,
      outcome: t("Prepare visuals, add a voice or captions and choose a publishing channel."),
      steps: [
        [
          "connection/higgsfield",
          "connection/fal",
          "connection/replicate",
          "connection/openai",
          "connection/gemini",
          "creative/model-u2netp",
        ],
        ["creative/model-whisper-base", "connection/elevenlabs"],
        ["connection/instagram", "connection/facebook_page"],
      ],
    },
    {
      id: "projects",
      skills: "delivery",
      label: t("Run a project"),
      icon: CalendarCheck,
      outcome: t("Turn meeting notes into assignments and keep deadlines in view."),
      steps: [
        ["skill/meeting-notes-to-tasks", "connection/slack", "connection/notion"],
        ["agent/project-coordinator", "mcp/github", "connection/github"],
        ["connection/gcal", "connection/outlook_calendar", "skill/weekly-summary"],
      ],
    },
    {
      id: "research",
      skills: "careers",
      label: t("Research jobs"),
      icon: BriefcaseBusiness,
      outcome: t("Find open roles, check the employer and keep a shortlist."),
      steps: [
        ["connection/jobboards", "connection/rss"],
        ["connection/web", "connection/exa", "connection/monid", "connection/firecrawl", "mcp/fetch"],
        ["connection/sheets", "connection/notion", "mcp/notion"],
      ],
    },
    {
      id: "review",
      label: t("Review finances"),
      icon: ChartNoAxesCombined,
      outcome: t("Check spending, summarise the week and prepare a month-end checklist."),
      steps: [
        ["dashboard/spending-watch", "dashboard/cash-collection"],
        ["agent/weekly-reporter", "skill/weekly-summary", "workflow/friday-money-note"],
        ["workflow/month-end-close", "agent/bookkeeper"],
      ],
    },
  ];
}
const key = (x: Listing) => x.kind + "/" + x.id;
export function included(x: Listing, g: Goal) {
  return (
    x.identity.kind === "built_in" &&
    (g.steps.some((s) => s.includes(key(x))) || (x.kind === "skill" && x.category === g.skills))
  );
}
type State = "direct" | "chat" | "free" | "account";
export function useReadiness(enabled: boolean) {
  const can = useCan();
  const services = useOp(
    "connectors.list",
    {},
    { enabled: enabled && can("connectors.list"), topics: ["connections"] },
  );
  const servers = useOp("mcp.list", {}, { enabled: enabled && can("mcp.list"), topics: ["mcp_servers"] });
  const linked = useAppAccess();
  return (x: Listing): State | undefined => {
    if (x.identity.kind !== "built_in" || x.kind !== "connection") return;
    const c = services.data?.connectors.find((s) => s.id === x.id);
    if (c?.connections.some((a) => a.state === "ready" && !!a.account && !a.belongs_to && !a.orphaned))
      return "direct";
    if (c && !c.needs_account) return "free";
    if (linked.ready(x.id, servers.data ?? [])) return "chat";
    if (c && servers.data) return "account";
  };
}
export function availability(x: Listing, s?: State) {
  if (s === "direct") return t("Account connected");
  if (s === "free") return t("No account needed");
  if (s === "chat") return t("Available in chat");
  if (s === "account") return t("Account needed");
  if (x.installed) return healthWord(x.installed.health);
}
export function picks(g: Goal | undefined, items: Listing[], readiness: (x: Listing) => State | undefined) {
  const originals = items.filter(
    (x) =>
      x.identity.kind === "built_in" && !x.update && (!x.installed || x.installed.health.state === "working"),
  );
  const steps = g?.steps ?? [
    [
      "agent/bookkeeper",
      "agent/front-desk",
      "agent/project-coordinator",
      "agent/sales-follow-up",
      "agent/weekly-reporter",
    ],
    [
      "workflow/new-lead-first-reply",
      "workflow/late-invoices-weekly",
      "workflow/friday-money-note",
      "workflow/month-end-close",
    ],
    ["dashboard/spending-watch", "dashboard/cash-collection", "dashboard/lead-sources"],
  ];
  const rank = (x: Listing) => {
    const s = readiness(x);
    if (s === "direct" || (x.kind !== "connection" && x.installed)) return 4;
    if (s === "chat") return 3;
    if (x.fits) return 2;
    if (s === "free") return 1;
    return 0;
  };
  return steps.flatMap((step) => {
    const options = step.flatMap((id) => originals.filter((x) => key(x) === id && (g || !x.installed)));
    if (!options.length) return [];
    return [options.reduce((a, b) => (rank(b) > rank(a) ? b : a))];
  });
}
export function GoalPicker({
  all,
  current,
  onChoose,
  children,
}: {
  children?: ReactNode;
  all: Listing[];
  current?: Goal;
  onChoose: (id: string | null) => void;
}) {
  const options = goals().filter((g) => all.some((x) => included(x, g)));
  if (!options.length) return children ?? null;
  return (
    <section aria-label={t("Browse by task")} className="mb-4">
      <div className="mb-2 flex flex-wrap items-center justify-between gap-2">
        <h2 className="text-lg font-semibold tracking-tight">{t("What do you want to do?")}</h2>
        {children}
        {current && (
          <button
            type="button"
            onClick={() => onChoose(null)}
            className="shrink-0 text-sm font-medium text-accent-text hover:underline"
          >
            {t("Clear task")}
          </button>
        )}
      </div>
      <div className="flex flex-wrap gap-1.5">
        {options.map(({ id, label, icon: Icon }) => (
          <button
            type="button"
            key={id}
            aria-pressed={id === current?.id}
            onClick={() => onChoose(current?.id === id ? null : id)}
            className={cx(
              "inline-flex min-h-9 items-center gap-2 rounded-lg border px-3 text-sm font-medium touch:min-h-10",
              id === current?.id
                ? "border-fg bg-fg text-surface"
                : "border-line bg-surface hover:border-line-strong hover:bg-inner",
            )}
          >
            <Icon size={16} aria-hidden />
            {label}
          </button>
        ))}
      </div>
      {current && (
        <p role="status" className="mt-3 text-sm text-fg2">
          {current.outcome}
        </p>
      )}
    </section>
  );
}
