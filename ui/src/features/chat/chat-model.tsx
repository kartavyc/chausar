import { ChevronDown, Cpu } from "lucide-react";
import { useState } from "react";
import type { Choice, Effort } from "@/contracts";
import { type Agent, type Conversation, type Provider, useAction, useHas, useOp, usePatch } from "@/engine";
import { backupRoute } from "@/features/ai/backups";
import { ModelPick } from "@/features/ai/model-pick";
import { PlanChoice } from "@/features/ai/plan-choice";
import { agentName } from "@/features/agents/names";
import { t } from "@/i18n";
import { Button, Dialog, ErrorNote, Spinner } from "@/kit";
import { useMay, useOwner } from "@/shell/role";
import { Link } from "@/shell/router";

const effortWords: Record<Effort, string> = {
  minimal: "Hardly any",
  low: "A little",
  medium: "Normal",
  high: "A lot",
  max: "As much as it can",
};
const available = (p: Provider) => p.connected && p.state === "ready" && p.works_here !== false;
const same = (a: Choice | null, b: Choice | null) =>
  (a?.provider_id ?? null) === (b?.provider_id ?? null) &&
  (a?.model ?? null) === (b?.model ?? null) &&
  (a?.effort ?? null) === (b?.effort ?? null);

/** The preference for the next reply. Never use this as evidence of which model replied. */
function describe(want: Choice, usual: Choice | undefined, providers: Provider[], compact = false) {
  const id = want.provider_id ?? usual?.provider_id;
  if (!id) return t("Agent settings");
  const p = providers.find((p) => p.id === id);
  const inherits = id === usual?.provider_id ? usual : undefined;
  const model = want.model ?? inherits?.model;
  const effort =
    want.effort ?? (want.model == null || want.model === inherits?.model ? inherits?.effort : undefined);
  const selected = p?.models.find((m) => (model ? m.id === model : m.is_default));
  const name = selected?.name || selected?.id || model;
  return [
    p?.name || id,
    model || (compact && name)
      ? name
      : name
        ? t("{model} (provider default)", { model: name })
        : t("Provider default"),
    effort && t("Thinking · {level}", { level: t(effortWords[effort]) }),
    p && !available(p) && t("Unavailable"),
  ]
    .filter(Boolean)
    .join(" · ");
}

type Props = {
  conversation?: Conversation;
  team: Agent[];
  readOnly?: boolean;
  disabled?: boolean;
  choice?: Choice | null;
  onChoose?: (choice: Choice | null) => void;
};

export function ChatModel({ conversation: c, team, readOnly, disabled, choice, onChoose }: Props) {
  const owner = useOwner();
  const canList = useMay("providers.list");
  const canDefaults = useMay("providers.choices");
  const supported = useHas("conversations.choose_ai");
  const providers = useOp("providers.list", {}, { enabled: canList });
  const choices = useOp("providers.choices", {}, { enabled: canDefaults, topics: ["providers"] });
  const [open, show] = useState(false);
  const [previous, remember] = useState<Choice | null>(null);
  const [value, pick] = useState<Choice>({});
  const save = useAction("conversations.choose_ai", { quiet: true });
  const patch = usePatch();
  if (c?.kind === "work") return null;
  const list = providers.data ?? [];
  const usual = choices.data?.default ?? list.find((p) => p.default && p.connected);
  const defaults: Choice | undefined = usual && "id" in usual ? { provider_id: usual.id } : usual;
  const selected = (c ? c.choice : choice) ?? null;
  const label = (agent: Agent) => describe(selected ?? agent, defaults, list);
  const names = Array.from(new Set(team.map(label)));
  const current =
    names.length === 1 ? names[0]! : selected ? describe(selected, defaults, list) : t("Agent settings");
  const locked = Boolean(c && (c.active.length || c.queued));
  const read = readOnly || !owner || !supported || (!c && !onChoose) || c?.state === "archived";
  const ready = list.filter(available).map((p) => {
    // For the workspace's chosen provider, its saved model overrides the catalogue default.
    if (p.id !== defaults?.provider_id || !defaults.model) return p;
    return { ...p, models: p.models.map((m) => ({ ...m, is_default: m.id === defaults.model })) };
  });
  const provider = ready.find((p) => p.id === value.provider_id);
  const model = provider?.models.find((m) => (value.model ? m.id === value.model : m.is_default));
  const valid =
    !value.provider_id ||
    Boolean(provider && (!value.model || model) && (!value.effort || model?.efforts?.includes(value.effort)));
  const stale = !same(previous, selected);
  const chosen = value.provider_id ? value : null;
  const changed = !same(previous, chosen);
  const canSave = !read && !locked && !disabled && !stale && changed && valid && !save.isPending;
  const apply = () => {
    if (!canSave) return;
    if (!c) {
      onChoose?.(chosen);
      show(false);
      return;
    }
    save.mutate(
      { id: c.id, choice: chosen, previous },
      {
        onSuccess: (updated) => {
          patch("conversations.get", { id: c.id }, (cached) => ({ ...cached, choice: updated.choice }));
          show(false);
        },
      },
    );
  };
  // Keep the default qualifier in the full description and the dialog, while
  // leaving the resolved provider and model in view alongside workspace access.
  const short = c && team.length === 1 ? describe(selected ?? team[0]!, defaults, list, true) : current;
  const title = t("AI for this chat");
  return (
    <>
      <button
        type="button"
        aria-label={[current, title].join(" · ")}
        title={current}
        aria-haspopup="dialog"
        disabled={disabled}
        className="inline-flex min-w-0 max-w-full items-center gap-1.5 rounded-md px-2 py-1 text-sm text-fg2 hover:bg-hover hover:text-fg touch:min-h-10"
        onClick={() => {
          remember(selected);
          pick(selected ?? {});
          save.reset();
          show(true);
        }}
      >
        <Cpu size={14} className="shrink-0" aria-hidden />
        <span className="truncate">{short}</span>
        <ChevronDown size={13} className="shrink-0" aria-hidden />
      </button>
      {open && (
        <Dialog
          open
          title={title}
          onOpenChange={(v) => {
            if (!save.isPending) show(v);
          }}
          actions={
            !read &&
            !locked && (
              <>
                <Button kind="ghost" disabled={save.isPending} onClick={() => show(false)}>
                  {t("Cancel")}
                </Button>
                <Button kind="primary" busy={save.isPending} disabled={!canSave} onClick={apply}>
                  {t("Use for this chat")}
                </Button>
              </>
            )
          }
        >
          <div className="flex flex-col gap-4">
            <section className="rounded-md bg-hover p-3 text-sm">
              <h3 className="mb-1 font-medium">
                {selected ? t("Chat choice") : t("Following agent settings")}
              </h3>
              {names.length > 1 ? (
                team.map((a) => (
                  <p className="wrap-anywhere" key={a.id}>
                    {agentName(a)} · {label(a)}
                  </p>
                ))
              ) : (
                <p className="wrap-anywhere">{current}</p>
              )}
              {owner &&
                team.map((a) => {
                  const primary = selected?.provider_id ?? a.provider_id ?? defaults?.provider_id;
                  const order = backupRoute(list, primary, [
                    ...(a.fallbacks ?? []),
                    ...(choices.data?.fallback ?? []),
                  ]);
                  if (!a.wait_for_ai && !order) return null;
                  return (
                    <p key={a.id} className="mt-2 text-fg2 wrap-anywhere">
                      {a.wait_for_ai
                        ? t("{name} will not switch accounts automatically.", { name: agentName(a) })
                        : t("{name} may use these backups · {order}", { name: agentName(a), order })}
                    </p>
                  );
                })}
            </section>
            <p className="text-sm text-fg2">
              {t(
                "This choice applies to every agent in this chat. Each agent keeps its backup settings. Replies show which model answered when available.",
              )}
            </p>
            {owner && canList && !providers.error && (
              <PlanChoice
                accounts={ready}
                selected={
                  value.provider_id ??
                  (team.length <= 1 ? (team[0]?.provider_id ?? defaults?.provider_id) : undefined)
                }
                pick={
                  read || locked || stale || disabled || save.isPending
                    ? undefined
                    : (id) => {
                        save.reset();
                        pick({ provider_id: id });
                      }
                }
              />
            )}
            {locked && (
              <p role="status">
                {t("Wait until this chat has no work running or queued before changing its AI.")}
              </p>
            )}
            {!owner && <p>{t("Only the owner can change this chat’s AI.")}</p>}
            {!read && !locked && (
              <>
                {providers.isLoading ? (
                  <Spinner label={t("Loading")} />
                ) : providers.error ? (
                  <ErrorNote error={providers.error} onRetry={() => void providers.refetch()} />
                ) : (
                  <>
                    {(ready.length > 0 || selected) && (
                      <ModelPick
                        value={valid ? value : {}}
                        usual={t("Agent settings")}
                        list={ready}
                        onChange={(v) => {
                          save.reset();
                          pick(v);
                        }}
                      />
                    )}
                    {provider?.note && <p className="text-sm text-fg2">{t(provider.note)}</p>}
                    {!valid && (
                      <p role="alert">
                        {t("That AI or model is unavailable. Choose another or return to agent settings.")}
                      </p>
                    )}
                    {selected && value.provider_id && (
                      <Button
                        size="sm"
                        className="self-start"
                        onClick={() => {
                          pick({});
                          save.reset();
                        }}
                      >
                        {t("Return to agent settings")}
                      </Button>
                    )}
                    {!ready.length && (
                      <p className="text-sm">
                        {t("No connected AI is ready for this workspace.")}{" "}
                        <Link className="underline" to="/settings/ai">
                          {t("AI settings")}
                        </Link>
                      </p>
                    )}
                  </>
                )}
                {stale && (
                  <p role="alert">
                    {t("The AI changed in another window. Reopen this picker to review the latest choice.")}
                  </p>
                )}
                {save.error && <ErrorNote error={save.error} />}
              </>
            )}
          </div>
        </Dialog>
      )}
    </>
  );
}
