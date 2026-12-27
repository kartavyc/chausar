import { playbookSource } from "./playbook";
import {
  ArrowUpRight,
  BookOpen,
  BriefcaseBusiness,
  Building2,
  Calculator,
  ClipboardList,
  Megaphone,
  Search,
} from "lucide-react";
import { useState } from "react";
import { useOp } from "@/engine";
import { t } from "@/i18n";
import { said } from "@/i18n/said";
import { Load, Section, Status, Tag } from "@/kit";
import { openPanel } from "@/shell/panel";
import { ours } from "./catalog-hi";
import { packageRef } from "./index";
import { type Detail, type Listing, healthTone, healthWord, madeBy } from "./words";

// The catalogue classifies every playbook as a business. Group our own by the work
// the customer buys. A new or shared package always has a place in the gallery.
function shelves() {
  return [
    {
      title: t("Marketing"),
      icon: Megaphone,
      ids: [
        "influencer-campaign-management",
        "social-media-management-for-local-businesses",
        "review-requests-and-reply-drafts",
      ],
    },
    {
      title: t("Finance"),
      icon: Calculator,
      ids: [
        "monthly-management-report",
        "overdue-payment-follow-up",
        "seller-settlement-reconciliation-and-margins",
        "supplier-invoice-capture-and-exceptions",
      ],
    },
    {
      title: t("Property"),
      icon: Building2,
      ids: ["interactive-property-walkthroughs", "real-estate-website-transformation"],
    },
    {
      title: t("Research"),
      icon: Search,
      ids: ["b2b-lead-list-research", "competitor-and-market-monitoring"],
    },
    { title: t("Careers"), icon: BriefcaseBusiness, ids: ["job-search-service"] },
    {
      title: t("Operations"),
      icon: ClipboardList,
      ids: [
        "appointment-reminders-and-no-show-reduction",
        "tender-bid-response",
        "compliance-renewal-calendar",
      ],
    },
    { title: t("Other services"), icon: BookOpen, ids: [] },
  ];
}

export function Gallery({ items, compact }: { items: Listing[]; compact: boolean }) {
  const [filter, setFilter] = useState("");
  const sections = shelves();
  const cards = items.map((x) => ({
    x,
    section:
      sections.find((s) => x.identity.kind === "built_in" && s.ids.includes(x.id)) ??
      sections[sections.length - 1]!,
  }));
  const active = sections.filter((s) => cards.some((c) => c.section === s));
  const selected = active.find((s) => s.ids[0] === filter || (filter === "other" && !s.ids.length));
  const visible = selected ? cards.filter((c) => c.section === selected) : cards;
  return (
    <div className="space-y-4">
      {!compact && active.length > 1 && (
        <div className="flex flex-wrap gap-1.5" role="group" aria-label={t("Type of service")}>
          {[undefined, ...active].map((s) => (
            <button
              key={s?.title ?? "all"}
              type="button"
              aria-pressed={s === selected}
              onClick={() => setFilter(s ? (s.ids[0] ?? "other") : "")}
              className="rounded-full border border-line px-3 py-1.5 text-sm text-fg2 hover:bg-accent-soft aria-pressed:border-fg aria-pressed:bg-fg aria-pressed:text-surface"
            >
              {s?.title ?? t("All services")}
            </button>
          ))}
        </div>
      )}
      <div className="grid grid-cols-[repeat(auto-fill,minmax(min(100%,18rem),1fr))] gap-3">
        {visible.map(({ x, section }) => {
          const Icon = section.icon;
          const own = x.identity.kind === "built_in";
          const title = ours(own, x.title);
          return (
            <button
              key={packageRef(x)}
              type="button"
              aria-label={title}
              onClick={() => openPanel("package", packageRef(x))}
              className="group flex min-w-0 flex-col items-start gap-2 rounded-xl border border-line bg-surface p-4 text-left [overflow-wrap:anywhere] transition-colors hover:border-accent"
            >
              <span className="mb-1 flex w-full items-center gap-2 text-sm text-fg2">
                <span className="rounded-lg bg-accent-soft p-2 text-fg">
                  <Icon size={18} aria-hidden />
                </span>
                {section.title}
                <ArrowUpRight
                  className="ml-auto shrink-0 text-mute group-hover:text-link"
                  size={16}
                  aria-hidden
                />
              </span>
              <span className="text-base font-semibold text-balance">{title}</span>
              <span className="grow text-sm leading-relaxed text-fg2">{ours(own, x.summary)}</span>
              <span className="mt-1 flex flex-wrap gap-2 text-sm font-medium text-link">
                {!own && <Tag>{madeBy(x)}</Tag>}
                {x.installed ? (
                  <Status tone={healthTone(x.installed.health)}>{healthWord(x.installed.health)}</Status>
                ) : (
                  t("See how it works")
                )}
              </span>
            </button>
          );
        })}
      </div>
    </div>
  );
}

export function ServicePreview({ d }: { d: Detail }) {
  const source = playbookSource(d);
  const preview = useOp(
    "playbooks.preview",
    { ...source, answers: {} },
    { topics: ["connections", "playbooks"] },
  );
  return (
    <Load query={preview} rows={4}>
      {({ plan, questions }) => {
        const flows = plan.items.filter((x) => x.kind === "workflow");
        const routines = plan.items.filter((x) => x.kind === "routine");
        const boards = plan.items.filter((x) => x.kind === "dashboard");
        const team = plan.items.filter((x) => x.kind === "agent");
        const groups = [
          { title: t("Work you can run"), items: flows },
          { title: t("Recurring work"), items: routines },
          { title: t("Dashboards"), items: boards },
          { title: t("Your team"), items: team },
        ].filter((g) => g.items.length);
        return (
          <div className="flex flex-col gap-5">
            <div className="rounded-xl bg-accent-soft p-4">
              <h4 className="font-semibold">{t("Before you start")}</h4>
              <p className="mt-1 text-sm">
                {t("{n} questions · {count} adjustable settings", {
                  n: questions.length,
                  count: d.values.filter((v) => v.default != null).length,
                })}
              </p>
              {plan.connections.map((c) => (
                <details key={c.connector} className="mt-2 text-sm">
                  <summary className="cursor-pointer font-medium">
                    {c.title} · {c.optional ? t("Optional") : t("Required")}
                  </summary>
                  <p className="mt-2">{c.why}</p>
                  {c.manual && <p className="mt-2">{c.manual}</p>}
                </details>
              ))}
            </div>
            {plan.refusals.map((x) => (
              <Status key={x} tone="trouble">
                {said(x)}
              </Status>
            ))}
            {groups.map(({ title, items }, i) => (
              <details key={title} open={i === 0} className="border-b border-line pb-3">
                <summary className="cursor-pointer font-medium">
                  {title} <span className="nums text-mute">({items.length})</span>
                </summary>
                <ul className="mt-3 space-y-3">
                  {items.map((item) => (
                    <li key={item.key} className="border-l-2 border-line-strong pl-3">
                      {item.summary && item.summary !== item.title ? (
                        <details>
                          <summary className="cursor-pointer font-medium">{item.title}</summary>
                          <p className="mt-1 text-sm text-fg2">{item.summary}</p>
                        </details>
                      ) : (
                        <p className="font-medium">{item.title}</p>
                      )}
                    </li>
                  ))}
                </ul>
              </details>
            ))}
            {plan.first_delivery.length > 0 && (
              <Section title={t("Before the first delivery")}>
                <ol className="list-decimal space-y-2 pl-5 text-fg2">
                  {plan.first_delivery.map((x) => (
                    <li key={x}>{x}</li>
                  ))}
                </ol>
              </Section>
            )}
          </div>
        );
      }}
    </Load>
  );
}
