import {
  Check,
  CircleAlert,
  CircleDashed,
  CirclePause,
  CircleQuestionMark,
  CircleSlash,
  Clock,
  LoaderCircle,
  type LucideIcon,
  TriangleAlert,
} from "lucide-react";
import type { ReactNode } from "react";
import { t } from "@/i18n";
import { cx } from "./cx";

/** Amber is only "needs you", red only trouble, green only work going on now. Finished things are quiet. */
export type Tone = "needs" | "trouble" | "done" | "working" | "quiet";
const looks: Record<Tone, { icon: LucideIcon; ink: string; words: string }> = {
  needs: { icon: CircleAlert, ink: "text-wait", words: "text-wait-strong" },
  trouble: { icon: TriangleAlert, ink: "text-fail", words: "text-fail" },
  done: { icon: Check, ink: "text-mute", words: "text-fg2" },
  working: { icon: LoaderCircle, ink: "text-accent-text", words: "text-fg2" },
  quiet: { icon: CircleDashed, ink: "text-mute", words: "text-mute" },
};

/** The icon for a tone, for rows that say the state in words elsewhere. */
export function StateIcon({
  tone,
  icon,
  size = 15,
  className,
}: {
  tone: Tone;
  icon?: LucideIcon;
  size?: number;
  className?: string;
}) {
  const look = looks[tone];
  const Icon = icon ?? look.icon;
  return (
    <Icon
      size={size}
      strokeWidth={2}
      aria-hidden
      className={cx("shrink-0", look.ink, Icon === LoaderCircle && "spinner", className)}
    />
  );
}
/** Something ordinary is on its way: a file, a page, a button that was pressed. */
export function Spinner({
  size = 15,
  label,
  className,
}: {
  size?: number;
  label?: string;
  className?: string;
}) {
  return (
    <span role={label ? "status" : undefined} aria-label={label} className="inline-flex shrink-0">
      <LoaderCircle size={size} strokeWidth={2} aria-hidden className={cx("spinner", className)} />
    </span>
  );
}
/** An icon and a few words. */
export function Status({
  tone,
  icon,
  children,
  className,
}: {
  tone: Tone;
  /** A more exact icon than the tone's own. */
  icon?: LucideIcon;
  children: ReactNode;
  className?: string;
}) {
  return (
    <span
      className={cx(
        "inline-flex items-center gap-1.5 whitespace-nowrap text-sm",
        looks[tone].words,
        className,
      )}
    >
      <StateIcon tone={tone} icon={icon} />
      {children}
    </span>
  );
}

/** States the engine uses, in plain words. Pass your own words when an area has better ones. */
export type StateWords = Record<string, [Tone, string, LucideIcon?]>;
const known: StateWords = {
  queued: ["quiet", "In line", Clock],
  pending: ["quiet", "Not started"],
  draft: ["quiet", "Draft"],
  paused: ["quiet", "Paused", CirclePause],
  stopped: ["quiet", "Stopped", CircleSlash],
  cancelled: ["quiet", "Stopped", CircleSlash],
  archived: ["quiet", "Archived", CircleSlash],
  running: ["working", "Working"],
  working: ["working", "Working"],
  checking: ["working", "Checking the result"],
  starting: ["working", "Starting"],
  streaming: ["working", "Working"],
  sending: ["working", "Sending"],
  waiting: ["needs", "Waiting", Clock],
  blocked: ["needs", "Needs your help"],
  over_budget: ["needs", "Reached its limit", CirclePause],
  needs_you: ["needs", "Needs you"],
  uncertain: ["needs", "Please check", CircleQuestionMark],
  review: ["needs", "Ready to review"],
  done: ["done", "Done"],
  completed: ["done", "Done"],
  confirmed: ["done", "Done"],
  ready: ["done", "Ready"],
  active: ["done", "On"],
  failed: ["trouble", "Did not work"],
  error: ["trouble", "Did not work"],
  not_done: ["quiet", "Not done", CircleSlash],
};
export function StateLabel({ state, words: own }: { state: string; words?: StateWords }) {
  const [tone, text, icon] = own?.[state] ??
    known[state] ?? ["quiet", state.charAt(0).toUpperCase() + state.slice(1).replaceAll("_", " ")];
  return (
    <Status tone={tone} icon={icon}>
      {t(text)}
    </Status>
  );
}

/** How many things wait for the person. Only for "needs you", never for news. */
export function Count({ n, className }: { n: number; className?: string }) {
  if (!n) return null;
  return (
    <span
      className={cx(
        "nums inline-flex h-4.5 min-w-4.5 items-center justify-center rounded-full bg-wait-soft px-1.5 text-xs font-semibold text-wait-strong",
        className,
      )}
    >
      {n > 99 ? "99+" : n}
    </span>
  );
}
/** The same, where there is no room for a number. Say it in words for screen readers. */
export const Dot = ({ className }: { className?: string }) => (
  <span aria-hidden className={cx("size-2 rounded-full bg-wait-ring", className)} />
);
/** A plain word about a thing: its kind, its folder. Not a status. */
export function Tag({ children }: { children: ReactNode }) {
  return (
    <span className="inline-flex h-5 items-center rounded-sm border border-line px-1.5 text-xs text-fg2">
      {children}
    </span>
  );
}
