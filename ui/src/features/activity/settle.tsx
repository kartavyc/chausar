import type { Receipt } from "@/contracts";
import { useAction } from "@/engine";
import { t } from "@/i18n";
import { Button } from "@/kit";
import { openPanel } from "@/shell/panel";
import { useOwner } from "@/shell/role";

/** Some actions can only be resolved by checking the original provider. */
export function Settle({
  receipt,
}: {
  receipt: Pick<Receipt, "id" | "tool" | "key" | "attempts" | "state">;
}) {
  const settle = useAction("receipts.settle");
  const owner = useOwner();
  if (receipt.state !== "uncertain" || owner === undefined) return null;
  if (receipt.key.startsWith("verified:")) {
    if (!owner) return <p className="text-sm text-mute">{t("Only the owner can say.")}</p>;
    const match = /^verified:application:([^:]+):[^:]+$/.exec(receipt.key);
    const application = match?.[1];
    if (receipt.tool !== "careers.application_submit" || !application) return null;
    return (
      <Button onClick={() => openPanel("job-application", application)}>
        {t("Check application status")}
      </Button>
    );
  }
  const say = (happened: boolean) => {
    settle.mutate({ id: receipt.id, happened, attempt: receipt.attempts });
  };
  return (
    <div className="rounded-lg bg-wait-soft p-3.5">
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
