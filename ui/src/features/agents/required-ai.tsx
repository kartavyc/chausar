import { ChevronRight, Cpu } from "lucide-react";
import { useState } from "react";
import type { Choice } from "@/contracts";
import { type Provider, useAction, useHasAll, useOp, useWorkspace } from "@/engine";
import { works } from "@/features/ai/ask";
import { ModelPick, effortWords } from "@/features/ai/model-pick";
import { sameAi } from "@/features/ai/required";
import { useProviders } from "@/features/ai/use-providers";
import { t } from "@/i18n";
import { Button, Dialog, ErrorNote, Section, Waiting, toast } from "@/kit";
import { useOwner } from "@/shell/role";
import { Link } from "@/shell/router";

export function describeAi(pick: Choice, list: Provider[]) {
  const p = list.find((x) => x.id === pick.provider_id);
  const model = p?.models.find((m) => m.id === pick.model);
  return [
    p?.name || pick.provider_id || t("Unavailable"),
    model?.name || pick.model,
    pick.effort && t("Thinking · {level}", { level: t(effortWords[pick.effort]) }),
  ]
    .filter(Boolean)
    .join(" · ");
}

/** Whether this exact account, model and thinking level can be used here now. */
export function usableAi(pick: Choice, list: Provider[]) {
  const model = list
    .find((p) => works(p) && p.id === pick.provider_id)
    ?.models.find((m) => m.id === pick.model);
  return !!model && (!pick.effort || !!model.efforts?.includes(pick.effort));
}

/** Everyone is held to one model, so it is named here and never left to the account's usual one. */
export function namedModel(pick: Choice, list: Provider[], usual?: Choice | null): Choice {
  if (!pick.provider_id || pick.model) return pick;
  const models = list.find((p) => p.id === pick.provider_id)?.models ?? [];
  const wanted = usual?.provider_id === pick.provider_id ? usual?.model : null;
  const model = models.find((m) => m.id === wanted) ?? models.find((m) => m.is_default);
  return { ...pick, model: model?.id ?? null };
}

/** In place of a choice that is kept but not used while every agent has the same AI. */
export function SharedAi({ title, choice }: { title: string; choice: Choice }) {
  const { list } = useProviders();
  const owner = useOwner();
  return (
    <Section title={title}>
      <p className="font-medium wrap-anywhere">{describeAi(choice, list)}</p>
      <p className="text-sm text-fg2">
        {t("The owner chose one AI for every agent in this workspace. Backups are not used.")}{" "}
        {owner && (
          <Link className="underline" to="/agents">
            {t("Change it under Agents")}
          </Link>
        )}
      </p>
    </Section>
  );
}

/** The owner's choice of one AI for every agent, on the team's page. */
export function RequiredAi() {
  const available = useHasAll(["agents.required_ai", "agents.require_ai"]);
  const query = useOp("agents.required_ai", {}, { enabled: available, topics: ["workspaces"] });
  const { list } = useProviders();
  const ws = useWorkspace();
  const [open, show] = useState(false);
  if (!available) return null;
  if (query.error) return <ErrorNote error={query.error} onRetry={() => void query.refetch()} />;
  if (!query.data) return null;
  const rule = query.data.choice ?? null;
  return (
    <>
      <button
        type="button"
        onClick={() => show(true)}
        className="mb-3 flex w-full items-center gap-3 rounded-lg border border-line bg-surface p-3 text-left hover:bg-hover"
      >
        <Cpu size={18} aria-hidden className="shrink-0 text-fg2" />
        <span className="min-w-0 flex-1">
          <span className="block font-medium">{t("One AI for every agent")}</span>
          <span className="block text-sm text-fg2 wrap-anywhere">
            {rule ? describeAi(rule, list) : t("Off. Each agent uses its own AI.")}
          </span>
        </span>
        <ChevronRight size={16} aria-hidden className="shrink-0 text-mute" />
      </button>
      {open && <Edit key={ws.id} saved={rule} close={() => show(false)} />}
    </>
  );
}

function Edit({ saved, close }: { saved: Choice | null; close: () => void }) {
  const { name } = useWorkspace();
  const { query, list } = useProviders();
  const usual = useOp("providers.choices", {}, { topics: ["providers"] }).data?.default;
  // What the owner saw on opening. Another window may change it meanwhile.
  const [previous] = useState(saved);
  const [value, change] = useState<Choice>(saved ?? {});
  const save = useAction("agents.require_ai", {
    quiet: true,
    onSuccess: (r) => {
      toast(r.choice ? t("Every agent now uses this AI") : t("Each agent uses its own AI again"));
      close();
    },
  });
  const ready = list.filter(works);
  const usable = usableAi(value, list);
  const stale = !save.isPending && !sameAi(previous, saved);
  const send = (choice: Choice | null) => save.mutate({ previous, choice });
  return (
    <Dialog
      open
      title={t("One AI for every agent")}
      onOpenChange={(v) => !v && !save.isPending && close()}
      actions={
        <>
          <Button kind="ghost" disabled={save.isPending} onClick={close}>
            {t("Cancel")}
          </Button>
          <Button
            kind="primary"
            busy={save.isPending}
            disabled={!usable || stale || sameAi(previous, value)}
            onClick={() => send(value)}
          >
            {t("Use for every agent")}
          </Button>
        </>
      }
    >
      <div className="flex flex-col gap-4">
        <p className="text-sm text-fg2 wrap-anywhere">
          {t(
            "Every agent in {workspace} will use this account and model, including agents you add later. Choices made for a chat, a routine or one agent are kept but not used.",
            { workspace: name },
          )}
        </p>
        {query.error ? (
          <ErrorNote error={query.error} onRetry={() => void query.refetch()} />
        ) : query.isLoading ? (
          <Waiting />
        ) : ready.length ? (
          <ModelPick
            value={value}
            list={ready}
            onChange={(v) => {
              save.reset();
              change(namedModel(v, ready, usual));
            }}
          />
        ) : (
          <p className="text-sm">
            {t("No connected AI is ready for this workspace.")}{" "}
            <Link className="underline" to="/settings/ai">
              {t("AI settings")}
            </Link>
          </p>
        )}
        {!query.isLoading && !query.error && value.provider_id != null && !usable && (
          <p role="alert" className="text-sm">
            {value.model || !ready.some((p) => p.id === value.provider_id)
              ? t("That AI or model is unavailable. Choose another, or let each agent use its own.")
              : t("Choose one of this account’s models.")}
          </p>
        )}
        <p className="text-sm text-fg2">
          {t(
            "Backups are not used. If this AI reaches a limit or is not available, work waits. A reply already being written finishes on the AI it started with.",
          )}
        </p>
        {previous && (
          <div className="border-t border-line pt-4">
            <Button size="sm" disabled={save.isPending || stale} onClick={() => send(null)}>
              {t("Let each agent use its own AI")}
            </Button>
          </div>
        )}
        {stale && (
          <p role="alert" className="text-sm">
            {t("The AI changed in another window. Reopen this picker to review the latest choice.")}
          </p>
        )}
        {save.error && <ErrorNote error={save.error} />}
      </div>
    </Dialog>
  );
}
