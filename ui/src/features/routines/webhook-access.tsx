import { useState } from "react";
import { useAction, useHasAll, useOp } from "@/engine";
import type { Output } from "@/engine";
import { t } from "@/i18n";
import { Button, Field, Select, Time } from "@/kit";

type Review = NonNullable<Output<"routines.webhook_access">["review"]>;
type Props = {
  id: string;
  ready: boolean;
  disabled: boolean;
  agents: { id: string; name: string }[];
};

export function WebhookAccess(props: Props) {
  const supported = useHasAll([
    "routines.webhook_access",
    "routines.webhook_grant",
    "routines.webhook_revoke",
  ]);
  return supported ? <Controls {...props} /> : null;
}

function Controls({ id, agents, disabled, ready }: Props) {
  const status = useOp(
    "routines.webhook_access",
    { id },
    { topics: ["workflows", "agents", "devices", "workspaces"], every: 10_000 },
  );
  const review = useAction("routines.webhook_access");
  const grant = useAction("routines.webhook_grant");
  const revoke = useAction("routines.webhook_revoke");
  const [chosen, choose] = useState("");
  const [seen, setSeen] = useState<{ agent: string; review: Review }>();
  const [unable, setUnable] = useState(false);
  const existing = status.data?.grant;
  const agent = agents.find((a) => a.id === chosen)?.id ?? "";
  const pending = review.isPending || grant.isPending || revoke.isPending;
  const clear = () => {
    setSeen(undefined);
    setUnable(false);
    void status.refetch();
  };
  if (!ready && !existing) return null;

  return (
    <section
      aria-label={t("Agent access to this routine")}
      className="flex flex-col gap-3 rounded-lg border border-line p-3"
    >
      <h3 className="text-sm font-medium">{t("Agent access to this routine")}</h3>
      {status.isError && <p className="text-sm text-mute">{t("Agent access could not be checked.")}</p>}
      {existing && (
        <div className="flex flex-wrap items-center gap-2 text-sm">
          <p>
            {existing.active
              ? t("{agent} can start this routine until", {
                  agent: agents.find((a) => a.id === existing.agent_id)?.name ?? t("Agent unavailable"),
                })
              : t("The previous grant has ended.")}{" "}
            {existing.active && <Time at={existing.expires_at} />}
          </p>
          <Button
            size="sm"
            disabled={disabled || review.isPending || grant.isPending}
            busy={revoke.isPending}
            onClick={() => revoke.mutate({ id, grant_id: existing.id }, { onSettled: clear })}
          >
            {t("Revoke access")}
          </Button>
        </div>
      )}
      {ready && status.isSuccess && !existing?.active && (
        <>
          <Field label={t("Who may start it?")}>
            <Select
              value={agent}
              disabled={disabled || pending}
              options={agents.map((a) => ({ value: a.id, label: a.name }))}
              placeholder={t("Choose an agent.")}
              onChange={(value) => {
                choose(value);
                setSeen(undefined);
                setUnable(false);
              }}
            />
          </Field>
          {seen?.agent === agent ? (
            <>
              <p className="text-sm">
                {t(
                  "For {minutes} minutes, {sender} can submit matching events to {routine} from a direct chat you start. {receiver} handles the event and may use your AI plan.",
                  seen.review,
                )}
              </p>
              <p className="text-sm text-mute">
                {t(
                  "This stays inside Chausar. The signing secret stays private and the usual approval rules apply.",
                )}
              </p>
              <div className="flex flex-wrap gap-2">
                <Button size="sm" disabled={pending} onClick={() => setSeen(undefined)}>
                  {t("Cancel")}
                </Button>
                <Button
                  size="sm"
                  kind="primary"
                  disabled={disabled || review.isPending || revoke.isPending}
                  busy={grant.isPending}
                  onClick={() =>
                    grant.mutate({ id, agent_id: agent, token: seen.review.token }, { onSettled: clear })
                  }
                >
                  {t("Allow access")}
                </Button>
              </div>
            </>
          ) : (
            <Button
              size="sm"
              className="self-start"
              disabled={disabled || !agent || grant.isPending || revoke.isPending}
              busy={review.isPending}
              onClick={() =>
                review.mutate(
                  { id, agent_id: agent },
                  {
                    onSuccess: (value) => {
                      setSeen(value.review ? { agent, review: value.review } : undefined);
                      setUnable(!value.review);
                      void status.refetch();
                    },
                  },
                )
              }
            >
              {t("Review access")}
            </Button>
          )}
          {unable && (
            <p role="status" className="text-sm text-mute">
              {t("This routine or agent is unavailable for access.")}
            </p>
          )}
        </>
      )}
    </section>
  );
}
