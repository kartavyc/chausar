import { useOp } from "@/engine";
import { t } from "@/i18n";
import { said } from "@/i18n/said";
import { Time } from "@/kit";
import type { PanelProps } from "@/shell/feature";
import { Panel } from "@/shell/panel";
import { ApprovalById } from "./by-id";
import { OWN } from "./own-request";

export default function ApprovalPanel({ id }: PanelProps) {
  const q = useOp("approvals.get", { id });
  const a = q.error ? undefined : q.data;
  return (
    <Panel title={a?.tool === OWN ? t("Tool permission") : t("Your answer is needed")}>
      <ApprovalById id={id} all />
      {a && (
        <div className="mt-4 flex flex-col gap-1 text-sm text-mute">
          <p>{said(a.because)}</p>
          {a.state === "pending" && (
            <p>
              {t("It stops waiting")} <Time at={a.expires_at} />
            </p>
          )}
        </div>
      )}
    </Panel>
  );
}
