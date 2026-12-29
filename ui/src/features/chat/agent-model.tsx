import { Clock3, Cpu } from "lucide-react";
import { useContext, useState } from "react";
import type { Agent, Choice, Conversation, Provider } from "@/contracts";
import { useAction, useOp, useOperations, usePatch } from "@/engine";
import { InstalledPrograms, mightFindProgram } from "@/features/ai/installed-programs";
import { effortWords, ModelPick } from "@/features/ai/model-pick";
import { t } from "@/i18n";
import { Button, Dialog, ErrorNote, Spinner } from "@/kit";
import { useMay, useOwner } from "@/shell/role";
import { NamedChatTools } from "./tool-button";
import { go } from "@/shell/router";

// The engine advertises the complete choice on agents.update.
type AgentWithRoute = Agent & { next_ai?: Choice | null; fallback_ai?: Choice | null };

const pickOf = (a: Agent): Choice => ({
  provider_id: a.provider_id ?? null,
  model: a.model ?? null,
  effort: a.effort ?? null,
});
const same = (a: Choice, b: Choice) =>
  (a.provider_id ?? null) === (b.provider_id ?? null) &&
  (a.model ?? null) === (b.model ?? null) &&
  (a.effort ?? null) === (b.effort ?? null);

function name(pick: Choice, list: Provider[]) {
  const provider = list.find((p) => p.id === pick.provider_id);
  const model = provider?.models.find((m) => (pick.model ? m.id === pick.model : m.is_default));
  return [
    model?.name || pick.model || provider?.name || t("Agent model"),
    pick.effort && t(effortWords[pick.effort]),
  ]
    .filter(Boolean)
    .join(" · ");
}

export function AgentModel({ chat }: { chat: Conversation }) {
  const owner = useOwner();
  const allowed = useMay("agents.update");
  const operations = useOperations();
  const schema = operations.data?.get("agents.update")?.input_schema as
    { properties?: Record<string, unknown> } | undefined;
  const eligible =
    owner &&
    allowed &&
    schema?.properties?.ai &&
    !chat.channel_id &&
    chat.state !== "archived" &&
    (chat.kind === "direct" || chat.kind === "side") &&
    chat.agent_ids.length === 1;
  const { data: agent, error } = useOp(
    "agents.get",
    { id: chat.agent_ids[0] ?? "" },
    {
      enabled: Boolean(eligible),
      topics: ["runs", "providers"],
    },
  );
  if (
    !eligible ||
    error ||
    !agent ||
    agent.id !== chat.agent_ids[0] ||
    agent.workspace_id !== chat.workspace_id ||
    agent.state === "archived"
  )
    return null;
  if (agent.required_ai) return <Shared choice={agent.required_ai} />;
  return <Picker key={agent.id} agent={agent} chat={chat} />;
}

/** The owner's one AI for every agent. It is changed for all of them at once, under Agents. */
function Shared({ choice }: { choice: Choice }) {
  const providers = useOp("providers.list", {});
  const named = useContext(NamedChatTools);
  const label = t("Same AI for every agent");
  const shown = name(choice, providers.data ?? []);
  return (
    <Button
      kind="ghost"
      icon={Cpu}
      aria-label={[label, shown, t("Change it under Agents")].join(" · ")}
      title={[label, shown].join(" · ")}
      className={named ? undefined : "w-8 px-0! touch:w-10"}
      onClick={() => go("/agents")}
    >
      {named && label}
    </Button>
  );
}

function Picker({ agent, chat }: { agent: AgentWithRoute; chat: Conversation }) {
  const [draft, edit] = useState<{ previous: Choice; value: Choice }>();
  const providers = useOp("providers.list", {});
  const defaults = useOp("providers.choices", {}).data?.default;
  const all = providers.data ?? [];
  const list = all
    .filter((p) => p.connected && p.state === "ready" && p.works_here !== false)
    .map((p) =>
      p.id === defaults?.provider_id && defaults.model
        ? { ...p, models: p.models.map((m) => ({ ...m, is_default: m.id === defaults.model })) }
        : p,
    );
  const usual = defaults ?? { provider_id: list.find((p) => p.default)?.id };
  const current = pickOf(agent);
  const saved = agent.next_ai ?? current;
  const selected = saved.provider_id ? saved : usual;
  const active = chat.active.find((r) => r.agent_id === agent.id && r.state === "working");
  const { data: run, error } = useOp("runs.get", { id: active?.id ?? "" }, { enabled: Boolean(active) });
  const running =
    active &&
    !error &&
    run?.id === active.id &&
    run.workspace_id === chat.workspace_id &&
    run.conversation_id === chat.id &&
    run.agent_id === agent.id
      ? run.choice
      : undefined;
  const patch = usePatch();
  const save = useAction("agents.update", { quiet: true });
  const value = draft?.value;
  const provider = list.find((p) => p.id === value?.provider_id);
  const model = provider?.models.find((m) => (value?.model ? m.id === value.model : m.is_default));
  const valid =
    provider && (!value?.model || model) && (!value?.effort || model?.efforts?.includes(value.effort));
  const stale = draft && !same(saved, draft.previous);
  const named = useContext(NamedChatTools);
  const label = t("Agent model");
  const effective = agent.fallback_ai ?? (current.provider_id ? current : usual);
  const shown = name(effective, list);
  const description = effective.provider_id ? t("Agent model · {model}", { model: shown }) : label;
  const backup = agent.fallback_ai && t("Backup in use · {model}", { model: shown });
  const after = agent.next_ai && t("After the running turn · {model}", { model: name(agent.next_ai, list) });
  const apply = () => {
    if (!draft || !valid || stale) return;
    const input = { id: agent.id, ai: draft.value, expected_ai: draft.previous };
    save.mutate(input, {
      onSuccess: (updated) => {
        const next: AgentWithRoute = updated;
        patch("agents.get", { id: agent.id }, (a: AgentWithRoute) =>
          same(a.next_ai ?? pickOf(a), draft.previous)
            ? {
                ...a,
                ...pickOf(updated),
                next_ai: next.next_ai,
                fallback_ai: same(pickOf(a), pickOf(updated)) ? a.fallback_ai : null,
              }
            : a,
        );
        edit(undefined);
      },
    });
  };
  return (
    <>
      <Button
        kind="ghost"
        icon={Cpu}
        aria-label={[description, backup, after].filter(Boolean).join(" · ")}
        title={[backup ?? description, after].filter(Boolean).join(" · ")}
        className={named ? undefined : after ? "px-1!" : "w-8 px-0! touch:w-10"}
        onClick={() => {
          save.reset();
          edit({ previous: saved, value: selected });
          if (all.some(mightFindProgram)) void providers.refetch({ cancelRefetch: false });
        }}
      >
        {named && label}
        {after && <Clock3 aria-hidden size={14} className="shrink-0" />}
      </Button>
      {draft && (
        <Dialog
          open
          title={label}
          onOpenChange={(open) => {
            if (!open && !save.isPending) edit(undefined);
          }}
          actions={
            <>
              <Button kind="ghost" disabled={save.isPending} onClick={() => edit(undefined)}>
                {t("Cancel")}
              </Button>
              <Button
                kind="primary"
                busy={save.isPending}
                disabled={!valid || !!stale || same(selected, draft.value)}
                onClick={apply}
              >
                {t("Save agent model")}
              </Button>
            </>
          }
        >
          <div className="flex flex-col gap-3">
            {active && (
              <p className="text-sm text-fg2">
                {t(
                  "The running turn keeps its model and thinking level. New turns that follow the agent use this choice.",
                )}
              </p>
            )}
            {running?.provider_id && (
              <p className="text-sm">{t("Running now · {model}", { model: name(running, list) })}</p>
            )}
            {after && <p className="text-sm">{after}</p>}
            {backup && <p className="text-sm">{backup}</p>}
            {(chat.choice || chat.next_ai) && (
              <p className="text-sm text-fg2">{t("This chat has its own AI choice.")}</p>
            )}
            {providers.isLoading ? (
              <Spinner label={t("Loading")} />
            ) : providers.error ? (
              <ErrorNote error={providers.error} onRetry={() => void providers.refetch()} />
            ) : (
              <ModelPick
                list={list}
                value={draft.value}
                onChange={(value) => {
                  save.reset();
                  edit({ ...draft, value });
                }}
              />
            )}
            {!providers.error && <InstalledPrograms list={all} />}
            {stale && (
              <p role="alert">
                {t("The AI changed in another window. Reopen this picker to review the latest choice.")}
              </p>
            )}
            {save.error && <ErrorNote error={save.error} />}
          </div>
        </Dialog>
      )}
    </>
  );
}
