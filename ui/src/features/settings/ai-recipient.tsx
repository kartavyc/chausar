import type { Choice, Choices } from "@/contracts";
import type { Provider } from "@/engine";
import { t } from "@/i18n";

/** Fill the gaps in a saved choice the way the engine does before it picks an account. */
export function resolved(want: Choice, list: Provider[], choices: Choices): Choice {
  // With only one AI in use there was nothing to choose, so it is named on the AI itself.
  const only = list.find((p) => p.default);
  const usual = choices.default ?? (only && { provider_id: only.id });
  if (!usual || (want.provider_id && want.provider_id !== usual.provider_id)) return want;
  return { provider_id: usual.provider_id, model: want.model ?? usual.model };
}

/** The address alone. A saved server address can carry a path or a password that is not for a screen. */
function origin(address: string | null | undefined) {
  if (!address || !URL.canParse(address)) return null;
  const url = new URL(address);
  return url.protocol === "http:" || url.protocol === "https:" ? url.origin : null;
}

/** One account and model that work can be sent to, with what tells two accounts apart. */
export function Recipient({
  list,
  choice,
}: {
  list: Provider[];
  choice: { provider_id?: string | null; model?: string | null };
}) {
  if (!choice.provider_id) return <p className="text-fg2">{t("No AI is chosen.")}</p>;
  const p = list.find((x) => x.id === choice.provider_id);
  if (!p)
    return (
      <p className="wrap-anywhere">
        {t("Account not listed ({id})", { id: choice.provider_id })}
        {choice.model && ` · ${choice.model}`}
      </p>
    );
  const model = p.models.find((m) => (choice.model ? m.id === choice.model : m.is_default));
  const hosts = p.hosts?.length ? t("Can also reach {hosts}", { hosts: p.hosts.join(", ") }) : null;
  const details = [p.account, origin(p.base_url), hosts].filter(Boolean);
  const trouble = !p.connected
    ? t("Not connected")
    : p.works_here === false
      ? t("Not allowed in this workspace")
      : p.state !== "ready"
        ? t("Not ready now")
        : null;
  return (
    <div className="wrap-anywhere">
      <p>
        {p.name} · {model?.name || choice.model || t("Its usual model")}
      </p>
      {details.length > 0 && <p className="text-xs text-fg2">{details.join(" · ")}</p>}
      {trouble && <p className="text-xs text-mute">{trouble}</p>}
    </div>
  );
}
