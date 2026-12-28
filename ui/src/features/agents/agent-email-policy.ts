import type { Policy } from "@/contracts";
import { t } from "@/i18n";

export const emailChannels = {
  gmail: "Gmail",
  mail: "IMAP and SMTP mail",
  outlook: "Outlook",
} as const;

export type EmailChannel = keyof typeof emailChannels;

export function isAgentEmailPermission(policy: Policy, agent?: string) {
  const ids = policy.scope.agent_ids ?? [];
  return policy.origin === "owner:agent-email" && ids.length === 1 && (!agent || ids[0] === agent);
}

export function emailRecipient(input: string) {
  const address = input.trim().toLowerCase();
  const [local, domain, extra] = address.split("@");
  const label = /^[a-z0-9](?:[a-z0-9-]{0,61}[a-z0-9])?$/;
  if (
    !local ||
    !domain ||
    extra !== undefined ||
    !/^[a-z0-9!#$%&'*+/=?^_`{|}~.-]{1,64}$/.test(local) ||
    /^[.+]|\.$|\.\./.test(local) ||
    domain.length > 253 ||
    !domain.includes(".") ||
    !domain.split(".").every((part) => label.test(part))
  ) {
    return;
  }
  return address;
}

export function emailPermission(agent: string, channel: EmailChannel, recipient: string) {
  return {
    agent_email: true,
    policy: {
      title: t("Email to {recipient}", { recipient }),
      rule: "allow" as const,
      scope: {
        agent_ids: [agent],
        connectors: [channel],
        effects: ["send" as const],
        tools: ["inbox.send"],
        recipients: [recipient],
      },
    },
  };
}

export function emailReviewRule(agent: string) {
  return {
    agent_email: true,
    policy: {
      title: t("Review inbox email"),
      rule: "ask" as const,
      scope: {
        agent_ids: [agent],
        connectors: Object.keys(emailChannels),
        effects: ["send" as const],
        tools: ["inbox.send"],
      },
    },
  };
}
