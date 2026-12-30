import { useState } from "react";
import { useCall } from "@/engine";
import { t } from "@/i18n";
import { Button } from "@/kit";
import { MoneySources, moneyEvidence, useMoneyAccess, type MoneyEvidence } from "./report-sources";

export function useMoneyCheck() {
  const [item, set] = useState<MoneyEvidence>();
  const [changed, warn] = useState(false);
  const allowed = useMoneyAccess();
  const call = useCall();
  function track(next?: MoneyEvidence) {
    set(next);
    warn(false);
  }
  async function verify(signal: AbortSignal) {
    if (!item) return true;
    if (!allowed) return false;
    const result = await call("money.summary", { from: item.from, to: item.to }, signal);
    if (signal.aborted) return false;
    const latest = moneyEvidence(result);
    const matches = latest.from === item.from && latest.to === item.to && latest.proof === item.proof;
    warn(!matches);
    return matches;
  }
  return { item, track, verify, stale: !!item && (!allowed || changed) };
}

// A previously saved report is just text. Offer a whole, visible block to
// replace, never infer a record link or look up a name from the report.
export function moneyBlock(text: string) {
  const blocks = [
    ...text.matchAll(
      /^(?:Money · \d{4}-\d\d-\d\d to \d{4}-\d\d-\d\d|पैसे का हिसाब · \d{4}-\d\d-\d\d से \d{4}-\d\d-\d\d तक)\n\n(?:- [^\n]+\n){3}- [^\n]+$/gmu,
    ),
  ];
  if (blocks.length !== 1) return;
  const block = blocks[0]![0];
  const labels = block.startsWith("Money")
    ? ["Payments received", "Refunds", "Expenses", "Still owed across all open invoices"]
    : ["मिली रकम", "लौटाई गई रकम", "खर्च", "सभी बिलों की बाकी रकम"];
  const lines = block.split("\n");
  return labels.every((label, i) => lines[i + 2]?.startsWith("- " + label + " · ")) ? block : undefined;
}

export function ReviewMoney({
  source,
  tracked,
  insert,
}: {
  source: string;
  tracked?: string;
  insert: (next: MoneyEvidence, body: string) => void;
}) {
  const [open, show] = useState(false);
  const available = useMoneyAccess();
  if (!available) return null;
  const prior = tracked ?? moneyBlock(source);
  return (
    <div className="space-y-2">
      <Button size="sm" aria-expanded={open} onClick={() => show(!open)}>
        {t("Check Money figures")}
      </Button>
      {open && (
        <>
          {prior && (
            <div className="rounded-md bg-inner p-3 text-sm">
              <h4 className="font-medium">{t("In your draft")}</h4>
              <pre className="whitespace-pre-wrap wrap-anywhere">{prior}</pre>
            </div>
          )}
          <MoneySources
            replace={!!prior}
            insert={(item) => {
              insert(
                item,
                prior
                  ? source.replace(prior, () => item.text)
                  : [source, item.text].filter(Boolean).join("\n\n"),
              );
              show(false);
            }}
          />
        </>
      )}
    </div>
  );
}
