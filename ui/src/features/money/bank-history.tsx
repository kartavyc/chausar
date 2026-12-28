import type { BankLine } from "@/contracts";
import { useOp, useWorkspace } from "@/engine";
import { t } from "@/i18n";
import { Button, Dialog, ErrorNote, Load, date, full, money } from "@/kit";
import { openPanel } from "@/shell/panel";

export function BankReversalHistory({ line, close }: { line: BankLine; close: () => void }) {
  const { timezone } = useWorkspace();
  const history = useOp("activity.states", { id: line.id }, { topics: ["money", "privacy"] });
  const day = date(Date.parse(`${line.on_date}T12:00:00Z`), { year: true, timeZone: "UTC" });
  return (
    <Dialog
      open
      onOpenChange={(open) => !open && close()}
      title={t("Reversal history")}
      about={`${day} · ${money({ minor: line.amount_minor, currency: line.currency })}`}
      actions={<Button onClick={close}>{t("Done")}</Button>}
    >
      {history.error ? (
        <ErrorNote error={history.error} onRetry={() => void history.refetch()} />
      ) : (
        <Load query={history}>
          {(changes) => {
            // The bank-line machine stores the released payment ID in this transition's reason.
            // Other transitions can carry free text. Never copy it into the history view.
            const releases = changes.toReversed().flatMap((change) => {
              const { entity_id, machine, event, from, to, reason, at } = change;
              return entity_id === line.id &&
                machine === "bank_line" &&
                event === "unmatch" &&
                from === "matched" &&
                to === "unmatched" &&
                reason &&
                /^paym_[0-9a-f]{32}$/.test(reason)
                ? [{ id: reason, at }]
                : [];
            });
            return releases.length ? (
              <ul className="divide-y divide-line border-y border-line">
                {releases.map(({ id, at }) => (
                  <li key={id} className="py-2">
                    <Button
                      kind="ghost"
                      onClick={() => {
                        close();
                        openPanel("doc", id);
                      }}
                    >
                      {t("Payment reversed on {when}", { when: full(at, { timeZone: timezone }) })}
                    </Button>
                  </li>
                ))}
              </ul>
            ) : (
              <p>{t("No earlier matches were released by a reversal.")}</p>
            );
          }}
        </Load>
      )}
    </Dialog>
  );
}
