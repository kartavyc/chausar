import { useOp } from "@/engine";
import { t } from "@/i18n";
import { said } from "@/i18n/said";
import { Button, Code, Facts, Load, StateLabel, Time, full } from "@/kit";
import type { PanelProps } from "@/shell/feature";
import { Panel, openPanel } from "@/shell/panel";
import { ReceiptPrice } from "../content/spend";
import { Settle } from "./settle";

/** Proof of one thing done outside Chausar. If nobody knows whether it happened, the person decides. */
export default function ReceiptPanel({ id }: PanelProps) {
  const receipt = useOp("receipts.get", { id });
  return (
    <Panel title={t("Outside action")}>
      <Load query={receipt}>
        {(r) => (
          <div className="flex flex-col gap-5">
            <div>
              <p className="text-read font-medium">{said(r.summary)}</p>
              <p className="mt-1 flex items-center gap-3 text-sm text-mute">
                <StateLabel state={r.state} />
                <Time at={r.updated_at} />
              </p>
            </div>
            {r.state === "uncertain" &&
              (r.tool === "careers.application_submit" && r.key.startsWith("verified:application:") ? (
                <Button onClick={() => openPanel("job-application", r.key.split(":")[2]!)}>
                  {t("Check application status")}
                </Button>
              ) : (
                <Settle receipt={id} attempt={r.attempts} />
              ))}
            <Facts
              rows={[
                [t("Started"), full(r.created_at)],
                [t("Done with"), r.tool],
                [t("Tries"), r.attempts],
                [t("Problem"), said(r.error)],
              ]}
            />
            {r.tool === "content.generate" && r.key.startsWith("content-gen:") && (
              <ReceiptPrice receipt={id} id={r.key.slice("content-gen:".length)} />
            )}
            <Detail title={t("What was sent")} value={r.request} />
            <Detail title={t("What came back")} value={r.response} />
          </div>
        )}
      </Load>
    </Panel>
  );
}
function Detail({ title, value }: { title: string; value: unknown }) {
  if (value === null || value === undefined) return null;
  return (
    <section>
      <h3 className="mb-1 text-sm text-mute">{title}</h3>
      <Code value={value} />
    </section>
  );
}
