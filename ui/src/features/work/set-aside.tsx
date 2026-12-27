import { useState } from "react";
import type { ById as RestoreId, Done as RestoreDone, Empty as SettingQuery, Task } from "@/contracts";
import { useAction, useHas, useOp } from "@/engine";
import { t } from "@/i18n";
import { Button, Checkbox, Dialog, Load } from "@/kit";
import { useMay } from "@/shell/role";

type SetAsidePreference = { enabled: boolean };
declare module "@/contracts" {
  interface Ops {
    "tasks.set_aside_setting": { input: SettingQuery; output: SetAsidePreference };
    "tasks.set_aside_configure": { input: SetAsidePreference; output: SetAsidePreference };
    "tasks.restore_set_aside": { input: RestoreId; output: RestoreDone };
  }
}

export function setAsideAt(task: Task) {
  return (task as Task & { set_aside_at?: number }).set_aside_at;
}

export function SetAsideSettings() {
  const [open, show] = useState(false);
  const allowed = useMay("tasks.set_aside_configure");
  const available = useHas("tasks.set_aside_configure");
  const setting = useOp("tasks.set_aside_setting", {}, { enabled: open && allowed, topics: ["workspaces"] });
  const change = useAction("tasks.set_aside_configure", { onSuccess: () => void setting.refetch() });
  if (!available || !allowed) return null;
  return (
    <>
      <Button kind="ghost" size="sm" onClick={() => show(true)}>
        {t("Set-aside settings")}
      </Button>
      {open && (
        <Dialog title={t("Set-aside settings")} open onOpenChange={show}>
          <Load query={setting}>
            {({ enabled }) => (
              <div className="space-y-3">
                <Checkbox
                  checked={enabled}
                  disabled={change.isPending || setting.isFetching}
                  label={t("Set aside quiet tasks automatically")}
                  onChange={(next) => change.mutate({ enabled: next })}
                />
                <p className="text-sm text-fg2">
                  {t(
                    "Once a day, move to-do tasks untouched for two weeks to Set-aside tasks. Scheduled follow-ups, open approvals and jobs in progress stay on the board.",
                  )}
                </p>
                <p className="text-sm text-fg2">
                  {t("Open a set-aside task to see its history or restore it to the board.")}
                </p>
              </div>
            )}
          </Load>
        </Dialog>
      )}
    </>
  );
}
