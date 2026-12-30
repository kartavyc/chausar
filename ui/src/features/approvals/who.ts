import { fixedApprovalTools, type Approval, type Facts, type Message, type WriteIn } from "@/contracts";
import { language, t, tn } from "@/i18n";
import { said } from "@/i18n/said";

export function requestedHere(a: Approval, message: Message) {
  return (
    a.workspace_id === message.workspace_id &&
    a.actor.kind === "agent" &&
    message.sender.kind === "agent" &&
    a.actor.agent_id === message.sender.agent_id &&
    !!message.run_id &&
    a.actor.run_id === message.run_id
  );
}

/** A request to save or take away a permission. The card spells the whole rule out. */
export const aboutPermission = (tool: string) => tool === "permissions.save" || tool === "permissions.remove";
export const aboutPermissionChange = (a: Pick<Approval, "tool" | "facts">) =>
  a.tool === "permissions.save" &&
  Boolean(a.facts.object_id || a.facts.shown?.some((item) => !item.written && item.before != null));
export const aboutSideWork = (tool: string) => tool === "messages.request_side_work";
export const aboutProfile = (tool: string) => tool === "agents.propose_profile";

type FileRequest = Pick<Approval, "tool"> &
  Partial<Pick<Approval, "actor" | "input" | "state" | "private_reply">>;

// Only the host knows if a version check refers to a private draft or
// an existing workspace file. Older receipts have no version or marker.
export function privateReply(a: FileRequest) {
  if (a.tool !== "files.write" || a.actor?.kind !== "agent") return false;
  const input = a.input as Partial<WriteIn> | null;
  return (
    input?.attach_to_reply === true &&
    (a.private_reply === true || (input.expect_id == null && (input.expect_version ?? 0) === 0))
  );
}

export const replyHeading = (a: FileRequest) =>
  privateReply(a) ? t("Prepare a file for one chat reply") : undefined;

// A revoked review can arrive as an empty input, without even the marker.
export function unavailableFile(a: FileRequest) {
  if (a.tool !== "files.write" || a.actor?.kind !== "agent" || a.state !== "pending") return false;
  const path = (a.input as Partial<WriteIn> | null)?.path;
  return typeof path !== "string" || !path.trim();
}

/**
 * The line a request is known by. For a permission the engine makes it from the rule itself, in
 * English; in another language the rule stands in full just below, so the name of the step is enough.
 */
export const heading = (
  a: FileRequest & Pick<Approval, "title" | "summary">,
  newer?: string | null,
): string => {
  const reply = replyHeading(a);
  if (reply) return reply;
  if (aboutPermission(a.tool) && language() !== "en") return t(a.title);
  const summary = newer || a.summary;
  const prefix = "Create a separate workspace called ";
  if (a.tool === "workspaces.create" && summary.startsWith(prefix))
    return t("Create a separate workspace called {name}", { name: summary.slice(prefix.length) });
  return said(summary);
};

/** Every address the call reaches, as permissions compare them. */
export const everyone = (f: Facts): string[] =>
  [f.recipient, ...(f.recipients ?? [])].filter((a): a is string => Boolean(a?.trim()));

/** The field of the call that holds the address, so a change to it can be followed. */
const addressField = (input: Record<string, unknown>, f: Facts) =>
  Object.keys(input).find((k) => f.recipient && input[k] === f.recipient) ??
  ["to", "recipient"].find((k) => typeof input[k] === "string");

/** The address the owner typed instead, if they changed it. Its name is not known yet. */
export function changedAddress(
  f: Facts,
  was: Record<string, unknown>,
  now: Record<string, unknown>,
): string | undefined {
  const key = addressField(was, f);
  return key && now[key] !== was[key] ? String(now[key] ?? "").trim() : undefined;
}

/**
 * Who "always" will cover, in words: the name when the records have one, otherwise the address, and
 * the typed address after an edit. Nothing when the engine cannot tell who it goes to, because then
 * it refuses to remember.
 */
export function covers(f: Facts, was: Record<string, unknown>, now = was): string | null {
  const all = everyone(f);
  const first = changedAddress(f, was, now) ?? (f.recipient_name || all[0]);
  if (!first) return null;
  const others = all.length - 1;
  return others > 0 ? tn(others, "{first} and 1 other", "{first} and {n} others", { first }) : first;
}

/** Few enough to check at a glance, otherwise the first and how many; the rest is in Details. */
export function addresses(f: Facts): string {
  const all = everyone(f);
  return all.length <= 3
    ? all.join(", ")
    : t("{first}, {second} and {n} more", { first: all[0] ?? "", second: all[1] ?? "", n: all.length - 2 });
}

/** A press on a web page or in an app, where only the control can be told, not who it reaches. */
const isPress = (tool: string) => /^(browser|computer)\./.test(tool);

/** The page a press would happen on, without what follows the address. A page that is not secure says so. */
export function pageOf(a: Pick<Approval, "tool" | "input">): string | undefined {
  const url =
    isPress(a.tool) || a.tool === "web.fetch" || a.tool === "firecrawl.scrape"
      ? (a.input as { url?: unknown } | null)?.url
      : undefined;
  if (typeof url !== "string" || !URL.canParse(url)) return undefined;
  const { protocol, host, pathname } = new URL(url);
  if (protocol !== "http:" && protocol !== "https:") return;
  return `${protocol === "https:" ? "" : `${protocol}//`}${host}${pathname === "/" ? "" : pathname}`;
}

export type Always = {
  /** Remembered for this person, or for this control in this place, whoever it reaches. */
  same?: { person: string } | { place: string };
  /** Remembered for everything this tool does. */
  tool: boolean;
};
/**
 * What may be allowed from now on. Only what the engine would keep and later use: never a message
 * to nobody in particular, a press anywhere at all, a payment whose amount cannot be seen, or anything
 * that deletes or changes permissions and connections.
 */
export function alwaysFor(
  a: FileRequest & Pick<Approval, "effect">,
  f: Facts,
  person: string | null,
): Always {
  if (privateReply(a) || unavailableFile(a) || a.tool === "terminals.run") return { tool: false };
  // Each of these is looked at on its own, every time. "Always" would hand over the whole list.
  if (a.effect === "admin" || a.effect === "delete" || fixedApprovalTools.has(a.tool)) return { tool: false };
  // These operations require the owner's answer on every call, even with a standing rule.
  if (
    [
      "privacy.export",
      "objects.merge",
      "objects.unmerge",
      "social.approve",
      "social.publish_now",
      "sites.publish",
      "mcp.hand_over",
    ].includes(a.tool)
  )
    return { tool: false };
  // A payment on a web page is asked every time: only a person can tell what the page costs.
  if (a.effect === "spend" && (f.quoted || !f.amount)) return { tool: false };
  if (person) return { same: { person }, tool: !isPress(a.tool) };
  if (f.place && f.object_id && a.effect !== "spend") return { same: { place: f.place }, tool: false };
  return { tool: a.effect !== "send" && !isPress(a.tool) };
}

// This temporary choice only covers one agent's ordinary, versioned workspace files.
export function isOrdinaryFileWrite(
  a: FileRequest & Pick<Approval, "effect" | "actor" | "agents" | "because">,
) {
  return (
    a.tool === "files.write" &&
    !privateReply(a) &&
    !unavailableFile(a) &&
    a.effect === "write" &&
    a.actor.kind === "agent" &&
    (a.agents.length === 0 || (a.agents.length === 1 && a.agents[0] === a.actor.agent_id)) &&
    a.because === "No standing permission covers this yet."
  );
}
