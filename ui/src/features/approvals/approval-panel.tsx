import { useOp } from "@/engine";
import { t } from "@/i18n";
import { said } from "@/i18n/said";
import type { PanelProps } from "@/shell/feature";
import { Panel } from "@/shell/panel";
import { ApprovalById } from "./by-id";
import { OWN } from "./own-request";

export default function ApprovalPanel({ id }: PanelProps) {
  const q = useOp("approvals.get", { id });
  const a = q.error ? undefined : q.data;
  return (
    <Panel
      title={
        a?.tool === OWN
          ? t("Tool permission")
          : a && a.state !== "pending"
            ? t("Request details")
            : t("Your answer is needed")
      }
    >
      <ApprovalById id={id} all />
      {a && a.state !== "pending" && a.because && (
        <p className="mt-4 text-sm text-fg2 wrap-anywhere">{said(a.because)}</p>
      )}
    </Panel>
  );
}
