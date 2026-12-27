import { t, tn } from "@/i18n";

/** What stands on Home under the heading, counted the same way the sections show it. */
export type Waiting = {
  /** Requests and questions only the person can answer. */
  needs: number;
  /** The person's own open to-dos in the running plan. */
  yours: number;
  /** What "Worth doing next" shows: late, due or otherwise worth a look (at most three). */
  next: number;
  /** What a website set aside for the person to look at. */
  aside: number;
};

/**
 * The heading of Home, from what stands below it. "Nothing needs you" only when nothing waits for an
 * answer, nothing is late or due and nothing is set aside; otherwise the count of what is there.
 * `null` while it is not known yet.
 */
export function headline(w: Waiting | null, fresh: boolean, continuing = false): string | null {
  if (!w) return null;
  const all = w.needs + w.yours + w.next + w.aside;
  if (!all && continuing) return t("Pick up where you left off");
  if (!all) return fresh ? t("What should we start with?") : t("Nothing needs you right now");
  if (all === w.needs + w.yours) return tn(all, "One thing needs you", "{n} things need you");
  return tn(all, "One thing for today", "{n} things for today");
}
