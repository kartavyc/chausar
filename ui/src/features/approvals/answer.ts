import type { Answer, Approval, Limits, Remember } from "@/contracts";

/** The card's input is the same call until a value in it changes. */
export const isEdited = (was: Record<string, unknown>, now: Record<string, unknown>) =>
  [...new Set([...Object.keys(was), ...Object.keys(now)])].some((k) => was[k] !== now[k]);

/**
 * What a press on the card sends. The edited call always goes with a yes, whichever step the press
 * came from: left out, the engine would carry out the original.
 */
export function answerOf(
  a: Pick<Approval, "id" | "effect"> & Partial<Pick<Approval, "tool">>,
  was: Record<string, unknown>,
  now: Record<string, unknown>,
  said: { approve: boolean; note?: string; remember?: Remember; limits?: Limits },
  /** What was on the screen (`facts.bound`, of the edited call when it was edited). */
  seen?: string | null,
): Answer {
  const { approve } = said;
  if (
    said.remember === "file_hour" &&
    (!approve || a.effect !== "write" || a.tool !== "files.write" || isEdited(was, now))
  ) {
    throw new Error("Unexpected temporary permission");
  }
  const remember = approve ? (said.remember ?? "no") : undefined;
  return {
    id: a.id,
    approve,
    note: said.note?.trim() || undefined,
    remember,
    limits: remember && remember !== "no" && a.effect === "spend" ? said.limits : undefined,
    input: approve && isEdited(was, now) ? now : undefined,
    seen: approve ? (seen ?? undefined) : undefined,
  };
}

/** How long a new version must have been on the screen before it can be answered. */
export const READ_MS = 1500;

/**
 * Which version of a request the person has had in front of them (`facts.bound`). A new version, as
 * after "This has changed since you opened it", counts as read only once it has been on the screen
 * for `READ_MS`; until then the buttons stay off, so the second press of a double click cannot
 * answer it unread. The answer names the version read (`seen`), never one that only just arrived.
 */
export type OnScreen = { read?: string | null; showing?: string | null; since: number };
export const firstOnScreen = (bound?: string | null): OnScreen => ({ read: bound, showing: bound, since: 0 });
export function onScreen(s: OnScreen, bound: string | null | undefined, now: number): OnScreen {
  if (bound !== s.showing) return { read: s.read, showing: bound, since: now };
  if (s.read !== bound && now - s.since >= READ_MS) return { ...s, read: bound };
  return s;
}
export const readYet = (s: OnScreen) => s.read === s.showing;
