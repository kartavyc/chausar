import type { Connection, Conversation, McpServer, Me, RoutineRow, WorkflowRow } from "@/contracts";
import { EngineError, type useCall } from "@/engine";
import { t } from "@/i18n";
import { agentAccess, may } from "@/shell/role";

const kinds = ["group", "workflow", "routine", "app", "server"] as const;
type Kind = (typeof kinds)[number];
export type ContextMention = { kind: Kind; id: string; workspace: string };
export type MentionCandidate = ContextMention & { title: string; search?: string };
export const contextMentionLimit = 8;
const invalid: ContextMention = { kind: "group", id: "", workspace: "" };
const opaqueId = /^[a-zA-Z0-9_-]{1,128}$/;
const prefixes = { group: "cnv", workflow: "wfl", routine: "rtn", app: "con", server: "mcp" };

export const mentionKey = ({ kind, id }: ContextMention) => `${kind}-${id}`;

export function readContextMentions(value: unknown): ContextMention[] | undefined {
  if (value === undefined) return;
  if (!Array.isArray(value) || value.length > contextMentionLimit) return [invalid];
  const seen = new Set<string>();
  return value.map((item) => {
    if (
      !item ||
      !kinds.includes(item.kind) ||
      typeof item.id !== "string" ||
      !opaqueId.test(item.id) ||
      !item.id.startsWith(`${prefixes[item.kind as Kind]}_`) ||
      typeof item.workspace !== "string" ||
      !opaqueId.test(item.workspace) ||
      seen.has(mentionKey(item))
    )
      return invalid;
    seen.add(mentionKey(item));
    return { kind: item.kind, id: item.id, workspace: item.workspace };
  });
}

export function contextLabel(kind: Kind) {
  switch (kind) {
    case "group":
      return t("Group chat");
    case "workflow":
      return t("Workflow");
    case "routine":
      return t("Routine");
    case "app":
      return t("Connected app");
    case "server":
      return t("Connected tool server");
  }
}

export function groupMention(row: Conversation, me: Me | undefined, current?: string) {
  return row.kind === "group" &&
    row.state !== "archived" &&
    !row.channel_id &&
    row.id !== current &&
    row.agent_access !== "none" &&
    agentAccess(me, row.agent_ids, "view")
    ? candidate("group", row, row.title)
    : undefined;
}

export const workflowMention = (row: WorkflowRow) =>
  row.state !== "archived" ? candidate("workflow", row, row.title) : undefined;
export const routineMention = (row: RoutineRow) =>
  row.state !== "removed" ? candidate("routine", row, row.title) : undefined;
export const appMention = (row: Connection) =>
  row.state === "ready" && !row.orphaned ? candidate("app", row, row.label, row.connector) : undefined;
export const serverMention = (row: McpServer) =>
  row.state === "ready" && row.enabled && !row.restricted && !row.asking && !row.reconnect_epoch
    ? candidate("server", row, row.title, row.name)
    : undefined;

function candidate(
  kind: Kind,
  row: { id: string; workspace_id: string },
  title: string,
  search?: string,
): MentionCandidate | undefined {
  const ref = readContextMentions([{ kind, id: row.id, workspace: row.workspace_id }])?.[0];
  return ref?.id ? { ...ref, title: title.trim() || search || contextLabel(kind), search } : undefined;
}

const reads = {
  group: "conversations.get",
  workflow: "workflows.list",
  routine: "routines.get",
  app: "connections.get",
  server: "mcp.list",
} as const;

export const contextUnavailable = () => t("This reference is unavailable here. Remove it to continue.");

/** Recheck the selected identities as the sending device. Only reference IDs leave the composer. */
export async function reviewContextMentions(
  call: ReturnType<typeof useCall>,
  workspace: string,
  refs: readonly ContextMention[] | undefined,
) {
  if (!refs?.length) return;
  const error = () => new EngineError({ code: "conflict", message: contextUnavailable() });
  const checked = readContextMentions(refs)!;
  if (checked.some((ref) => !ref.id || ref.workspace !== workspace)) throw error();
  const me = await call("people.me", {}).catch(() => {
    throw error();
  });
  if (
    !may(me, "messages.send") ||
    checked.some(({ kind }) => !may(me, reads[kind]) || (kind === "workflow" && !may(me, "workflows.get")))
  )
    throw error();
  const flows = checked.some(({ kind }) => kind === "workflow") ? call("workflows.list", {}) : undefined;
  const servers = checked.some(({ kind }) => kind === "server") ? call("mcp.list", {}) : undefined;
  const found = await Promise.all(
    checked.map(async ({ kind, id }) => {
      switch (kind) {
        case "group":
          return groupMention(await call("conversations.get", { id }), me);
        case "workflow": {
          const row = (await flows)?.workflows.find((item) => item.id === id);
          return row && workflowMention(row);
        }
        case "routine":
          return routineMention(await call("routines.get", { id }));
        case "app":
          return appMention(await call("connections.get", { id }));
        case "server": {
          const row = (await servers)?.find((item) => item.id === id);
          return row && serverMention(row);
        }
      }
    }),
  ).catch(() => {
    throw error();
  });
  if (checked.some((ref, index) => found[index]?.id !== ref.id || found[index]?.workspace !== workspace))
    throw error();
  return contextNote(checked);
}

// Keep the wire text stable on a receipt retry even if the interface language changes.
// Catalog names, descriptions and configuration are outside text. Never include them here.
export function contextNote(refs: readonly ContextMention[]) {
  const lines = refs.map(({ kind, id }) => {
    const key = kind === "group" ? "conversation" : kind === "server" ? "tool server" : kind;
    const read = kind === "workflow" ? "workflows.get" : reads[kind];
    return `- ${key}: ${id} (${read})`;
  });
  return [
    "References for this message. Look up these exact IDs only if relevant and permitted. A reference does not authorize sending, running, or changing anything.",
    ...lines,
  ].join("\n");
}
