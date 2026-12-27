import { useState } from "react";
import { useAction, useHasAll, useOp, useWorkspace } from "@/engine";
import type { ReviewStatus } from "@/engine/background-review-ops";
import { agentName } from "@/features/agents/names";
import { useAgents } from "@/features/agents/use-agents";
import { locale, t } from "@/i18n";
import { Button, Checkbox, Field, Input, Load, Section, Select } from "@/kit";
import { useOwner } from "@/shell/role";
import { SettingTarget } from "./target";

export const backgroundReviewOps = ["agents.background_reviews", "agents.set_background_reviews"] as const;

export function Experiments() {
  const owner = useOwner();
  const supported = useHasAll(backgroundReviewOps);
  if (!owner || !supported) return null;
  return (
    <SettingTarget name="experiments">
      <Section title={t("Background reviews")}>
        <BackgroundReviewSettings />
      </Section>
    </SettingTarget>
  );
}

const topics = ["background_reviews", "providers", "agents", "workspaces"];

export function BackgroundReviewSettings() {
  const ws = useWorkspace();
  const state = useOp("agents.background_reviews", {}, { topics, every: 30_000 });
  return (
    <Load query={state}>
      {(saved) => <Editor key={ws.id + saved.revision} saved={saved} refresh={() => void state.refetch()} />}
    </Load>
  );
}

function cents(value: string) {
  const [dollars, fraction = ""] = value.trim().split(".");
  if (!/^\d{1,4}(\.\d{0,2})?$/.test(value.trim())) return 0;
  return Number(dollars) * 100 + Number(fraction.padEnd(2, "0"));
}

function Editor({ saved, refresh }: { saved: ReviewStatus; refresh: () => void }) {
  const ws = useWorkspace();
  const { team } = useAgents();
  const active = team.filter((a) => a.workspace_id === ws.id && a.state === "active" && !a.hidden);
  const [id, pick] = useState(saved.agent_id ?? "");
  const [amount, setAmount] = useState(saved.daily_limit ? (saved.daily_limit.minor / 100).toFixed(2) : "");
  const [agreed, agree] = useState<string>();
  const [proactive, setProactive] = useState(saved.proactive_messages);
  const viewed = useOp("agents.background_reviews", { agent_id: id }, { enabled: !!id, topics });
  const choice = viewed.isSuccess && !viewed.isFetching ? viewed.data.selection : null;
  const accepted = !!choice && agreed === choice.seen;
  const save = useAction("agents.set_background_reviews");
  const limit = cents(amount);
  const held = new Intl.NumberFormat(locale(), {
    style: "currency",
    currency: "USD",
    minimumFractionDigits: 2,
    maximumFractionDigits: 6,
  }).format(saved.counted_micros / 1_000_000);
  return (
    <div className="grid gap-3 text-sm">
      <p className="text-fg2">
        {t(
          "The primary review agent can summarize idle chats and review finished replies for learning or follow-ups in this workspace. This can send private chat text to the selected AI account.",
        )}
      </p>
      {saved.needs_consent ? (
        <p role="status">{t("Reviews are paused. Check the agent, model and account, then agree again.")}</p>
      ) : (
        <p>{saved.agent_id ? t("Background reviews are on.") : t("Background reviews are off.")}</p>
      )}
      <Select
        label={t("Primary agent for background reviews")}
        value={id}
        onChange={(value) => {
          pick(value);
          agree(undefined);
          setProactive(false);
        }}
        options={[
          { value: "", label: t("Choose an agent") },
          ...active.map((a) => ({ value: a.id, label: agentName(a) })),
        ]}
      />
      {choice ? (
        <p className="text-fg2">
          {t("Account and model · {account} · {model}", { account: choice.provider, model: choice.model })}
        </p>
      ) : id && viewed.isSuccess && !viewed.isFetching ? (
        <p className="text-fg2">
          {t(
            "Assign this agent a connected OpenAI API account and a supported model in the agent’s AI settings.",
          )}
        </p>
      ) : null}
      <Field label={t("Daily spending cap in US dollars")}>
        <Input
          value={amount}
          inputMode="decimal"
          onChange={(e) => {
            setAmount(e.target.value);
            agree(undefined);
          }}
        />
      </Field>
      <p className="text-fg2">
        {t("{amount} used or reserved today. The cap resets at midnight UTC.", { amount: held })}
      </p>
      <Checkbox
        checked={accepted}
        disabled={!choice}
        onChange={(on) => agree(on ? choice?.seen : undefined)}
        label={t("I allow background reviews with this account, model and spending cap.")}
      />
      <Checkbox
        checked={proactive}
        onChange={setProactive}
        label={t("Send me an in-app notice when a follow-up suggestion is ready.")}
      />
      <div className="flex flex-wrap gap-2">
        <Button
          kind="primary"
          busy={save.isPending}
          disabled={!accepted || limit < 1 || limit > 100_000}
          onClick={() => {
            if (!choice || !accepted) return;
            save.mutate(
              {
                previous: saved.revision,
                enable: {
                  agent_id: id,
                  seen: choice.seen,
                  daily_limit: { minor: limit, currency: "USD" },
                  allow_reviews: accepted,
                  proactive_messages: proactive,
                },
              },
              { onSettled: refresh },
            );
          }}
        >
          {t("Allow background reviews")}
        </Button>
        {saved.agent_id && (
          <Button
            disabled={save.isPending}
            onClick={() => save.mutate({ previous: saved.revision }, { onSettled: refresh })}
          >
            {t("Turn off background reviews")}
          </Button>
        )}
      </div>
    </div>
  );
}
