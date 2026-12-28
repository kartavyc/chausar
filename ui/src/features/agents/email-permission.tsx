import { useState } from "react";
import type { Agent, Policy } from "@/contracts";
import { useAction } from "@/engine";
import { Grant } from "@/features/permissions/grant";
import { t } from "@/i18n";
import { Button, Dialog, ErrorNote, Field, Input, Select } from "@/kit";
import {
  type EmailChannel,
  emailChannels,
  emailPermission,
  emailRecipient,
  emailReviewRule,
} from "./agent-email-policy";

const reach =
  "One recipient address on the selected email service. Any connected sending mailbox on that service can be used. Workspace rules that require approval or block sending, quiet hours and contact checks still apply.";

export function AddEmailPermission({
  agent,
  mode,
  enabled,
  close,
  refresh,
}: {
  agent: Agent;
  mode: "allow" | "ask";
  enabled: boolean;
  close: () => void;
  refresh: () => void;
}) {
  const [address, setAddress] = useState("");
  const [channel, setChannel] = useState<EmailChannel>();
  const [review, setReview] = useState<
    ReturnType<typeof emailPermission> | ReturnType<typeof emailReviewRule> | undefined
  >(() => (mode === "ask" ? emailReviewRule(agent.id) : undefined));
  const recipient = emailRecipient(address);
  const save = useAction("permissions.save", {
    quiet: true,
    onSuccess: () => {
      refresh();
      close();
    },
  });
  return (
    <Dialog
      open
      onOpenChange={(open) => !open && !save.isPending && close()}
      title={
        review
          ? t("Review email permission for {agent}", { agent: agent.name })
          : t("Allow email without asking")
      }
      about={
        review
          ? mode === "ask"
            ? t(
                "Every email this agent sends through the inbox will need approval. Rules that block sending still apply.",
              )
            : t(reach)
          : t(
              "Choose one service and enter the exact recipient address. Aliases and other addresses need their own permission.",
            )
      }
      actions={
        review ? (
          <>
            {mode === "ask" ? (
              <Button disabled={save.isPending} onClick={close}>
                {t("Cancel")}
              </Button>
            ) : (
              <Button
                disabled={save.isPending}
                onClick={() => {
                  save.reset();
                  setReview(undefined);
                }}
              >
                {t("Back")}
              </Button>
            )}
            <Button
              kind="primary"
              disabled={!enabled}
              busy={save.isPending}
              onClick={() => save.mutate(review)}
            >
              {t("Save email permission")}
            </Button>
          </>
        ) : (
          <>
            <Button onClick={close}>{t("Cancel")}</Button>
            <Button
              kind="primary"
              disabled={!enabled || !channel || !recipient}
              onClick={() => channel && recipient && setReview(emailPermission(agent.id, channel, recipient))}
            >
              {t("Review email permission")}
            </Button>
          </>
        )
      }
    >
      {review ? (
        <div className="space-y-3">
          <Grant policy={review.policy} />
          {save.error && <ErrorNote error={save.error} />}
        </div>
      ) : (
        <div className="space-y-3">
          <Field label={t("Email service")}>
            <Select
              value={channel}
              onChange={(value) => setChannel(value as EmailChannel)}
              options={Object.entries(emailChannels).map(([value, label]) => ({ value, label: t(label) }))}
            />
          </Field>
          <Field
            label={t("Recipient address")}
            error={
              address && !recipient ? t("Enter one email address, such as name@example.com.") : undefined
            }
          >
            <Input
              autoComplete="off"
              inputMode="email"
              spellCheck={false}
              dir="ltr"
              value={address}
              onChange={(e) => setAddress(e.target.value)}
            />
          </Field>
        </div>
      )}
    </Dialog>
  );
}

export function RemoveEmailPermission({
  agent,
  policy,
  enabled,
  close,
  refresh,
}: {
  agent: Pick<Agent, "id" | "name">;
  policy: Policy;
  enabled: boolean;
  close: () => void;
  refresh?: () => void;
}) {
  const remove = useAction("permissions.remove", {
    quiet: true,
    onSuccess: () => {
      refresh?.();
      close();
    },
  });
  const input = { id: policy.id, agent_email_for: agent.id };
  return (
    <Dialog
      open
      onOpenChange={(open) => !open && !remove.isPending && close()}
      title={t("Remove email permission for {agent}?", { agent: agent.name })}
      about={t(
        "This takes away the permission shown here. The agent’s autonomy and other rules still apply.",
      )}
      actions={
        <>
          <Button disabled={remove.isPending} onClick={close}>
            {t("Cancel")}
          </Button>
          <Button
            kind="danger"
            disabled={!enabled}
            busy={remove.isPending}
            onClick={() => remove.mutate(input)}
          >
            {t("Remove email permission")}
          </Button>
        </>
      }
    >
      <div className="space-y-3">
        <Grant policy={policy} />
        {remove.error && <ErrorNote error={remove.error} />}
      </div>
    </Dialog>
  );
}
