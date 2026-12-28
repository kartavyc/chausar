import { useLayoutEffect, useRef, useState } from "react";
import type { Agent, Conversation, McpServer, McpTool, Policy } from "@/contracts";
import { asError, type EngineError, useCall, useHasAll, useOp, useWorkspace } from "@/engine";
import { agentName, cleanText } from "@/features/agents/names";
import { allowsTool } from "@/features/agents/tool-access";
import { ServerDetails } from "@/features/connections/server-panel";
import { accessTitle, sameToolRule, toolAllowance } from "@/features/connections/tool-allowance";
import { kinds } from "@/features/permissions/lines";
import { t } from "@/i18n";
import { Button, Dialog, ErrorNote } from "@/kit";
import { agentAccess, useAgentAccess } from "@/shell/role";

export type ConnectionRecipient = { agent: Agent; chat?: Conversation };

export function chatMatchesRecipient(chat: Conversation, agent: Agent) {
  return (
    chat.workspace_id === agent.workspace_id &&
    chat.origin !== "history_import" &&
    chat.state === "open" &&
    chat.kind !== "group" &&
    chat.agent_ids.length === 1 &&
    chat.agent_ids[0] === agent.id &&
    (chat.agent_access == null || chat.agent_access === "manage")
  );
}

type Review = { server: McpServer; tool: McpTool; recipient: ConnectionRecipient };

/** Compare the account and the exact tool reviewed, even if another one has the same label. */
export function connectionAllowance(
  { server, tool, recipient }: Review,
  current: { workspace: string; server: McpServer; agent: Agent; chat?: Conversation },
) {
  const other = current.server;
  const agent = recipient.agent;
  const scope = toolAllowance(tool);
  if (
    !scope ||
    current.workspace !== server.workspace_id ||
    other.workspace_id !== server.workspace_id ||
    other.id !== server.id ||
    other.account_of !== server.account_of ||
    other.signed_in !== server.signed_in ||
    other.title !== server.title ||
    other.updated_at !== server.updated_at ||
    other.state !== "ready" ||
    !other.enabled ||
    other.asking ||
    other.restricted ||
    other.reconnect_epoch ||
    (other.offered && !other.offered.current) ||
    !other.tools.some(
      (now) =>
        now.tool === tool.tool &&
        now.access_id === tool.access_id &&
        now.definition === tool.definition &&
        now.effect === tool.effect &&
        now.classified,
    ) ||
    current.agent.workspace_id !== server.workspace_id ||
    agent.workspace_id !== server.workspace_id ||
    current.agent.id !== agent.id ||
    current.agent.name !== agent.name ||
    current.agent.updated_at !== agent.updated_at ||
    current.agent.state !== "active" ||
    current.agent.hidden ||
    !allowsTool(current.agent, tool.tool) ||
    (recipient.chat &&
      (current.chat?.id !== recipient.chat.id ||
        current.chat.updated_at !== recipient.chat.updated_at ||
        !chatMatchesRecipient(current.chat, agent)))
  )
    return;
  return {
    title: accessTitle(tool) + agentName(agent),
    rule: "allow" as const,
    scope: { ...scope, agent_ids: [agent.id] },
  };
}

export function ChatConnectionReview({
  id,
  recipient,
  onClose,
}: {
  id: string;
  recipient: ConnectionRecipient;
  onClose: () => void;
}) {
  const name = agentName(recipient.agent, { always: true });
  return (
    <Dialog
      open
      title={t("Review connected tools")}
      about={t("Choose which tools {agent} can use without asking. Other permissions still apply.", {
        agent: name,
      })}
      onOpenChange={(open) => !open && onClose()}
      actions={<Button onClick={onClose}>{t("Done")}</Button>}
    >
      <ServerDetails
        id={id}
        reviewAccess={(server, tool) => <ReviewTool server={server} tool={tool} recipient={recipient} />}
      />
    </Dialog>
  );
}

function ReviewTool({ server, tool, recipient }: Review) {
  const canManage = useAgentAccess();
  const supported = useHasAll(["agents.get", "permissions.list", "permissions.allow_chat_tool"]);
  const [review, setReview] = useState<Review>();
  const [saved, setSaved] = useState<string>();
  if (!supported || !canManage([recipient.agent.id], "manage") || server.state !== "ready") return null;
  if (!allowsTool(recipient.agent, tool.tool)) return <>{t("Excluded from this agent’s tools")}</>;
  if (!tool.classified) return <>{t("Describing what this tool does applies to the whole workspace.")}</>;
  if (!toolAllowance(tool)) return null;
  return (
    <>
      <Button size="sm" kind="ghost" onClick={() => setReview({ server, tool, recipient })}>
        {t("Review access for {name}", { name: cleanText(tool.name) })}
      </Button>
      {saved === tool.access_id + ":" + tool.effect && (
        <p role="status">{t("Saved for {agent}", { agent: agentName(recipient.agent, { always: true }) })}</p>
      )}
      {review && (
        <ConfirmAccess
          review={review}
          server={server}
          onClose={() => setReview(undefined)}
          onSaved={() => {
            setSaved(review.tool.access_id + ":" + review.tool.effect);
            setReview(undefined);
          }}
        />
      )}
    </>
  );
}

function ConfirmAccess({
  review,
  server,
  onClose,
  onSaved,
}: {
  review: Review;
  server: McpServer;
  onClose: () => void;
  onSaved: () => void;
}) {
  const { tool, recipient } = review;
  const name = agentName(recipient.agent, { always: true });
  const workspace = useWorkspace();
  const call = useCall();
  const attempt = useRef<AbortController | null>(null);
  const rules = useOp("permissions.list", {});
  const [saving, setSaving] = useState(false);
  const [stale, setStale] = useState(false);
  const [error, setError] = useState<EngineError>();
  const findRule = (rows: Policy[]) =>
    rows.find((p) => p.workspace_id === workspace.id && sameToolRule(p, tool, recipient.agent.id));
  const existing = rules.data && findRule(rules.data);
  const serverChanged = server.id !== review.server.id || server.updated_at !== review.server.updated_at;
  useLayoutEffect(() => () => attempt.current?.abort(), [call]);

  async function allow() {
    if (attempt.current || stale || serverChanged || existing || !rules.data || rules.error) return;
    const check = new AbortController();
    attempt.current = check;
    setSaving(true);
    setError(undefined);
    const signal = check.signal;
    try {
      const [me, agent, servers, policies, chat] = await Promise.all([
        call("people.me", {}, signal),
        call("agents.get", { id: recipient.agent.id }, signal),
        call("mcp.list", {}, signal),
        call("permissions.list", {}, signal),
        recipient.chat ? call("conversations.get", { id: recipient.chat.id }, signal) : undefined,
      ]);
      if (signal.aborted) return;
      const live = servers.find((s) => s.id === review.server.id);
      const policy =
        live && connectionAllowance(review, { workspace: workspace.id, server: live, agent, chat });
      if (
        !policy ||
        !tool.definition ||
        !tool.access_id ||
        me.role !== "owner" ||
        (me.workspaces && !me.workspaces.includes(workspace.id)) ||
        !agentAccess(me, [agent.id], "manage") ||
        findRule(policies)
      ) {
        setStale(true);
        return;
      }
      await call(
        "permissions.allow_chat_tool",
        {
          requested: {
            agent_id: recipient.agent.id,
            server_id: review.server.id,
            tool: tool.tool,
            access_id: tool.access_id,
            effect: tool.effect,
          },
          agent_updated_at: recipient.agent.updated_at,
          agent_name: recipient.agent.name,
          chat: recipient.chat && { id: recipient.chat.id, updated_at: recipient.chat.updated_at },
          server_updated_at: review.server.updated_at,
          definition: tool.definition,
        },
        signal,
      );
      if (!signal.aborted) {
        void rules.refetch();
        onSaved();
      }
    } catch (e) {
      if (!signal.aborted) setError(asError(e));
    } finally {
      attempt.current = null;
      if (!signal.aborted) setSaving(false);
    }
  }

  return (
    <Dialog open title={t("Tool access")} onOpenChange={(open) => !open && !saving && onClose()}>
      <div className="space-y-3">
        <p className="wrap-anywhere">
          <bdi>{cleanText(review.server.title)}</bdi> · <bdi>{cleanText(tool.name)}</bdi>
        </p>
        <p>
          {t("Who this covers")} · <bdi>{name}</bdi>
        </p>
        <p>
          {t("Workspace")} · <bdi>{cleanText(workspace.name)}</bdi>
        </p>
        <p>{t(kinds[tool.effect])}</p>
        <p>{t("This covers every input and recipient for this version of the tool, with no daily limit.")}</p>
        {(stale || serverChanged) && (
          <p role="alert">{t("The chat, tool or access rule changed. Close this review and check again.")}</p>
        )}
        {existing && (
          <p role="status">
            {t(
              existing.rule === "allow"
                ? "This agent already has this allowance."
                : "This agent already has a review rule for this tool.",
            )}
          </p>
        )}
        {rules.error && <ErrorNote error={rules.error} />}
        {error && <ErrorNote error={error} />}
        <div className="flex justify-end gap-2">
          <Button onClick={onClose} disabled={saving}>
            {t("Not now")}
          </Button>
          <Button
            kind="primary"
            busy={saving}
            disabled={stale || serverChanged || !!existing || !rules.data || !!rules.error}
            onClick={() => void allow()}
          >
            {t("Allow for this agent only")}
          </Button>
        </div>
      </div>
    </Dialog>
  );
}
