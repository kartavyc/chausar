import { Gauge } from "lucide-react";
import { useState } from "react";
import { type Provider } from "@/engine";
import { t } from "@/i18n";
import { Button, cx, useNow } from "@/kit";
import { Plan } from "./provider-row";

/** Only connected accounts already cleared for this workspace are passed in. A provider
 * can have several independent limits. Never rank across unlike windows or assume 0%. */
export function PlanChoice({
  accounts,
  selected,
  pick,
}: {
  accounts: Provider[];
  selected?: string | null;
  pick?: (id: string) => void;
}) {
  const now = useNow();
  const [expanded, expand] = useState<boolean>();
  if (!accounts.some((p) => p.limits.length)) return null;
  const chosen = accounts.find((p) => p.id === selected);
  const high =
    chosen?.limits.some((l) => l.used_percent >= 90 && (l.resets_at == null || l.resets_at > now)) ?? false;
  const open = expanded ?? high;
  return (
    <div className="grid min-w-0 gap-2">
      <button
        type="button"
        aria-expanded={open}
        className="flex min-h-8 items-center gap-2 rounded-md text-sm font-medium hover:bg-hover"
        onClick={() => expand(!open)}
      >
        <Gauge size={16} aria-hidden />
        {t("Compare plan limits")}
        <span className="ml-auto text-fg2">{open ? t("Hide") : t("Show")}</span>
      </button>
      {open && (
        <>
          <p className="text-sm text-fg2">
            {t(
              "Last reported usage. These limits belong to the account and can include work outside Chausar.",
            )}
          </p>
          <ul className="grid min-w-0 gap-2" aria-label={t("Account usage")}>
            {accounts.map((p) => (
              <li
                key={p.id}
                className={cx(
                  "grid min-w-0 gap-2 rounded-lg border p-3",
                  p.id === selected ? "border-fg" : "border-line",
                )}
              >
                <div className="flex flex-wrap items-center justify-between gap-2">
                  <strong className="min-w-0 text-sm wrap-anywhere" dir="auto">
                    {p.name}
                  </strong>
                  {p.id === selected ? (
                    <span className="text-sm text-fg2">{t("Selected")}</span>
                  ) : (
                    pick && (
                      <Button
                        size="sm"
                        aria-label={t("Choose {name} for this chat", { name: p.name })}
                        onClick={() => pick(p.id)}
                      >
                        {t("Choose")}
                      </Button>
                    )
                  )}
                </div>
                {p.limits.length ? (
                  <Plan p={p} readOnly />
                ) : (
                  <p className="text-sm text-fg2">{t("Usage not reported")}</p>
                )}
              </li>
            ))}
          </ul>
        </>
      )}
    </div>
  );
}
