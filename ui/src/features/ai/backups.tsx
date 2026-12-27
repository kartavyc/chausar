import { ArrowDown, ArrowUp, X } from "lucide-react";
import { useState } from "react";
import type { Choice } from "@/contracts";
import { type Provider, useAction, useOperations } from "@/engine";
import { Button, Dialog, ErrorNote, IconButton } from "@/kit";
import { t } from "@/i18n";
import { works } from "./ask";
import { ModelPick } from "./model-pick";

export function useSwitchSettings() {
  const operations = useOperations();
  const schema = operations.data?.get("agents.update")?.input_schema as
    { properties?: Record<string, unknown> } | undefined;
  return !!schema?.properties?.wait_for_ai;
}

const name = (list: Provider[], c: Choice) => {
  const p = list.find((x) => x.id === c.provider_id);
  const model = p?.models.find((x) => x.id === c.model);
  return [p?.name ?? t("Unavailable"), model?.name || c.model, c.effort].filter(Boolean).join(" · ");
};

/** Keep blocked accounts visible in settings without offering them to other workspaces. */
export function BackupSummary({ list, choices }: { list: Provider[]; choices: Choice[] }) {
  return (
    <ol className="list-inside list-decimal text-sm text-fg2">
      {choices.map((c, i) => {
        const p = list.find((x) => x.id === c.provider_id);
        return (
          <li className="wrap-anywhere py-0.5" key={i}>
            {name(list, c)}
            {p && !works(p) && <span className="ml-2 text-mute">{t("Skipped here")}</span>}
          </li>
        );
      })}
    </ol>
  );
}

/** Actual eligible accounts in execution order. Never label a fallback as the one that answered. */
export function backupRoute(list: Provider[], primary: string | null | undefined, choices: Choice[]) {
  const seen = new Set([primary]);
  return choices
    .flatMap((c) => {
      const p = list.find((x) => x.id === c.provider_id);
      if (!p || !works(p) || seen.has(p.id)) return [];
      seen.add(p.id);
      return [name(list, c)];
    })
    .join(" → ");
}

export function Backups({
  list,
  saved,
  primary,
}: {
  list: Provider[];
  saved: Choice[];
  primary?: string | null;
}) {
  const [original, setOriginal] = useState<Choice[] | null>(null);
  const [draft, change] = useState<Choice[]>([]);
  const [pick, choose] = useState<Choice>({});
  const save = useAction("providers.set_fallback", { quiet: true, onSuccess: () => setOriginal(null) });
  const available = list.filter(
    (p) => works(p) && p.id !== primary && !draft.some((c) => c.provider_id === p.id),
  );
  const move = (i: number, delta: number) => {
    const next = draft.slice();
    next.splice(i + delta, 0, ...next.splice(i, 1));
    change(next);
  };
  const stale = JSON.stringify(original) !== JSON.stringify(saved);
  const unchanged = JSON.stringify(original) === JSON.stringify(draft);
  return (
    <div className="flex flex-col gap-2">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <span className="text-sm font-medium">{t("Backup accounts")}</span>
        <Button
          size="sm"
          onClick={() => {
            setOriginal(saved);
            change(saved);
            choose({});
            save.reset();
          }}
        >
          {t("Edit backups")}
        </Button>
      </div>
      {saved.length ? (
        <BackupSummary choices={saved} list={list} />
      ) : (
        <p className="text-sm text-mute">{t("No shared backups. Agents may have their own list.")}</p>
      )}
      {original && (
        <Dialog
          open
          title={t("Backup accounts")}
          width="sm"
          onOpenChange={(open) => {
            if (!open && !save.isPending) setOriginal(null);
          }}
          actions={
            <>
              <Button disabled={save.isPending} onClick={() => setOriginal(null)}>
                {t("Cancel")}
              </Button>
              <Button
                kind="primary"
                busy={save.isPending}
                disabled={stale || unchanged || !!pick.provider_id}
                onClick={() =>
                  save.mutate({
                    previous: original,
                    providers: draft.map((c) => ({ id: c.provider_id!, model: c.model, effort: c.effort })),
                  })
                }
              >
                {t("Save backups")}
              </Button>
            </>
          }
        >
          <div className="flex flex-col gap-4">
            <p className="text-sm text-fg2">
              {t(
                "Applies across workspaces. If the first AI cannot answer, Chausar tries the agent’s own backups, then this list in order. Only accounts allowed in that workspace can receive the conversation. Charges may apply.",
              )}
            </p>
            {draft.length === 0 ? (
              <p className="rounded-lg bg-hover p-3 text-sm">
                {t("No shared backups. Agents may have their own list.")}
              </p>
            ) : (
              <ol className="divide-y divide-line rounded-lg border border-line">
                {draft.map((c, i) => {
                  const label = name(list, c);
                  return (
                    <li key={c.provider_id} className="flex items-center gap-2 px-2 py-2">
                      <span aria-hidden className="nums text-mute">
                        {i + 1}
                      </span>
                      <span className="min-w-0 flex-1 wrap-anywhere text-sm">{label}</span>
                      <div className="flex">
                        <IconButton
                          icon={ArrowUp}
                          label={t("Move {name} up", { name: label })}
                          disabled={i === 0 || save.isPending}
                          onClick={() => move(i, -1)}
                        />
                        <IconButton
                          icon={ArrowDown}
                          label={t("Move {name} down", { name: label })}
                          disabled={i === draft.length - 1 || save.isPending}
                          onClick={() => move(i, 1)}
                        />
                        <IconButton
                          icon={X}
                          label={t("Remove {name}", { name: label })}
                          disabled={save.isPending}
                          onClick={() => change(draft.filter((_, j) => i !== j))}
                        />
                      </div>
                    </li>
                  );
                })}
              </ol>
            )}
            {available.length > 0 && (
              <div className="flex flex-col gap-3">
                <ModelPick
                  list={available}
                  value={pick}
                  onChange={choose}
                  usual={t("Choose another account")}
                />
                <Button
                  className="self-start"
                  disabled={!available.some((p) => p.id === pick.provider_id) || save.isPending}
                  onClick={() => {
                    change([...draft, pick]);
                    choose({});
                  }}
                >
                  {t("Add backup")}
                </Button>
              </div>
            )}
            {stale && <p role="alert">{t("Backups changed elsewhere. Close and reopen this list.")}</p>}
            {save.error && <ErrorNote error={save.error} />}
          </div>
        </Dialog>
      )}
    </div>
  );
}
