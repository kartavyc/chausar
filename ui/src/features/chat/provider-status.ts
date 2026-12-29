import type { AgentWait, Run, Wait } from "@/contracts";
import { t } from "@/i18n";
import { resetTime } from "@/features/ai/plan-window";

export const SIGN_IN = "The AI for this chat needs sign-in or an updated key.";
export const RECONNECT = "The AI connection was interrupted. Chausar will try again automatically.";
const LIMIT = "The AI has reached its limit. Chausar will check again automatically.";
const RESET = "The AI has reached its limit. This work will continue automatically when the limit resets.";
const OLD_CLAUDE = "This version of Claude Code is too old for Chausar.";

// The chat list carries titles only. Verify the full wait on the same
// run and turn before displaying a reason or offering an account.
export function providerWaitTitle(title: string) {
  return (
    [SIGN_IN, RECONNECT, LIMIT, RESET, OLD_CLAUDE].includes(title) ||
    title.endsWith(" has reached its limit for now.") ||
    title.endsWith(" Trying again soon.")
  );
}

export type Issue = "access" | "login" | "update" | "limit" | "credit" | "service" | "offline" | "retry";

// A hold names the connection actually used, even when this chat follows
// the usual AI. Never resolve "default" against today's choice.
export function heldProvider(run: Run, wait: Wait) {
  if (wait.kind !== "provider" || !wait.key.startsWith("provider:")) return;
  const id = wait.key.slice("provider:".length);
  if (!id || id === "default" || (run.choice.provider_id && id !== run.choice.provider_id)) return;
  return id;
}

export function providerStatus(run: Run, wait: Wait, waits: AgentWait[] = [], now: number) {
  const id = heldProvider(run, wait);
  const notice = (issue: Issue, text: string) => ({ issue, text, id });
  if (wait.until == null) {
    if (wait.title === SIGN_IN) return notice("login", t(SIGN_IN));
    if (wait.title === OLD_CLAUDE && id === "claude")
      return notice("update", t("Update Claude Code to continue."));
    return notice("access", t("This chat needs access to AI."));
  }
  // Only the engine's matching delay distinguishes a reported reset from
  // its own retry timer. Both can be present in a single team's work.
  const delay = waits.find((w) => w.run_id === run.id && w.until === wait.until);
  if (delay?.because === RESET && delay.reset_at === wait.until && wait.until > now && wait.until <= 8.64e15)
    return notice(
      "limit",
      t("AI limit reached. Work resumes after {when}.", { when: resetTime(wait.until) }),
    );
  if (
    delay?.because === LIMIT ||
    delay?.because === RESET ||
    wait.title === LIMIT ||
    wait.title === RESET ||
    wait.title.endsWith(" has reached its limit for now.")
  )
    return notice("limit", t("AI limit reached. Chausar will check again automatically."));
  if (wait.title === RECONNECT) return notice("retry", t(RECONNECT));
  if (wait.title.startsWith("This computer is not connected to the internet, so "))
    return notice("offline", t("Check the internet on the computer running Chausar. It will try again."));
  if (wait.title.endsWith(" is not running. Trying again soon."))
    return notice("access", t("Start the AI program on the computer running Chausar. It will try again."));
  if (wait.title.endsWith(" could not be reached at the address you gave. Trying again soon."))
    return notice("access", t("Check the AI server address. Chausar will try again."));
  if (wait.title.endsWith(" answered in a way Chausar does not understand. Trying again soon."))
    return notice("update", t("Check for updates to the AI program and Chausar."));
  return notice("service", t("AI is unavailable. Trying again soon."));
}

export function providerIssue(error: NonNullable<Run["error"]>): Issue | undefined {
  const data = (error.data ?? {}) as Record<string, unknown>;
  if (
    error.code === "uncertain" ||
    !(typeof data.provider === "string" || data.need === "provider" || data.need === "model")
  )
    return;
  // Active requests can consume a temporary ceiling even with credit left.
  if (error.code === "budget_exceeded")
    return data.reason === "openrouter_in_flight_budget" ? undefined : "credit";
  if (error.code === "rate_limited") return "limit";
  if (error.code === "auth_required") return "login";
  if (data.need === "update" || data.reason === "protocol" || error.message === OLD_CLAUDE) return "update";
  if (data.reason === "offline") return "offline";
  if (error.code === "timeout" || error.code === "unavailable") return "service";
  return "access";
}
