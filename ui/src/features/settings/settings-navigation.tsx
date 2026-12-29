import { useState } from "react";
import {
  BriefcaseBusiness,
  ChevronDown,
  ChevronRight,
  Database,
  Monitor,
  ShieldCheck,
  SlidersHorizontal,
  Sparkles,
} from "lucide-react";
import { t } from "@/i18n";
import { cx } from "@/kit";
import { Link } from "@/shell/router";

const groups = [
  { id: "general", title: "General", icon: Monitor },
  { id: "ai", title: "AI and plans", icon: Sparkles },
  { id: "access", title: "Privacy and access", icon: ShieldCheck },
  { id: "business", title: "Work and apps", icon: BriefcaseBusiness },
  { id: "data", title: "Backup and data", icon: Database },
  { id: "advanced", title: "Advanced", icon: SlidersHorizontal },
] as const;

type Group = (typeof groups)[number];
export type SettingsPage = { id: string; title: string; group: Group["id"] };

export function SettingsNavigation({ parts, current }: { parts: SettingsPage[]; current?: SettingsPage }) {
  return (
    <ul className="flex flex-col gap-1">
      {groups.map((group) => {
        const pages = parts.filter((p) => p.group === group.id);
        if (!pages.length) return null;
        const active = group.id === (current?.group ?? "general");
        return (
          <li key={group.id}>
            {pages.length === 1 ? (
              <PageLink page={pages[0]!} current={current} icon={group.icon} />
            ) : (
              <PageGroup group={group} pages={pages} current={current} active={active} />
            )}
          </li>
        );
      })}
    </ul>
  );
}

function PageGroup({
  group,
  pages,
  current,
  active,
}: {
  group: Group;
  pages: SettingsPage[];
  current?: SettingsPage;
  active: boolean;
}) {
  // Follow deep links and history without replacing the focused link or button.
  const [choice, setChoice] = useState({ active, expanded: active });
  if (choice.active !== active) setChoice({ active, expanded: active });
  const expanded = choice.expanded;
  const Chevron = expanded ? ChevronDown : ChevronRight;
  return (
    <>
      <button
        type="button"
        aria-expanded={expanded}
        onClick={() => setChoice({ active, expanded: !expanded })}
        className={cx(
          "flex min-h-10 w-full items-center gap-2 rounded-lg px-2 py-2 text-left font-medium hover:bg-hover narrow:min-h-11",
          active && !expanded && "bg-accent-soft text-accent-text font-semibold",
        )}
      >
        <group.icon size={16} className="shrink-0" aria-hidden />
        <span className="min-w-0 flex-1 wrap-anywhere">{t(group.title)}</span>
        <Chevron size={15} className="shrink-0 text-mute" aria-hidden />
      </button>
      {expanded && (
        <ul className="mb-2 ml-4 flex flex-col gap-px border-l border-line pl-2">
          {pages.map((page) => (
            <li key={page.id}>
              <PageLink page={page} current={current} />
            </li>
          ))}
        </ul>
      )}
    </>
  );
}

function PageLink({
  page,
  current,
  icon: Icon,
}: {
  page: SettingsPage;
  current?: SettingsPage;
  icon?: Group["icon"];
}) {
  const selected = page.id === current?.id;
  return (
    <Link
      to={`/settings/${page.id}`}
      aria-current={selected ? "page" : undefined}
      className={cx(
        "flex items-center gap-2 rounded-lg px-2 py-1.5 wrap-anywhere hover:bg-hover narrow:min-h-11",
        Icon ? "min-h-10 font-medium" : "min-h-9",
        selected ? "bg-accent-soft font-semibold text-accent-text" : !Icon && "text-fg2 hover:text-fg",
      )}
    >
      {Icon && <Icon size={16} className="shrink-0" aria-hidden />}
      {t(page.title)}
    </Link>
  );
}
