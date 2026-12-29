import type { Provider } from "@/contracts";
import { t } from "@/i18n";
import { useNow } from "@/kit";

type Plan = Pick<
  Provider,
  "id" | "kind" | "custom" | "connected" | "state" | "works_here" | "checked_at" | "limits"
> & { codex_account?: boolean | null };

export const isCodexAccount = (p: Pick<Plan, "kind" | "id" | "custom" | "codex_account">) =>
  p.kind === "program" && (p.custom ? p.codex_account === true : p.id === "codex");

/** A limit is advisory. Only Codex decides whether a reply can run and how it is billed. */
export function planCredits(p: Plan, now: number): boolean | undefined {
  if (!isCodexAccount(p) || !p.connected || p.state !== "ready" || p.works_here === false) return;
  if (p.checked_at == null || p.checked_at <= 0 || !(now >= p.checked_at && now - p.checked_at < 3_600_000))
    return;
  let result: boolean | undefined;
  for (const l of p.limits) {
    if (
      typeof l.credits_available !== "boolean" ||
      l.used_percent !== 100 ||
      l.resets_at == null ||
      !(l.resets_at > now && l.resets_at <= 8.64e15)
    )
      continue;
    if (result !== undefined && result !== l.credits_available) return;
    result = l.credits_available;
  }
  return result;
}

export function CreditNotice({ p, compact = false }: { p: Plan; compact?: boolean }) {
  const available = planCredits(p, useNow(true));
  if (available === undefined) return null;
  const detail = available
    ? t("Codex reports that this plan limit has been reached. New replies may use your credits.")
    : t("Codex reports that this plan limit has been reached and no credits remain.");
  return compact ? (
    <span role="status" className="text-xs text-fg2" title={detail}>
      {available ? t("May use credits") : t("No credits left")}
    </span>
  ) : (
    <p className="text-sm text-fg2">{detail}</p>
  );
}
