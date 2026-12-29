import { ArrowDown, ArrowUp, X } from "lucide-react";
import { useState } from "react";
import type { Choice, Choices } from "@/contracts";
import { type Provider, useAction, useOperations } from "@/engine";
import { Button, Checkbox, Dialog, ErrorNote, IconButton } from "@/kit";
import { t } from "@/i18n";
import { works } from "./ask";
import { effortWords, ModelPick } from "./model-pick";

export function useSwitchSettings() {
  const operations = useOperations();
  const schema = operations.data?.get("agents.update")?.input_schema as
    { properties?: Record<string, unknown> } | undefined;
  return !!schema?.properties?.wait_for_ai;
}

const name = (list: Provider[], c: Choice) => {
  const p = list.find((x) => x.id === c.provider_id);
  const model = p?.models.find((x) => x.id === c.model);
  return [p?.name ?? t("Unavailable"), model?.name || c.model, c.effort && t(effortWords[c.effort])]
    .filter(Boolean)
    .join(" · ");
};

function eligible(p: Provider | undefined, c: Choice) {
  if (!p || !works(p)) return false;
  const model = p.models.find((m) => (c.model ? m.id === c.model : m.is_default));
  return (!c.model || !!model) && (!c.effort || !!model?.efforts?.includes(c.effort));
}

function Recipient({ list, choice }: { list: Provider[]; choice: Choice }) {
  const p = list.find((item) => item.id === choice.provider_id);
  const url = p?.base_url && URL.canParse(p.base_url) ? new URL(p.base_url) : null;
  const origin = url && ["http:", "https:"].includes(url.protocol) ? url.origin : null;
  const model = p?.models.find((m) => m.id === choice.model);
  const details = [
    p?.account,
    origin,
    ...(p?.hosts ?? []),
    choice.model ? model?.name && model.name !== choice.model && choice.model : t("Its usual one"),
  ].filter(Boolean);
  return (
    <>
      <span>{name(list, choice)}</span>
      {!eligible(p, choice) && <span className="ml-2 text-mute">{t("Skipped here")}</span>}
      {details.length > 0 && <span className="block text-xs text-fg2">{details.join(" · ")}</span>}
    </>
  );
}

/** Keep blocked accounts visible in settings without offering them to other workspaces. */
export function BackupSummary({ list, choices }: { list: Provider[]; choices: Choice[] }) {
  return (
    <ol className="list-inside list-decimal text-sm text-fg2">
      {choices.map((c) => (
        <li className="wrap-anywhere py-0.5" key={c.provider_id}>
          <Recipient list={list} choice={c} />
        </li>
      ))}
    </ol>
  );
}

/** Eligible accounts in saved order. Shared backups can be reordered at handover. Never label a fallback as the one that answered. */
export function backupRoute(list: Provider[], primary: string | null | undefined, choices: Choice[]) {
  const seen = new Set([primary]);
  return choices
    .flatMap((c) => {
      const p = list.find((x) => x.id === c.provider_id);
      if (!p || !eligible(p, c) || seen.has(p.id)) return [];
      seen.add(p.id);
      return [name(list, c)];
    })
    .join(" → ");
}

const same = (a: Choice, b: Choice) =>
  a.provider_id === b.provider_id &&
  (a.model ?? null) === (b.model ?? null) &&
  (a.effort ?? null) === (b.effort ?? null);

type BackupSettings = Choices & { quota_order?: boolean | null; quota_revision?: string | null };

function comparable(list: Provider[], saved: Choice[]) {
  const seen = new Set<string>();
  return saved.some((choice) => {
    const p = list.find((item) => item.id === choice.provider_id);
    if (!p || p.kind !== "api") return false;
    const service = p.service ?? (!p.custom && p.id);
    if (service !== "openai" && service !== "anthropic") return false;
    if (seen.has(service)) return true;
    seen.add(service);
    return false;
  });
}

export function Backups({
  list,
  saved,
  primary,
  settings,
}: {
  list: Provider[];
  saved: Choice[];
  primary?: string | null;
  settings?: BackupSettings;
}) {
  const revision = settings?.quota_revision;
  const active = settings?.quota_order === true;
  const [quota, setQuota] = useState(false);
  const [original, setOriginal] = useState<{
    saved: Choice[];
    primary?: string | null;
    revision?: string | null;
  } | null>(null);
  // A new pick is a new decision, even after removing and re-adding the same account.
  const [allowed, allow] = useState(new Map<Choice, string>());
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
  const selected = available.find((p) => p.id === pick.provider_id);
  const additions = draft.filter((c) => !original?.saved.some((old) => same(old, c)));
  const stale =
    !original ||
    original.primary !== primary ||
    original.revision !== revision ||
    original.saved.length !== saved.length ||
    !original.saved.every((c, i) => same(c, saved[i]!));
  const unchanged = draft.length === saved.length && draft.every((c, i) => same(c, saved[i]!));
  const reviewed = additions.flatMap((c) => {
    const p = list.find((item) => item.id === c.provider_id);
    const revision = allowed.get(c);
    return revision && revision === p?.backup_revision && eligible(p, c) ? [revision] : [];
  });
  const quotaChanged = unchanged && !!revision && quota !== active;
  const canSave =
    !stale && (!unchanged || quotaChanged) && !pick.provider_id && reviewed.length === additions.length;
  return (
    <div className="flex flex-col gap-2">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <span className="text-sm font-medium">{t("Backup accounts")}</span>
        <Button
          size="sm"
          onClick={() => {
            setOriginal({ saved, primary, revision });
            setQuota(active);
            allow(new Map());
            change(saved);
            choose({});
            save.reset();
          }}
        >
          {t("Edit backups")}
        </Button>
      </div>
      {saved.length ? (
        <>
          <p className="text-sm text-fg2">
            {t(
              "These accounts may automatically receive conversation content in any workspace where they are allowed.",
            )}
          </p>
          <BackupSummary choices={saved} list={list} />
          {active && (
            <p className="text-sm text-fg2">{t("Shared backups with more quota left may go first.")}</p>
          )}
        </>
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
                disabled={!canSave}
                onClick={() =>
                  canSave &&
                  save.mutate({
                    previous: original.saved,
                    ...(original.revision ? { quota_revision: original.revision } : {}),
                    ...(quotaChanged ? { quota_order: quota } : {}),
                    reviewed,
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
                "Backups are optional. If the first AI cannot answer, Chausar tries the agent’s backups, then these shared accounts. Each may receive conversation history without asking again in any workspace where it is allowed. Charges may apply.",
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
                  const p = list.find((item) => item.id === c.provider_id);
                  const revision = p?.backup_revision;
                  const needsReview = additions.includes(c);
                  return (
                    <li
                      key={c.provider_id}
                      className="flex flex-wrap items-center gap-2 p-3 text-sm wrap-anywhere"
                    >
                      <span aria-hidden className="nums text-mute">
                        {i + 1}
                      </span>
                      <span className="min-w-0 flex-1">
                        <Recipient list={list} choice={c} />
                      </span>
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
                      {needsReview && (
                        <div className="w-full">
                          {revision && allowed.has(c) && allowed.get(c) !== revision && (
                            <p role="alert">
                              {t("The account or settings changed. Review this backup again.")}
                            </p>
                          )}
                          {p && revision && eligible(p, c) ? (
                            <Checkbox
                              label={t("Allow {name} to receive future conversation content automatically", {
                                name: p.name,
                              })}
                              checked={allowed.get(c) === revision}
                              disabled={save.isPending || stale}
                              onChange={(yes) => {
                                const next = new Map(allowed);
                                if (yes) next.set(c, revision);
                                else next.delete(c);
                                allow(next);
                              }}
                            />
                          ) : (
                            <p role="alert">
                              {t("This account is unavailable. Remove it or reopen the list.")}
                            </p>
                          )}
                        </div>
                      )}
                    </li>
                  );
                })}
              </ol>
            )}
            {unchanged && revision && (active || comparable(list, saved)) && (
              <div className="flex flex-col gap-1 text-sm">
                <Checkbox
                  label={t("Prefer shared backups with more quota left")}
                  checked={quota}
                  disabled={save.isPending || stale}
                  onChange={setQuota}
                />
                <p className="text-fg2">
                  {t(
                    "In each workspace, Chausar compares consecutive backups for the same Codex, OpenAI or Anthropic model and thinking level. It uses limits from the last minute. Missing or equal readings keep your order. Pinned accounts stay fixed.",
                  )}
                </p>
              </div>
            )}
            {!unchanged && active && (
              <p role="status">{t("Saving a changed list turns off quota ordering.")}</p>
            )}
            {available.length > 0 && (
              <div className="flex flex-col gap-3">
                <ModelPick
                  list={available}
                  value={pick}
                  onChange={choose}
                  usual={t("Choose another account")}
                />
                {selected && !selected.backup_revision && (
                  <p role="alert">{t("Update the server to review new backup accounts.")}</p>
                )}
                <Button
                  className="self-start"
                  disabled={
                    !selected?.backup_revision || !eligible(selected, pick) || save.isPending || stale
                  }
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
