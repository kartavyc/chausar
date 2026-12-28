import { AtSign, X } from "lucide-react";
import { useId } from "react";
import { useHas, useHasAll, useOp, useStatus, useWorkspace } from "@/engine";
import { t } from "@/i18n";
import { IconButton, useStore } from "@/kit";
import { may } from "@/shell/role";
import type { DraftStore } from "./drafts";
import type { Shortcut } from "./suggest-actions";
import {
  appMention,
  contextLabel,
  contextMentionLimit,
  contextUnavailable,
  groupMention,
  mentionKey,
  routineMention,
  serverMention,
  workflowMention,
  type MentionCandidate,
} from "./context-mentions";

const topics = ["devices", "workspaces"];
const groupsInput = { limit: 1000, history: {} };
type ContextOption = Shortcut & { context: MentionCandidate };

export function useContextMentions(
  draft: DraftStore,
  enabled: boolean,
  chat: string | undefined,
  mark: string | undefined,
  typed: string,
  focus: () => void,
) {
  const selected = useStore(draft, (d) => d.contextMentions);
  const workspace = useWorkspace().id;
  const online = useStatus().state === "online";
  const person = useOp("people.me", {}, { topics });
  const me = online && !person.error ? person.data : undefined;
  const accessible = enabled && may(me, "messages.send");
  const hasChats = useHasAll(["conversations.list", "conversations.get"]);
  const hasFlows = useHasAll(["workflows.list", "workflows.get"]);
  const hasRoutines = useHasAll(["routines.list", "routines.get"]);
  const hasApps = useHasAll(["connections.list", "connections.get"]);
  const hasServers = useHas("mcp.list");
  const kinds = {
    group: accessible && hasChats && may(me, "conversations.list") && may(me, "conversations.get"),
    workflow: accessible && hasFlows && may(me, "workflows.list") && may(me, "workflows.get"),
    routine: accessible && hasRoutines && may(me, "routines.list") && may(me, "routines.get"),
    app: accessible && hasApps && may(me, "connections.list") && may(me, "connections.get"),
    server: accessible && hasServers && may(me, "mcp.list"),
  };
  const colon = typed.indexOf(":");
  const prefix = typed.slice(0, colon);
  const mode = mark === "@" && colon >= 0 && ["group", "workflow", "routine", "app"].includes(prefix);
  const searching = mark === "@" && (mode || colon < 0);
  const looking = (kind: keyof typeof kinds) =>
    searching && (!mode || prefix === (kind === "server" ? "app" : kind));
  const wanted = (kind: keyof typeof kinds) =>
    kinds[kind] &&
    (looking(kind) || selected?.some((ref) => ref.kind === kind && ref.workspace === workspace));
  const groups = useOp("conversations.list", groupsInput, {
    enabled: wanted("group"),
    topics: [...topics, "conversations", "agents"],
  });
  const flows = useOp(
    "workflows.list",
    {},
    { enabled: wanted("workflow"), topics: [...topics, "workflows"] },
  );
  const routines = useOp(
    "routines.list",
    {},
    { enabled: wanted("routine"), topics: [...topics, "routines"] },
  );
  const apps = useOp("connections.list", {}, { enabled: wanted("app"), topics: [...topics, "connections"] });
  const servers = useOp("mcp.list", {}, { enabled: wanted("server"), topics: [...topics, "mcp_servers"] });
  const source = { group: groups, workflow: flows, routine: routines, app: apps, server: servers };
  const entries = [
    ...(wanted("group") && !groups.error
      ? (groups.data ?? []).map((row) => groupMention(row, me, chat))
      : []),
    ...(wanted("workflow") && !flows.error ? (flows.data?.workflows ?? []).map(workflowMention) : []),
    ...(wanted("routine") && !routines.error ? (routines.data ?? []).map(routineMention) : []),
    ...(wanted("app") && !apps.error ? (apps.data ?? []).map(appMention) : []),
    ...(wanted("server") && !servers.error ? (servers.data ?? []).map(serverMention) : []),
  ].filter((item): item is MentionCandidate => item?.workspace === workspace);
  const matches = new Map(entries.map((item) => [mentionKey(item), item]));
  const selectedKeys = new Set(selected?.map(mentionKey));
  const supported = Object.values(kinds).some(Boolean);
  const pending =
    mode &&
    Object.entries(source).some(([key, query]) => {
      const kind = key as keyof typeof kinds;
      return kinds[kind] && looking(kind) && query.isPending;
    });
  const normalized = (s: string) => s.normalize().toLowerCase();
  const options: ContextOption[] = [];
  if (searching && (selected?.length ?? 0) < contextMentionLimit) {
    const query = normalized(mode ? typed.slice(colon + 1) : typed);
    const represented = new Set<string>();
    for (const entry of entries) {
      const key = mentionKey(entry);
      const label = contextLabel(entry.kind);
      if (!looking(entry.kind) || selectedKeys.has(key)) continue;
      if (![entry.title, entry.search ?? "", label].some((text) => normalized(text).includes(query)))
        continue;
      if (!mode && !query && represented.has(entry.kind)) continue;
      represented.add(entry.kind);
      const duplicate = entries.some(
        (other) =>
          other.kind === entry.kind &&
          other.id !== entry.id &&
          normalized(other.title) === normalized(entry.title),
      );
      options.push({
        key: `context-${key}`,
        insert: "",
        title: entry.title,
        sub: duplicate ? `${label} · ${entry.id.slice(-8)}` : label,
        lead: <AtSign size={17} aria-hidden />,
        context: entry,
      });
      if (options.length === contextMentionLimit) break;
    }
  }
  const listId = useId();
  const reviewed = selected?.map((ref) => {
    const match = ref.workspace === workspace ? matches.get(mentionKey(ref)) : undefined;
    const checking = ref.workspace === workspace && kinds[ref.kind] && source[ref.kind].isPending;
    return { match, checking, ref };
  });
  return {
    mode,
    pending,
    supported,
    options,
    blocked: reviewed?.some(({ match }) => !match) ?? false,
    select(entry: MentionCandidate, from: string, to: string) {
      const { id, kind, workspace } = entry;
      draft.set((d) => {
        const refs = d.contextMentions ?? [];
        if (
          d.text !== from ||
          refs.length >= contextMentionLimit ||
          refs.some((ref) => ref.kind === kind && ref.id === id)
        )
          return d;
        return { ...d, text: to, contextMentions: [...refs, { id, kind, workspace }] };
      });
    },
    chips: !!reviewed?.length && (
      <ul aria-label={t("Mentioned references")} className="space-y-1 border-b border-line px-3 py-1 text-sm">
        {reviewed.map(({ match, checking, ref }, index) => {
          const name = match?.title ?? contextLabel(ref.kind);
          const detail = `${listId}-${index}`;
          return (
            <li key={detail} className="flex flex-wrap items-center gap-2">
              <AtSign size={15} aria-hidden className="shrink-0 text-accent-text" />
              <bdi className="min-w-0 flex-1 break-words">{name}</bdi>
              {match && (
                <span id={detail} className="text-xs text-mute">
                  {contextLabel(ref.kind)}
                </span>
              )}
              <IconButton
                icon={X}
                label={t("Remove mention of {name}", { name })}
                aria-describedby={detail}
                onClick={() => {
                  draft.set((d) => ({
                    ...d,
                    contextMentions: d.contextMentions?.filter((item) => item !== ref),
                  }));
                  focus();
                }}
              />
              {!match && (
                <p id={detail} role="status" className="w-full text-xs text-wait-strong">
                  {checking ? t("Checking this reference…") : contextUnavailable()}
                </p>
              )}
            </li>
          );
        })}
      </ul>
    ),
  };
}
