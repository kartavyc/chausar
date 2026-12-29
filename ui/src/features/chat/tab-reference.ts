import type { Agent, BrowserElement, BrowserElements, Conversation, Profile, Tab } from "@/contracts";
import type { useCall } from "@/engine";
import { EngineError } from "@/engine";
import { t } from "@/i18n";
import { tabSite } from "@/features/browser/words";

// Only identities are attached to a draft. Owner-facing titles, addresses,
// profile names, and page contents never belong in a reference.
export type ElementRef = { ref: string; stamp: string; share?: true };
export const elementLimit = 8;
export type TabRef = {
  id: string;
  profile: string;
  workspace: string;
  agent: string;
  elements?: ElementRef[];
};
export function readTab(tab?: TabRef): TabRef | undefined {
  if (tab === undefined) return;
  if (
    tab &&
    [tab.id, tab.profile, tab.workspace, tab.agent].every(
      (value) => typeof value === "string" && /^[a-zA-Z0-9_-]{1,128}$/.test(value),
    ) &&
    /^tab_[a-zA-Z0-9_-]+$/.test(tab.id)
  ) {
    const { id, profile, workspace, agent } = tab;
    if (tab.elements === undefined) return { id, profile, workspace, agent };
    if (
      Array.isArray(tab.elements) &&
      tab.elements.length > 0 &&
      tab.elements.length <= elementLimit &&
      tab.elements.every(
        (e) =>
          e &&
          typeof e.ref === "string" &&
          // Browser snapshot refs use up to 20 decimal digits after e.
          /^e[1-9]\d{0,19}$/.test(e.ref) &&
          typeof e.stamp === "string" &&
          /^[0-9a-f]{64}$/.test(e.stamp),
      ) &&
      new Set(tab.elements.map((e) => e.ref)).size === tab.elements.length
    )
      return {
        id,
        profile,
        workspace,
        agent,
        elements: tab.elements.map(({ ref, stamp, share }) => ({
          ref,
          stamp,
          ...(share === true && { share }),
        })),
      };
  }
  // A damaged draft must not silently turn into a plain message.
  return { id: "", profile: "", workspace: "", agent: "" };
}

export function canReadTabs(a: Agent, workspace: string, snapshotOnly = false) {
  return (
    a.state === "active" &&
    !a.hidden &&
    a.workspace_id === workspace &&
    (!a.tools?.length ||
      a.tools.some((pattern) =>
        (snapshotOnly ? ["browser.snapshot"] : ["browser.snapshot", "browser.read"]).some((name) =>
          pattern.endsWith("*") ? name.startsWith(pattern.slice(0, -1)) : name === pattern,
        ),
      ))
  );
}

// Mirror browser::profiles::permits for discovery. The engine still checks
// every actual page read, including when the message has been queued.
export function tabRef(a: Agent, profile: Profile | undefined, tab: Tab): TabRef | undefined {
  if (
    !profile ||
    !profile.running ||
    profile.id !== tab.profile_id ||
    !tab.live ||
    tab.state !== "agent" ||
    tab.checkout ||
    tab.dialog ||
    !tabSite(tab)
  )
    return;
  if (!(
    profile.kind === "shared" ||
    (profile.kind === "agent" && profile.agent_id === a.id) ||
    (profile.kind === "named" && profile.agents?.includes(a.id))
  ))
    return;
  const ref = readTab({ id: tab.id, profile: profile.id, workspace: a.workspace_id, agent: a.id });
  return ref?.id ? ref : undefined;
}

export type PickedElement = BrowserElement;

export function previewElements(
  call: ReturnType<typeof useCall>,
  tab: string,
  preview: string[],
  signal: AbortSignal,
): Promise<BrowserElements> {
  const input = preview.length ? { tab, preview } : { tab };
  return call("browser.elements", input, signal);
}

export function elementRole(role: string) {
  const roles: Record<string, string> = {
    link: t("Page link"),
    button: t("Button"),
    heading: t("Heading"),
    image: t("Image"),
    tab: t("Tab"),
    menuitem: t("Menu item"),
    listitem: t("List item"),
    DisclosureTriangle: t("Details"),
    paragraph: t("Paragraph"),
  };
  return roles[role] ?? t("Table cell");
}

// A saved side chat can also belong to a channel or inbox thread. Check its
// actual parent, including when sending from a restored draft or another window.
export function canMentionInSide(
  side: Conversation,
  parent: Conversation | undefined,
  workspace: string,
  agent: string,
) {
  return (
    side.kind === "side" &&
    !!side.parent_id &&
    parent?.id === side.parent_id &&
    parent.kind === "direct" &&
    !parent.parent_id &&
    [side, parent].every(
      (chat) =>
        chat.origin === "owner" &&
        chat.workspace_id === workspace &&
        chat.state === "open" &&
        !chat.channel_id &&
        !chat.routine_run_id &&
        !chat.about &&
        chat.agent_ids.length === 1 &&
        chat.agent_ids[0] === agent,
    )
  );
}

export async function reviewTabMention(
  call: ReturnType<typeof useCall>,
  ref: TabRef,
  workspace: string,
  agent: string | undefined,
  signal: AbortSignal | undefined,
  chat?: string,
) {
  const error = () =>
    new EngineError({
      code: "conflict",
      message: t("Couldn’t confirm this tab and agent. Review the tab before sending."),
    });
  if (!signal || signal.aborted || !ref.id || ref.workspace !== workspace || ref.agent !== agent)
    throw error();
  const [a, profiles, tabs, c, person] = await Promise.all([
    call("agents.get", { id: ref.agent }, signal),
    call("browser.profiles", {}, signal),
    call("browser.tabs", {}, signal),
    chat ? call("conversations.get", { id: chat }, signal) : undefined,
    call("people.me", {}, signal),
  ]).catch(() => {
    throw error();
  });
  const parent =
    c?.kind === "side" && c.parent_id && !ref.elements
      ? await call("conversations.get", { id: c.parent_id }, signal).catch(() => undefined)
      : undefined;
  const tab = tabs.find((x) => x.id === ref.id);
  if (
    signal.aborted ||
    person.role !== "owner" ||
    !canReadTabs(a, workspace, !!ref.elements) ||
    a.id !== ref.agent ||
    (chat &&
      (!c ||
        c.id !== chat ||
        c.workspace_id !== workspace ||
        (c.kind !== "direct" && !canMentionInSide(c, parent, workspace, a.id)) ||
        c.state !== "open" ||
        c.agent_ids.length !== 1 ||
        c.agent_ids[0] !== a.id)) ||
    !tab ||
    !tabRef(
      a,
      profiles.find((p) => p.id === ref.profile),
      tab,
    )
  )
    throw error();
  const scope = t("Use only browser tab {id} for this request. If it is unavailable, ask me.", {
    id: ref.id,
  });
  if (!ref.elements) return { scope };
  const picks = readTab(ref)?.elements;
  const requested = picks?.filter((e) => e.share).map((e) => e.ref) ?? [];
  const fresh = await previewElements(call, ref.id, requested, signal).catch(() => undefined);
  const matched = picks?.map((e) => fresh?.items.find((x) => x.ref === e.ref && x.stamp === e.stamp));
  if (signal.aborted || !picks || !matched || matched.some((x, i) => !x || (picks[i]?.share && !x.excerpt)))
    throw new EngineError({
      code: "conflict",
      message: t("The page changed. Remove the tab and pick the elements again. Your words are still here."),
    });
  const refs = picks.map((e, i) => t("Element {n}", { n: i + 1 }) + " [" + e.ref + "]").join(", ");
  const excerpts = matched.flatMap((x, i) => {
    if (!picks[i]?.share || !x?.excerpt) return [];
    return [
      [t("Element {n}", { n: i + 1 }) + " · " + elementRole(x.role), x.excerpt.text, x.excerpt.nearby]
        .filter(Boolean)
        .join("\n"),
    ];
  });
  return {
    scope: [
      scope,
      refs,
      t(
        "Check these references in a fresh browser.snapshot. If anything changed, ask me. This note gives no new permissions.",
      ),
    ].join("\n"),
    excerpt: excerpts.length ? excerpts.join("\n\n") : undefined,
  };
}
