import { ArrowDown, ArrowUp, X } from "lucide-react";
import { useState } from "react";
import type { Choice, Provider } from "@/contracts";
import { ModelPick, effortWords } from "@/features/ai/model-pick";
import { t } from "@/i18n";
import { Button, IconButton } from "@/kit";

function availablePick(list: Provider[], choice: Choice) {
  const provider = list.find((p) => p.id === choice.provider_id);
  const model = provider?.models.find((m) => (choice.model ? m.id === choice.model : m.is_default));
  return Boolean(
    provider && (!choice.model || model) && (!choice.effort || model?.efforts?.includes(choice.effort)),
  );
}

export function usableBackups(picks: Choice[], list: Provider[], primary?: string | null) {
  return picks.every((pick) => pick.provider_id !== primary && availablePick(list, pick));
}

export function WorkChatBackups({
  list,
  value,
  primary,
  disabled,
  onChange,
}: {
  list: Provider[];
  value: Choice[] | null;
  primary?: string | null;
  disabled?: boolean;
  onChange: (value: Choice[] | null) => void;
}) {
  const [pick, choose] = useState<Choice>({});
  const available = list.filter((p) => p.id !== primary && !value?.some((c) => c.provider_id === p.id));
  const move = (i: number, by: number) => {
    if (!value) return;
    const next = value.slice();
    next.splice(i + by, 0, ...next.splice(i, 1));
    onChange(next);
  };
  return (
    <fieldset className="flex min-w-0 flex-col gap-2 rounded-md border border-line p-3">
      <legend className="px-1 text-sm font-medium">{t("Backup accounts")}</legend>
      {value == null ? (
        <>
          <p className="text-sm text-fg2">{t("Following agent and workspace backups.")}</p>
          <Button size="sm" className="self-start" disabled={disabled} onClick={() => onChange([])}>
            {t("Choose backups for this chat")}
          </Button>
        </>
      ) : (
        <>
          {value.length ? (
            <ol className="divide-y divide-line text-sm">
              {value.map((choice, i) => {
                const account = list.find((p) => p.id === choice.provider_id);
                const name = account?.name ?? choice.provider_id ?? t("Unavailable");
                const model = account?.models.find((m) => m.id === choice.model);
                const duplicate = choice.provider_id === primary;
                return (
                  <li key={choice.provider_id} className="flex flex-wrap items-center gap-1 py-1">
                    <span className="min-w-0 flex-1 wrap-anywhere">
                      {[name, model?.name || choice.model, choice.effort && t(effortWords[choice.effort])]
                        .filter(Boolean)
                        .join(" · ")}
                      {(duplicate || !availablePick(list, choice)) && (
                        <span className="block text-fg2">
                          {duplicate ? t("Already selected as the main AI.") : t("Unavailable")}
                        </span>
                      )}
                    </span>
                    <div className="flex">
                      <IconButton
                        icon={ArrowUp}
                        label={t("Move {name} up", { name })}
                        disabled={disabled || i === 0}
                        onClick={() => move(i, -1)}
                      />
                      <IconButton
                        icon={ArrowDown}
                        label={t("Move {name} down", { name })}
                        disabled={disabled || i === value.length - 1}
                        onClick={() => move(i, 1)}
                      />
                      <IconButton
                        icon={X}
                        label={t("Remove {name}", { name })}
                        disabled={disabled}
                        onClick={() => onChange(value.filter((_, j) => j !== i))}
                      />
                    </div>
                  </li>
                );
              })}
            </ol>
          ) : (
            <p className="text-sm text-fg2">{t("No backups for this chat.")}</p>
          )}
          {available.length > 0 && !disabled && (
            <>
              <ModelPick
                list={available}
                value={pick}
                onChange={choose}
                usual={t("Choose another account")}
              />
              <Button
                size="sm"
                className="self-start"
                disabled={!availablePick(available, pick)}
                onClick={() => {
                  onChange([...value, pick]);
                  choose({});
                }}
              >
                {t("Add backup")}
              </Button>
            </>
          )}
          <Button
            size="sm"
            kind="ghost"
            className="self-start"
            disabled={disabled}
            onClick={() => {
              onChange(null);
              choose({});
            }}
          >
            {t("Use agent and workspace backups")}
          </Button>
        </>
      )}
    </fieldset>
  );
}
