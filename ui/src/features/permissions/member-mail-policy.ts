import type { Connection, Policy, PolicySave, WorkspacePerson } from "@/contracts";
import type { useCall } from "@/engine";
import { t } from "@/i18n";

export const confirmMail = "approvals.confirm_mail";
export type MailScope = { device: string; mailbox: string; address: string };
export type Review = { target: MailScope & { name: string }; remove?: Policy };

function mailPermission({ device, mailbox, address }: MailScope) {
  return {
    policy: {
      title: t("Member email review"),
      rule: "allow",
      scope: {
        tools: [confirmMail],
        effects: ["send"],
        connectors: ["mail"],
        object_ids: [device, mailbox, address],
      },
    },
  } satisfies PolicySave;
}

// The engine checks the three objects as an unordered set. Never infer authority from the title.
export function mailScope(p: Policy): MailScope | undefined {
  const s = p.scope;
  const ids = s.object_ids;
  if (
    p.origin !== "owner" ||
    p.rule !== "allow" ||
    s.tools?.length !== 1 ||
    s.tools[0] !== confirmMail ||
    s.effects?.length !== 1 ||
    s.effects[0] !== "send" ||
    s.connectors?.length !== 1 ||
    s.connectors[0] !== "mail" ||
    s.recipients?.length ||
    s.agent_ids?.length ||
    s.workflow_ids?.length ||
    Object.entries(p.limits).some(([key, value]) => key !== "expires_at" && value != null) ||
    ids?.length !== 3
  )
    return;
  const device = ids.find((id) => id.startsWith("dev_") && !id.includes("@"));
  const mailbox = ids.find((id) => id.startsWith("con_") && !id.includes("@"));
  const address = ids.find((id) => id.includes("@"));
  if (device && mailbox && address) return { device, mailbox, address };
}

export function mailboxes(workspace: string, connections: Connection[]) {
  return connections.flatMap((c) => {
    const address = c.account?.email;
    const configured = (c.config as { address?: unknown } | null)?.address;
    if (
      c.workspace_id !== workspace ||
      c.connector !== "mail" ||
      c.state !== "ready" ||
      c.belongs_to ||
      c.orphaned ||
      !c.id.startsWith("con_") ||
      !address ||
      !/^[^\s@,;<>\p{C}]+@[^\s@,;<>\p{C}]+\.[^\s@,;<>\p{C}]+$/u.test(address) ||
      c.account?.id.toLowerCase() !== address.toLowerCase() ||
      typeof configured !== "string" ||
      configured.toLowerCase() !== address.toLowerCase()
    )
      return [];
    return [{ mailbox: c.id, address }];
  });
}

export function members(people: WorkspacePerson[]) {
  return people.filter((p) => p.role === "member" && p.device_id.startsWith("dev_"));
}

function sameMailbox(a: MailScope, b: MailScope) {
  return a.device === b.device && a.mailbox === b.mailbox && a.address === b.address;
}

export function alreadyGranted(policies: Policy[], workspace: string, target: MailScope) {
  return policies.some((p) => {
    const scope = mailScope(p);
    return (
      p.workspace_id === workspace &&
      p.enabled &&
      scope &&
      sameMailbox(scope, target) &&
      (p.limits.expires_at == null || p.limits.expires_at > Date.now())
    );
  });
}

// Re-read before writing. A removed device or disconnected mailbox must never prevent revocation.
export async function applyMailReview(
  call: ReturnType<typeof useCall>,
  workspace: string,
  { target, remove }: Review,
  signal: AbortSignal,
) {
  const [me, rules, people, accounts] = await Promise.all([
    call("people.me", {}, signal),
    call("permissions.list", {}, signal),
    remove ? [] : call("people.list", {}, signal),
    remove ? [] : call("connections.list", { connector: "mail" }, signal),
  ]);
  if (signal.aborted || !me.host_owner) return false;
  if (remove) {
    const current = rules.find((p) => p.workspace_id === workspace && p.id === remove.id);
    const scope = current && mailScope(current);
    if (!scope || !sameMailbox(scope, target) || current?.updated_at !== remove.updated_at) return false;
    await call("permissions.remove", { id: remove.id }, signal);
  } else {
    if (
      !members(people).some((p) => p.device_id === target.device && p.name === target.name) ||
      !mailboxes(workspace, accounts).some(
        (b) => b.mailbox === target.mailbox && b.address === target.address,
      ) ||
      alreadyGranted(rules, workspace, target)
    )
      return false;
    await call("permissions.save", mailPermission(target), signal);
  }
  return true;
}
