import type { Mailbox } from "@/contracts";
import { useOp, useOperations } from "@/engine";
import { t } from "@/i18n";
import { Button, Field, Input } from "@/kit";
import { useOwner } from "@/shell/role";
import { type Def, find, OUT, portOf } from "./model";
import type { SetupProps } from "./setup";

const op = "inbox.bot_mail_status";

export function BotAddress({
  mailbox,
  value,
  def,
  node,
  set,
}: {
  mailbox?: Mailbox;
  value: unknown;
  def: Def;
  node: string;
  set: SetupProps["set"];
}) {
  const owner = useOwner();
  const operations = useOperations();
  const has = operations.data?.has(op);
  const enabled = owner === true && has === true && mailbox !== undefined;
  const status = useOp(op, mailbox ?? { connection_id: "", account_id: "" }, {
    enabled,
    topics: ["connections"],
  });
  const available = enabled && status.isSuccess && status.data.available === true;

  if (value === undefined)
    return available ? (
      <Button size="sm" onClick={() => set({ bot_address: "" })}>
        {t("Add bot address")}
      </Button>
    ) : null;

  let limitation: string | undefined;
  if (!available) {
    if (owner === false) limitation = t("Only the workspace owner can set a bot address.");
    else if (has === false) limitation = t("This server does not support bot email.");
    else if (!mailbox)
      limitation = t("Choose one supported receiving email account to use this bot address.");
    else if (operations.isError || status.isError)
      limitation = t("Could not check whether this mailbox supports bot email.");
    else if (!enabled || status.isPending) limitation = t("Checking whether bot email is available.");
    else limitation = t("This mailbox cannot verify email senders. Bot email is disabled for this draft.");
  }

  const [next, another] = def.edges.filter((edge) => edge.from === node);
  const agent = next && !another && portOf(next) === OUT ? find(def, next.to) : undefined;
  const agentId = agent?.config?.agent_id;
  const fixedAgent =
    agent?.kind === "agent" &&
    !agent.paused &&
    typeof agentId === "string" &&
    !!agentId.trim() &&
    !/\{[{%]/.test(agentId) &&
    !def.nodes.some((step) => step.kind === "agent" && step.id !== agent.id);
  const address = typeof value === "string" ? value : "";

  return (
    <>
      <Field
        label={t("Bot address")}
        hint={t("Use an address that already receives mail in this account.")}
        error={
          available && !/^[^@\s]+@[^@\s.]+(?:\.[^@\s.]+)+$/.test(address)
            ? t("Enter the full bot address, such as bot+alias@example.com.")
            : undefined
        }
      >
        <Input
          value={address}
          disabled={!available}
          aria-required={available || undefined}
          inputMode="email"
          onChange={(e) => set({ bot_address: e.target.value }, "bot_address")}
        />
      </Field>
      {limitation && (
        <p className="text-sm text-fg2" role="status">
          {limitation}
        </p>
      )}
      <p className="text-sm text-mute">
        {t(
          "The mailbox must verify the sender. Chausar checks the delivery address when the mailbox can confirm it. Otherwise, the bot address must appear in To or Cc. Only one live trigger can use a bot address in this account.",
        )}
      </p>
      {available && !fixedAgent && (
        <p className="text-sm text-fail" role="status">
          {t(
            "Use one active Agent step in this workflow. Connect it directly to this trigger and choose a specific agent.",
          )}
        </p>
      )}
      <Button size="sm" onClick={() => set({ bot_address: undefined })}>
        {t("Remove bot address")}
      </Button>
    </>
  );
}
