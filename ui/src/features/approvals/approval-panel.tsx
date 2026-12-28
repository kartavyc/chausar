import { useOp } from "@/engine";
import { t } from "@/i18n";
import { said } from "@/i18n/said";
import { Load, Time } from "@/kit";
import type { PanelProps } from "@/shell/feature";
import { Panel } from "@/shell/panel";
import { ApprovalById } from "./by-id";
import { OWN } from "./own-request";

export default function ApprovalPanel({ id }: PanelProps) {
  const q = useOp("approvals.get", { id });
  return (
    <Panel title={q.data?.tool === OWN ? t("Tool permission") : t("Your answer is needed")}>
      <ApprovalById id={id} all />
      <Load query={q}>
        {(a) => (
          <div className="mt-4 flex flex-col gap-1 text-sm text-mute">
            <p>{said(a.because)}</p>
            {a.state === "pending" && (
              <p>
                {t("It stops waiting")} <Time at={a.expires_at} />
              </p>
            )}
          </div>
        )}
      </Load>
    </Panel>
  );
}
