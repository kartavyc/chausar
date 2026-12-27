/** The plan beside the conversation it is made in. */
import { useOp } from "@/engine";
import { t } from "@/i18n";
import { Load } from "@/kit";
import type { PanelProps } from "@/shell/feature";
import { Panel } from "@/shell/panel";
import { PlanActions } from "./plan-actions";
import { PlanView } from "./plan-view";

export default function PlanPanel({ id }: PanelProps) {
  const plan = useOp("plans.get", { id });
  return (
    <Panel title={t("Plan")} openAs={`/plans/${id}`}>
      <Load query={plan}>
        {(p) => (
          <>
            <PlanActions plan={p} />
            <PlanView plan={p} />
          </>
        )}
      </Load>
    </Panel>
  );
}
