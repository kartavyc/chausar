import { useAction } from "@/engine";
import { t } from "@/i18n";
import { Button, cx } from "@/kit";
import { useOwner } from "@/shell/role";

/** An action nobody can vouch for. Only the person can look and say, and it is never repeated until then. */
export function Settle({
  receipt,
  attempt,
  className,
}: {
  receipt: string;
  /** Which try is on the screen. The engine refuses an answer about an earlier one. */
  attempt: number;
  className?: string;
}) {
  const settle = useAction("receipts.settle");
  // Saying what happened is the owner's (`receipts.settle`); others only learn that it waits.
  const owner = useOwner();
  const say = (happened: boolean) => {
    const read = { id: receipt, happened, attempt };
    settle.mutate(read);
  };
  return (
    <div className={cx("rounded-lg bg-wait-soft p-3.5", className)}>
      <p className="font-medium">{t("Did this happen?")}</p>
      <p className="text-fg2">
        {t("The connection dropped before an answer came. Chausar will not repeat it until you say.")}
      </p>
      {owner === false ? (
        <p className="mt-2 text-sm text-mute">{t("Only the owner can say.")}</p>
      ) : (
        <div className="mt-3 flex flex-wrap gap-2">
          <Button busy={settle.isPending} onClick={() => say(true)}>
            {t("Yes, it happened")}
          </Button>
          <Button busy={settle.isPending} onClick={() => say(false)}>
            {t("No, it did not")}
          </Button>
        </div>
      )}
    </div>
  );
}
