import { useId, useState } from "react";
import { useQueryClient } from "@tanstack/react-query";
import { RefreshCw } from "lucide-react";
import { type Provider, useOp, useAction } from "@/engine";
import type { LocalPick, ModelInfo } from "@/contracts";
import { Button, Dialog, ErrorNote, SearchField, toast } from "@/kit";
import { t } from "@/i18n";
import { ArrangeModels, capabilities, useModelList } from "./model-list";

export const isModelServer = (p: Provider) =>
  !p.custom && p.kind === "local" && (p.id === "ollama" || p.id === "lmstudio");

/** Keep the exact offer the owner saw. Never repair an outdated choice by
 * changing the server, model, or default behind the confirmation button. */
export function LocalModels({
  p,
  close,
  ready,
}: {
  p: Provider;
  close: () => void;
  ready: (now: Provider) => void;
}) {
  const prefix = useId();
  const client = useQueryClient();
  const choices = useOp("providers.choices", {}, { topics: ["providers"] });
  const list = useOp("providers.list", {});
  const [q, search] = useState("");
  const [chosen, select] = useState<LocalPick>();
  const [limit, show] = useState(40);
  const address = p.base_url || (p.id === "ollama" ? "http://127.0.0.1:11434" : "http://127.0.0.1:1234");
  const only = list.data?.find((x) => x.default)?.id;
  const previous = choices.data?.default ?? (only ? { provider_id: only } : null);
  const offer = (m: ModelInfo): LocalPick => ({
    id: p.id,
    address,
    connected: p.connected,
    model: m.id,
    revision: m.hosted?.revision ?? "",
    previous,
  });
  const choose = useAction("providers.choose_local", {
    quiet: true,
    onSuccess: (now, input) => {
      void client.invalidateQueries({ queryKey: ["providers.list"] });
      void client.invalidateQueries({ queryKey: ["providers.choices"] });
      toast(t("{model} answered and is now the usual model.", { model: input.model }));
      ready(now);
    },
  });
  const refresh = useAction("providers.detect", {
    quiet: true,
    onSuccess: () => {
      void client.invalidateQueries({ queryKey: ["providers.list"] });
      void client.invalidateQueries({ queryKey: ["providers.choices"] });
    },
  });
  const busy = choose.isPending || refresh.isPending;
  const found = p.models.find((m) => m.id === chosen?.model);
  const changed = chosen && (!found || JSON.stringify(chosen) !== JSON.stringify(offer(found)));
  const models = useModelList(p, chosen?.model ?? (previous?.provider_id === p.id ? previous.model : null));
  const visible = models.filter((m) =>
    [m.id, m.name].some((x) => x.toLowerCase().includes(q.trim().toLowerCase())),
  );
  const error = choose.error ?? refresh.error ?? choices.error ?? list.error;
  return (
    <Dialog
      open
      title={t("Choose a model from {name}", { name: p.name })}
      onOpenChange={(open) => {
        if (!open && !busy) close();
      }}
      actions={
        <>
          <Button disabled={busy} onClick={close}>
            {t("Cancel")}
          </Button>
          <Button
            kind="primary"
            busy={choose.isPending}
            disabled={!chosen || !!changed || !!error || refresh.isPending || !list.data || !choices.data}
            onClick={() => {
              if (chosen && !changed && !busy && !error) choose.mutate(chosen);
            }}
          >
            {choose.isPending ? t("Asking it one short question") : t("Test and use by default")}
          </Button>
        </>
      }
    >
      <div className="flex flex-col gap-3">
        <div className="flex items-center justify-between gap-3">
          <span className="text-sm text-mute wrap-anywhere">{address}</span>
          <Button
            size="sm"
            icon={RefreshCw}
            disabled={choose.isPending}
            busy={refresh.isPending}
            onClick={() => {
              select(undefined);
              choose.reset();
              refresh.mutate({ id: p.id });
            }}
          >
            {t("Refresh list")}
          </Button>
        </div>
        <div className="flex items-center gap-2">
          <div className="min-w-0 flex-1">
            <SearchField
              value={q}
              onChange={(value) => {
                search(value);
                show(40);
                select(undefined);
              }}
              aria-label={t("Find a model by name or ID")}
              placeholder={t("Find a model by name or ID")}
            />
          </div>
          {p.connected && p.models.length > 0 && <ArrangeModels p={p} inline />}
        </div>
        <fieldset
          disabled={busy || !choices.data || !list.data}
          className="max-h-[36dvh] min-w-0 overflow-y-auto rounded-xl border border-line divide-y divide-line"
        >
          <legend className="sr-only">{t("Choose a model")}</legend>
          {visible.slice(0, limit).map((m, i) => {
            const selected = !changed && chosen?.model === m.id;
            return (
              <label
                key={m.id + i}
                htmlFor={prefix + i}
                aria-labelledby={prefix + "-name-" + i}
                className={`flex cursor-pointer items-start gap-3 p-3 ${selected ? "bg-accent/10" : "hover:bg-fg/5"}`}
              >
                <input
                  id={prefix + i}
                  type="radio"
                  className="mt-1 shrink-0 accent-accent"
                  name="server-model"
                  value={m.id}
                  disabled={!m.hosted?.revision}
                  checked={selected}
                  onChange={() => {
                    select(offer(m));
                    choose.reset();
                  }}
                />
                <span id={prefix + "-name-" + i} className="min-w-0 text-sm wrap-anywhere">
                  <span className="block font-medium">
                    {m.name}
                    {m.name !== m.id && <span className="ml-2 text-mute">{m.id}</span>}
                  </span>
                  <span className="block text-fg2">
                    {m.hosted ? capabilities(m) : t("Refresh to check this model")}
                  </span>
                </span>
              </label>
            );
          })}
          {!visible.length && (
            <p role="status" className="p-3 text-sm text-mute">
              {p.models.length
                ? t("No models match your search.")
                : t("{name} has no models yet.", { name: p.name })}
            </p>
          )}
          {visible.length > limit && (
            <Button kind="ghost" onClick={() => show(limit + 40)}>
              {t("Show more models")}
            </Button>
          )}
        </fieldset>
        {changed && (
          <p role="alert" className="text-sm text-fail">
            {t("The list or your usual AI changed. Choose again.")}
          </p>
        )}
        {error && <ErrorNote error={error} />}
        {chosen && !changed && (
          <p className="text-sm wrap-anywhere">
            {t("Use {model} across workspaces for agents without their own choice.", { model: chosen.model })}
          </p>
        )}
        <p className="text-sm text-mute">
          {t(
            "One short test, without your chats or files. The server may load the model, send the test online or charge for it.",
          )}
        </p>
      </div>
    </Dialog>
  );
}
