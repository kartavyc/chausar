import type { Connection, Provider } from "@/contracts";
import { useOp } from "@/engine";
import { t } from "@/i18n";
import { useOwner } from "@/shell/role";
import { makesMedia, mediaField } from "../workflow-media/fields";
import type { InputField } from "./tool-input-shape";

// Only offer accounts when the operation explicitly takes this kind of ID.
// A provider's own account_id and a workspace connection_id are not interchangeable.
export function accountField(
  field: InputField,
  options: { value: string; label: string }[],
  current: unknown,
  about?: string,
): InputField {
  const missing =
    typeof current === "string" && !current.includes("{{") && !options.some((o) => o.value === current);
  return {
    ...field,
    label: t("Account"),
    omitted: t("Leave blank"),
    options,
    unlisted: t("Account unavailable"),
    about: missing
      ? t("This account is unavailable. Choose another or clear the field.")
      : options.length
        ? about
        : t("No matching account is available."),
  };
}

export function mailboxChoices(accounts: Connection[], candidate: boolean) {
  return accounts
    .filter(
      (a) =>
        !a.orphaned &&
        a.state === "ready" &&
        (!candidate ||
          (a.belongs_to?.type === "candidate" &&
            a.account?.email &&
            ["mail", "gmail", "outlook"].includes(a.connector))),
    )
    .map((a) => ({
      value: a.id,
      label: [a.account?.email || a.label, candidate && a.belongs_to?.title, a.connector]
        .filter(Boolean)
        .join(" · "),
    }));
}

export function aiChoices(accounts: Provider[]) {
  return accounts
    .filter((p) => p.connected)
    .map((p) => ({
      value: p.id,
      label: [p.name, p.account].filter(Boolean).join(" · "),
    }));
}

export function useToolFields(tool: string, fields: InputField[], input: Record<string, unknown>) {
  const owner = useOwner();
  const ai = ["agents.create", "agents.update", "agents.suggest_specialists"].includes(tool);
  const candidate = tool === "careers.approach_start";
  const mail = candidate || tool === "inbox.threads";
  const providers = useOp("content.providers", {}, { enabled: makesMedia(tool), topics: ["connections"] });
  const accounts = useOp("providers.list", {}, { enabled: !!owner && ai, topics: ["providers"] });
  const connections = useOp("connections.list", {}, { enabled: mail, topics: ["connections"] });
  return fields.map((field) => {
    if (ai && field.name === "provider_id") {
      return accountField(
        field,
        aiChoices(owner && !accounts.error ? (accounts.data ?? []) : []),
        input.provider_id,
      );
    }
    if (mail && field.name === "connection_id") {
      const choices = mailboxChoices(connections.error ? [] : (connections.data ?? []), candidate);
      return accountField(
        field,
        choices,
        input.connection_id,
        candidate
          ? t(
              "Leave blank to use the email account assigned to this candidate. No other account can be used.",
            )
          : t("Leave blank to include all accounts."),
      );
    }
    return mediaField(tool, field, input, providers.error ? undefined : providers.data);
  });
}
