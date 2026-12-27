/** The plan on a page of its own, with its week when it runs. */
import { useOp } from "@/engine";
import { t } from "@/i18n";
import { Load, Page } from "@/kit";
import type { ScreenProps } from "@/shell/feature";
import { PlanActions } from "./plan-actions";
import { PlanStateLine, PlanView } from "./plan-view";
import { Week } from "./week";

export default function PlanScreen({ params }: ScreenProps) {
  const id = params.id ?? "";
  const plan = useOp("plans.get", { id });
  return (
    <Page title={plan.data?.body.title || t("Plan")} up={{ to: "/plans", label: t("Plans") }}>
      <Load query={plan}>
        {(p) => (
          <>
            <PlanActions plan={p} />
            <PlanStateLine plan={p} />
            {(p.state === "active" || p.state === "paused") && <Week id={p.id} onPage />}
            <PlanView plan={p} heading={false} />
          </>
        )}
      </Load>
    </Page>
  );
}
