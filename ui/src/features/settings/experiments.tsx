import { useState } from "react";
import { useAction, useHasAll, useOp, useWorkspace } from "@/engine";
import type { Choice, EnableReviews, ReadReviews, ReviewStatus } from "@/contracts";
import { agentName } from "@/features/agents/names";
import { useAgents } from "@/features/agents/use-agents";
import { works } from "@/features/ai/ask";
import { locale, t } from "@/i18n";
import { Button, Checkbox, Field, Input, Load, Section, Select } from "@/kit";
import { useOwner } from "@/shell/role";
import { MemoryReviewAi } from "./memory-review-ai";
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
  const [reserve, setReserve] = useState(String(saved.reserve_percent ?? 0));
  const [agreed, agree] = useState<string>();
  const [delivery, setDelivery] = useState({
    seen: saved.needs_consent ? undefined : saved.selection?.seen,
    notice: saved.proactive_messages,
    chat: saved.suggest_in_chat === true,
  });
  const supportsMemoryAi = saved.memory_ai !== undefined;
  const [automatic, setAutomatic] = useState(saved.memory_ai?.lower_cost === true);
  const [manual, pickManual] = useState<Choice>(
    saved.memory_ai?.lower_cost ? {} : (saved.memory_ai?.choice ?? {}),
  );
  const [scope, pickScope] = useState<Choice>(
    saved.memory_ai?.lower_cost ? (saved.memory_ai.choice ?? {}) : {},
  );
  const memoryAi = automatic ? scope : manual;
  const separate = supportsMemoryAi && !!memoryAi.provider_id;
  const asked: ReadReviews = {
    agent_id: id,
    ...(separate && { memory_ai: memoryAi }),
    ...(automatic && { lower_cost: true }),
  };
  const viewed = useOp("agents.background_reviews", asked, { enabled: !!id, topics });
  const choice = viewed.isSuccess && !viewed.isFetching ? viewed.data.selection : null;
  const viewedMemory = separate && viewed.isSuccess && !viewed.isFetching ? viewed.data.memory_ai : undefined;
  const providers = useOp("providers.list", {}, { enabled: supportsMemoryAi && !!id });
  const preview = viewedMemory?.selection;
  const account = automatic ? providers.data?.find((p) => p.id === scope.provider_id) : undefined;
  const reviewer =
    automatic &&
    (!account ||
      providers.isError ||
      providers.isFetching ||
      !works(account) ||
      preview?.comparison?.provider_id !== account.id ||
      preview.provider !== account.name)
      ? undefined
      : preview;
  // One agreement for everything shown. A change to either account asks again.
  const terms =
    !choice || (automatic && !separate) || (separate && !reviewer)
      ? undefined
      : [choice.seen, reviewer?.seen].join(":");
  const accepted = !!terms && agreed === terms;
  const notice = !!choice && delivery.seen === choice.seen && delivery.notice;
  const inChat = !!choice && delivery.seen === choice.seen && delivery.chat;
  const save = useAction("agents.set_background_reviews");
  const limit = cents(amount);
  const percentage = /^\d{1,3}$/.test(reserve.trim()) ? Number(reserve) : NaN;
  const validReserve = percentage >= 0 && percentage <= 100;
  const remaining = choice?.remaining_percent;
  const supportsReserve = saved.reserve_percent !== undefined;
  const supportsChat = saved.suggest_in_chat !== undefined;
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
      {saved.memory_ai?.needs_consent && !saved.needs_consent && (
        <p role="status">
          {t("Memory reviews are paused. Check their account and model, then agree again.")}
        </p>
      )}
      <Select
        label={t("Primary agent for background reviews")}
        value={id}
        onChange={(value) => {
          pick(value);
          agree(undefined);
          setDelivery({ seen: undefined, notice: false, chat: false });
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
      {supportsMemoryAi && !!id && (
        <MemoryReviewAi
          providers={providers}
          value={memoryAi}
          automatic={automatic}
          onAutomatic={
            saved.memory_ai?.lower_cost === undefined
              ? undefined
              : (on) => {
                  setAutomatic(on);
                  agree(undefined);
                }
          }
          checking={!viewed.isSuccess || viewed.isFetching || (automatic && providers.isFetching)}
          selection={reviewer}
          onChange={(next) => {
            if (automatic) pickScope(next);
            else pickManual(next);
            agree(undefined);
          }}
        />
      )}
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
      {supportsReserve && (
        <>
          <Field label={t("Plan capacity to keep free (%)")}>
            <Input
              value={reserve}
              inputMode="numeric"
              onChange={(e) => {
                setReserve(e.target.value);
                agree(undefined);
              }}
            />
          </Field>
          <p className="text-fg2">
            {t(
              "Enter a whole number from 0 to 100. With a reserve above 0, reviews are skipped if current plan usage is unavailable or capacity is at or below the reserve.",
            )}
          </p>
          {choice && (
            <p className="text-fg2">
              {remaining == null
                ? t("Current plan usage is unavailable for this account.")
                : t("{percent} remaining in the tightest reported plan window.", {
                    percent: new Intl.NumberFormat(locale(), { style: "percent" }).format(remaining / 100),
                  })}
            </p>
          )}
        </>
      )}
      <Checkbox
        checked={accepted}
        disabled={!terms}
        onChange={(on) => agree(on ? terms : undefined)}
        label={
          separate
            ? t("I allow background reviews with the accounts and models shown and this budget.")
            : supportsReserve
              ? t("I allow background reviews with this account, model and budget.")
              : t("I allow background reviews with this account, model and spending cap.")
        }
      />
      <Checkbox
        checked={notice}
        disabled={!choice}
        onChange={(on) => setDelivery({ seen: choice?.seen, notice: on, chat: inChat })}
        label={t("Send me an in-app notice when a follow-up suggestion is ready.")}
      />
      {supportsChat && (
        <>
          <Checkbox
            checked={inChat}
            disabled={!choice}
            onChange={(on) => setDelivery({ seen: choice?.seen, notice, chat: on })}
            label={t(
              "Post review suggestions as agent messages in chats where automatic suggestions are on.",
            )}
          />
          <p className="text-fg2">{t("People who can read the chat can see these messages.")}</p>
        </>
      )}
      <div className="flex flex-wrap gap-2">
        <Button
          kind="primary"
          busy={save.isPending}
          disabled={!accepted || limit < 1 || limit > 100_000 || (supportsReserve && !validReserve)}
          onClick={() => {
            if (!choice || !accepted) return;
            const enable: EnableReviews = {
              agent_id: id,
              seen: choice.seen,
              daily_limit: { minor: limit, currency: "USD" },
              allow_reviews: accepted,
              proactive_messages: notice,
              ...(supportsReserve && { reserve_percent: percentage }),
              ...(supportsChat && { suggest_in_chat: inChat }),
              ...(separate &&
                reviewer && {
                  memory_ai: {
                    choice: memoryAi,
                    seen: reviewer.seen,
                    ...(automatic && { lower_cost: true }),
                  },
                }),
            };
            save.mutate({ previous: saved.revision, enable }, { onSettled: refresh });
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
