import { type Agent, type OpName, useHas, useHasAll, useOp, useOperations } from "@/engine";
import type { Policy } from "@/contracts";
import { Grant } from "@/features/permissions/grant";
import { t } from "@/i18n";
import { ErrorNote, Facts, Load, Section, useNow } from "@/kit";
import { Link } from "@/shell/router";
import { allowsTool } from "./tool-access";

const mailTools = [
  { name: "inbox.send", label: "Send through the inbox" },
  { name: "inbox.follow_up", label: "Schedule an inbox follow-up" },
] as const satisfies readonly { name: OpName; label: string }[];

const mailChannels = ["gmail", "mail", "outlook"];

export function EmailAccess({ agent }: { agent: Agent }) {
  const operations = useOperations().data;
  const available = mailTools.filter(({ name }) => operations?.has(name));
  const hasRules = useHas("permissions.list");
  const manageRules = useHasAll(["permissions.list", "permissions.remove"]);
  const hasApprovals = useHasAll(["approvals.list", "approvals.answer"]);
  const rules = useOp("permissions.list", {}, { enabled: available.length > 0 && hasRules });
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
      </div>
    </Section>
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

function EmailRules({ title, rules }: { title: string; rules: Policy[] }) {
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
            </li>
          ))}
        </ul>
      ) : (
        <p className="text-fg2">{t("No saved rules for these email tools.")}</p>
      )}
    </div>
  );
}
