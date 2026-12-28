import { useState } from "react";
import {
  type Agent,
  type OpName,
  useCurrentServer,
  useHas,
  useHasAll,
  useOp,
  useOperations,
  useStatus,
  useWorkspace,
} from "@/engine";
import type { Policy } from "@/contracts";
import { Grant } from "@/features/permissions/grant";
import { t } from "@/i18n";
import { Button, ErrorNote, Facts, Load, Section, useNow } from "@/kit";
import { useAgentAccess, useOwner } from "@/shell/role";
import { Link } from "@/shell/router";
import { emailChannels, isAgentEmailPermission } from "./agent-email-policy";
import { AddEmailPermission, RemoveEmailPermission } from "./email-permission";
import { allowsTool } from "./tool-access";

const mailTools = [
  { name: "inbox.send", label: "Send through the inbox" },
  { name: "inbox.follow_up", label: "Schedule an inbox follow-up" },
] as const satisfies readonly { name: OpName; label: string }[];

const mailChannels = Object.keys(emailChannels);

export function EmailAccess({ agent }: { agent: Agent }) {
  const server = useCurrentServer();
  const workspace = useWorkspace();
  const owner = useOwner();
  if (!owner || agent.workspace_id !== workspace.id) return null;
  return (
    <EmailSettings key={JSON.stringify([server.id, server.url, workspace.id, agent.id])} agent={agent} />
  );
}

function EmailSettings({ agent }: { agent: Agent }) {
  const online = useStatus().state === "online";
  const access = useAgentAccess();
  const registry = useOperations();
  const operations = registry.data;
  const available = mailTools.filter(({ name }) => operations?.has(name));
  const hasRules = useHas("permissions.list");
  const manageRules = useHasAll(["permissions.list", "permissions.remove"]);
  const hasApprovals = useHasAll(["approvals.list", "approvals.answer"]);
  const rules = useOp("permissions.list", {}, { enabled: online && available.length > 0 && hasRules });
  const refresh = () => void rules.refetch();
  const [adding, add] = useState<"allow" | "ask">();
  const [removing, remove] = useState<string>();
  const current =
    !rules.error && rules.data?.find((p) => p.id === removing && isAgentEmailPermission(p, agent.id));
  const scoped = online && !registry.error && access([agent.id], "manage") && hasRules;
  const create =
    scoped &&
    operations?.has("inbox.send") &&
    supports(operations.get("permissions.save")?.input_schema, "agent_email");
  const retract = scoped && supports(operations?.get("permissions.remove")?.input_schema, "agent_email_for");
  const ready = !!rules.data && !rules.error && !rules.isFetching;
  const canSend = agent.state === "active" && !agent.hidden && allowsTool(agent, "inbox.send");
  const reviewRequired =
    !rules.error &&
    rules.data?.some((p) => p.enabled && p.rule === "ask" && isAgentEmailPermission(p, agent.id));
  if (!available.length) return null;

  const baseline = (name: OpName) => {
    if (!allowsTool(agent, name)) return t("Excluded from this agent’s tools");
    return agent.autonomy === "autonomous"
      ? t("Autonomy allows sending. Matching rules and mailbox checks still apply.")
      : t("Autonomy asks first. Standing permissions and workspace approval rules can affect the decision.");
  };
  return (
    <Section title={t("Email sending")}>
      <div className="space-y-3 text-sm">
        <Facts rows={available.map(({ name, label }) => [t(label), baseline(name)])} />
        <p className="text-fg2">
          {t(
            "Chausar checks the mailbox, recipients and current permissions for each send. Review a pending email to approve it once or save permission for that recipient when offered.",
          )}
        </p>
        <EmailQuietHours />
        {create &&
          canSend &&
          (reviewRequired ? (
            <p className="text-fg2">
              {t("This agent’s email rule requires approval for every inbox email.")}
            </p>
          ) : (
            <div className="flex flex-wrap gap-2">
              <Button disabled={!ready} onClick={() => add("allow")}>
                {t("Allow email without asking")}
              </Button>
              <Button disabled={!ready} onClick={() => add("ask")}>
                {t("Require review for inbox email")}
              </Button>
            </div>
          ))}
        <div className="flex flex-wrap gap-x-4 gap-y-2">
          <Link
            to={`/agents/${encodeURIComponent(agent.id)}?tab=may&show=tools`}
            className="underline underline-offset-2"
          >
            {t("Review this agent’s tools")}
          </Link>
          {hasApprovals && (
            <Link to="/approvals" className="underline underline-offset-2">
              {t("Review pending approvals")}
            </Link>
          )}
          {manageRules && (
            <Link to="/permissions" className="underline underline-offset-2">
              {t("Manage workspace permissions")}
            </Link>
          )}
        </div>
        {hasRules &&
          (rules.error ? (
            <ErrorNote error={rules.error} onRetry={() => void rules.refetch()} />
          ) : (
            <Load query={rules}>
              {(policies) => {
                const relevant = policies.filter((p) =>
                  canCoverEmail(
                    p,
                    agent.id,
                    available.map(({ name }) => name),
                  ),
                );
                return (
                  <>
                    <EmailRules
                      title={t("Rules that name this agent")}
                      rules={relevant.filter((p) => p.scope.agent_ids?.includes(agent.id))}
                      remove={
                        retract && ready
                          ? (p) => isAgentEmailPermission(p, agent.id) && remove(p.id)
                          : undefined
                      }
                      agent={agent.id}
                    />
                    <EmailRules
                      title={t("Rules for all agents")}
                      rules={relevant.filter((p) => !p.scope.agent_ids?.length)}
                    />
                  </>
                );
              }}
            </Load>
          ))}
        {adding && create && canSend && (
          <AddEmailPermission
            agent={agent}
            mode={adding}
            enabled={ready && !reviewRequired}
            close={() => add(undefined)}
            refresh={refresh}
          />
        )}
        {current && retract && (
          <RemoveEmailPermission
            agent={agent}
            policy={current}
            enabled={ready}
            close={() => remove(undefined)}
            refresh={refresh}
          />
        )}
      </div>
    </Section>
  );
}

function supports(schema: unknown, field: string) {
  const properties = (schema as { properties?: Record<string, unknown> } | undefined)?.properties;
  return !!properties && Object.hasOwn(properties, field);
}

function EmailQuietHours() {
  const supported = useHas("inbox.settings");
  const quiet = useOp("inbox.settings", {}, { enabled: supported });
  if (!supported) return null;
  if (quiet.error) return <ErrorNote error={quiet.error} onRetry={() => void quiet.refetch()} />;
  const { quiet_from: from, quiet_to: to } = quiet.data ?? {};
  if (!quiet.data) return null;
  const hour = (n: number) => `${String(n).padStart(2, "0")}:00`;
  return (
    <p className="text-fg2">
      {from == null || to == null
        ? t("No inbox quiet hours")
        : t("Inbox quiet hours are {from} to {to} in the workspace time zone.", {
            from: hour(from),
            to: hour(to),
          })}
    </p>
  );
}

// List scopes that can match an email. The engine decides whether any matches the exact send.
function canCoverEmail(policy: Policy, agent: string, tools: readonly string[]) {
  const s = policy.scope;
  return (
    !s.workflow_ids?.length &&
    (!s.agent_ids?.length || s.agent_ids.includes(agent)) &&
    (!s.effects?.length || s.effects.includes("send")) &&
    (!s.connectors?.length || s.connectors.some((c) => mailChannels.includes(c))) &&
    (!s.tools?.length ||
      s.tools.some(
        (pattern) =>
          pattern === "*" ||
          tools.some(
            (tool) => tool === pattern || (pattern.endsWith(".*") && tool.startsWith(pattern.slice(0, -1))),
          ),
      ))
  );
}

function EmailRules({
  title,
  rules,
  agent,
  remove,
}: {
  title: string;
  rules: Policy[];
  agent?: string;
  remove?: (p: Policy) => void;
}) {
  const now = useNow(true);
  return (
    <div>
      <h3 className="font-medium">{title}</h3>
      {rules.length > 0 ? (
        <ul className="mt-2 space-y-2">
          {rules.map((p) => (
            <li key={p.id}>
              <p className="mb-1 wrap-anywhere">
                {p.title}
                {p.limits.expires_at != null && p.limits.expires_at <= now && (
                  <span className="ml-2 text-mute">{t("Expired")}</span>
                )}
              </p>
              <Grant policy={p} />
              {remove && isAgentEmailPermission(p, agent) && (
                <Button size="sm" className="mt-2" onClick={() => remove(p)}>
                  {t("Remove email permission")}
                </Button>
              )}
            </li>
          ))}
        </ul>
      ) : (
        <p className="text-fg2">{t("No saved rules for these email tools.")}</p>
      )}
    </div>
  );
}
