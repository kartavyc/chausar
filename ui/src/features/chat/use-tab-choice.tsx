import { useLayoutEffect, useRef } from "react";
import { Globe, X } from "lucide-react";
import type { Agent, Profile, Tab } from "@/contracts";
import { useHasAll, useOp, useWorkspace } from "@/engine";
import { agentName, cleanText } from "@/features/agents/names";
import { tabSite } from "@/features/browser/words";
import { t } from "@/i18n";
import { IconButton, store, useStore } from "@/kit";
import { useOwner } from "@/shell/role";
import type { DraftStore } from "./drafts";
import type { Shortcut } from "./suggest-actions";
import { canReadTabs, tabRef, type TabRef } from "./tab-reference";

// Multiple chat windows and the new-chat recipient picker can disagree with the URL.
// The browser panel may observe the mounted composer's target, never change it.
const recipients = store<Map<DraftStore, string>>(null, new Map());
export function useTabRecipient(draft: DraftStore) {
  return useStore(recipients, (m) => m.get(draft));
}

type TabOption = Shortcut & { tab?: TabRef };

export function useTabChoice(
  draft: DraftStore,
  target: Agent | undefined,
  enabled: boolean,
  allowElements: boolean,
  mark: string | undefined,
  typed: string,
  focus: () => void,
) {
  const workspace = useWorkspace().id;
  const owner = useOwner();
  const supported = useHasAll([
    "browser.tabs",
    "browser.profiles",
    "agents.get",
    "conversations.get",
    "people.me",
  ]);
  // A draft can go out of scope while its attachments and live tab are being
  // checked. Cancel that check even if the same chat is opened again.
  const scope = useRef<AbortController | null>(null);
  useLayoutEffect(() => {
    const controller = new AbortController();
    scope.current = controller;
    return () => controller.abort();
  }, [draft, workspace, target?.id, owner]);
  const chosen = useStore(draft, (d) => d.tab);
  const canChoose = !!owner && supported && enabled && !!target && canReadTabs(target, workspace);
  const recipient =
    allowElements && canChoose && target && canReadTabs(target, workspace, true) ? target.id : undefined;
  useLayoutEffect(() => {
    if (!recipient) return;
    recipients.set((m) => new Map(m).set(draft, recipient));
    return () => {
      recipients.set((m) => {
        const copy = new Map(m);
        copy.delete(draft);
        return copy;
      });
    };
  }, [draft, recipient]);
  const mode = canChoose && !chosen && mark === "@" && typed.startsWith("tab:");
  const checking = canChoose && (mode || !!chosen);
  const profiles = useOp("browser.profiles", {}, { enabled: checking, topics: ["browser_profiles"] });
  const tabs = useOp(
    "browser.tabs",
    {},
    { enabled: checking, topics: ["browser_tabs", "browser_profiles"], every: checking ? 4000 : undefined },
  );
  const failed = !!(profiles.error || tabs.error);
  const pending = checking && !failed && (tabs.isPending || profiles.isPending);
  const rows =
    !checking || failed || !target
      ? []
      : (tabs.data ?? [])
          .filter((tab) => tab.live && tab.state !== "closed")
          .flatMap((tab, index) => {
            const profile = profiles.data?.find((item) => item.id === tab.profile_id);
            const ref = tabRef(target, profile, tab);
            if (!ref || !profile) return [];
            const name =
              profile.kind === "shared"
                ? t("Shared")
                : profile.kind === "agent"
                  ? agentName(target)
                  : cleanText(profile.name);
            return [
              {
                ref,
                site: tabSite(tab),
                description: [t("Tab {n}", { n: index + 1 }), name, ref.id.slice(-6)].join(" · "),
              },
            ];
          });
  const row =
    chosen &&
    (!chosen.elements || !!recipient) &&
    rows.find(
      ({ ref }) =>
        ref.id === chosen.id &&
        ref.agent === chosen.agent &&
        ref.workspace === chosen.workspace &&
        ref.profile === chosen.profile,
    );
  const items: TabOption[] = [];
  const icon = <Globe size={17} className="shrink-0 text-accent-text" aria-hidden />;
  if (mode && !pending) {
    const term = typed.slice(4);
    for (const { ref, site, description } of rows) {
      if (![description, site, ref.id].some((s) => s.toLowerCase().includes(term))) continue;
      items.push({ key: ref.id, insert: "", title: site, sub: description, lead: icon, tab: ref });
      if (items.length === 8) break;
    }
  } else if (canChoose && !chosen && mark === "@" && "tab".startsWith(typed)) {
    items.push({
      key: "mention-tab",
      title: t("Mention a browser tab"),
      insert: "@tab:",
      lead: icon,
      sub: t("Type @tab: and choose a tab this agent can use"),
    });
  }
  const empty = mode && !pending && !items.length;
  return {
    mode,
    pending,
    items,
    chosen,
    signal: () => scope.current?.signal,
    canChoose: canChoose && !chosen,
    beside:
      canChoose && !chosen && target
        ? (tab: Tab, profile?: Profile) => {
            const ref = tabRef(target, profile, tab);
            if (!ref) return;
            return () => {
              draft.set((d) => (d.skill || d.tool || d.tab ? d : { ...d, tab: ref }));
              requestAnimationFrame(focus);
            };
          }
        : undefined,
    empty:
      empty &&
      (failed
        ? t("Couldn’t check browser tabs.")
        : t("No matching tabs for this agent. Open a tab or hand it back first.")),
    blocked: !!chosen && !row,
    chip: chosen && (
      <div className="flex items-center gap-2 border-b border-line py-1 pl-3 pr-1 text-sm">
        {icon}
        <span className="min-w-0 flex-1" role="status">
          {row && target ? (
            <>
              <span className="block truncate">
                <bdi>{row.site}</bdi> · <bdi>{row.description}</bdi>
              </span>
              <span className="block text-xs text-fg2">
                {chosen.elements
                  ? chosen.elements.some((element) => element.share)
                    ? t("{name} will get your selected page text when you send.", { name: agentName(target) })
                    : t("{name} will get your notes and element references only. Access stays the same.", {
                        name: agentName(target),
                      })
                  : t("Only the tab ID is added. {name} can read the live page with existing permissions.", {
                      name: agentName(target),
                    })}
              </span>
            </>
          ) : (
            <span className="text-wait-strong">
              {pending
                ? t("Checking tabs…")
                : t("This tab is unavailable to this agent. Remove it or hand it back.")}
            </span>
          )}
          {chosen.elements && (
            <span className="block text-xs wrap-anywhere">
              {chosen.elements.map((e, i) => t("Element {n}", { n: i + 1 }) + " [" + e.ref + "]").join(" · ")}
            </span>
          )}
        </span>
        <IconButton
          size="sm"
          icon={X}
          label={t("Remove tab mention")}
          onClick={() => {
            draft.set((d) => ({ ...d, tab: undefined }));
            focus();
          }}
        />
      </div>
    ),
  };
}
