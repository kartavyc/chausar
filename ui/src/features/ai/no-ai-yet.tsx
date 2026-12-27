import { useOp } from "@/engine";
import { t } from "@/i18n";
import { Button } from "@/kit";
import { go } from "@/shell/router";
import { ownerConnects, useMayConnectAI } from "./where";

/** By the box, before anything is sent: no AI is chosen yet, and the way to choose one. */
export function NoAiYet() {
  const may = useMayConnectAI();
  const { data } = useOp("providers.list", {});
  if (!data || data.some((p) => p.connected)) return null;
  return (
    <p className="mt-2 flex flex-wrap items-center gap-2 text-sm text-fg2" role="note">
      <span>{t("Choose which AI does the work first.")}</span>
      {may ? (
        <Button size="sm" kind="ghost" onClick={() => go("/settings/ai")}>
          {t("Choose an AI")}
        </Button>
      ) : (
        <span className="text-mute">{ownerConnects()}</span>
      )}
    </p>
  );
}
