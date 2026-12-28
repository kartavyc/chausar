import { useHas, useOp, useWorkspace } from "@/engine";
import { t } from "@/i18n";
import { Button } from "@/kit/button";
import { go, usePlace } from "./router";
import { useCan } from "./role";

/** Whether this business is held asleep, so that nothing in it starts until the owner switches it on. */
function useHoldReason() {
  const ws = useWorkspace();
  const can = useCan();
  const may = useHas("transfer.waking") && can("transfer.wake");
  const list = useOp("transfer.waking", { workspace_id: ws.id }, { enabled: may, topics: ["holds"] });
  return may ? list.data?.hold?.why : undefined;
}

export function useAsleep(): boolean {
  const why = useHoldReason();
  return why === "arrived" || why === "put_back";
}

/** Says so on every page: work that is asked for now waits, and nothing else would tell why. */
export function Asleep() {
  const ws = useWorkspace();
  const why = useHoldReason();
  const paused = why === "operator";
  const asleep = paused || why === "arrived" || why === "put_back";
  const { path } = usePlace();
  if (!asleep || path.startsWith("/settings/data")) return null;
  return (
    <div
      role="status"
      className="flex min-h-9 shrink-0 items-center gap-2.5 border-b border-line bg-inner px-4 py-1 text-sm"
    >
      <span className="min-w-0 flex-1">
        {paused
          ? t("{name} is paused. New work is refused.", { name: ws.name })
          : t("{name} is asleep. Nothing in it runs or answers until you switch it on.", { name: ws.name })}
      </span>
      <Button size="sm" className="shrink-0" onClick={() => go("/settings/data")}>
        {paused ? t("Review pause") : t("Look and switch on")}
      </Button>
    </div>
  );
}
