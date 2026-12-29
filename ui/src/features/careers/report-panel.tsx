/**
 * A person's weekly report, in the words they get it, the newest first; older weeks can be opened.
 * Only reports already made are shown: looking never writes one.
 */
import { PaymentReviews } from "./payment-review";
import { useState } from "react";
import { useCan } from "@/shell/role";
import { useAction, useOp } from "@/engine";
import { t } from "@/i18n";
import { Button, ErrorNote, Load, Select, Status } from "@/kit";
import type { PanelProps } from "@/shell/feature";
import { Panel, openPanel } from "@/shell/panel";
import { TOPICS } from "./words";

export default function ReportPanel({ id }: PanelProps) {
  const reports = useOp("careers.reports", { candidate_id: id }, { topics: TOPICS });
  const person = useOp("careers.candidate", { id }, { topics: TOPICS });
  const [selected, setSelected] = useState<string>();
  const can = useCan();
  const make = useAction("careers.report", {
    quiet: true,
    onSuccess: (r) => {
      setSelected(r.id);
      void reports.refetch();
    },
  });
  return (
    <Panel
      title={
        person.data ? t("{name}'s weekly report", { name: person.data.candidate.name }) : t("Weekly report")
      }
    >
      {can("careers.report") && (
        <div className="mb-3">
          <Button
            busy={make.isPending}
            onClick={() => make.mutate({ candidate_id: id, in_week_of: Date.now() })}
          >
            {t("Save this week’s report")}
          </Button>
          {make.error && <ErrorNote error={make.error} />}
        </div>
      )}
      <Load
        query={reports}
        isEmpty={(all) => all.length === 0}
        empty={<p className="text-fg2">{t("No report has been made for this person yet.")}</p>}
      >
        {(all) => {
          const r = all.find((x) => x.id === selected) ?? all[0]!;
          return (
            <div>
              {all.length > 1 && (
                <Select
                  label={t("Week")}
                  value={r.id}
                  onChange={setSelected}
                  options={all.map((x, i) => ({
                    value: x.id,
                    label: all.some((y) => y.week === x.week && y.id !== x.id)
                      ? t("{week} · Version {n}", {
                          week: x.week,
                          n: all.slice(i).filter((y) => y.week === x.week).length,
                        })
                      : x.week,
                  }))}
                />
              )}
              {r.changed_interviews?.length ? (
                <div className="my-3 space-y-2" role="status">
                  <Status tone="needs" className="whitespace-normal">
                    {t("An interview in this saved report has changed.")}
                  </Status>
                  {r.changed_interviews.map((item) => (
                    <div key={item}>
                      <Button size="sm" onClick={() => openPanel("job-interview", id + "~" + item)}>
                        {t("Check interview")}
                      </Button>
                    </div>
                  ))}
                </div>
              ) : (
                <p className="mb-2 mt-3 text-sm text-mute">{t("As the person gets it")}</p>
              )}
              <div className="whitespace-pre-wrap rounded-md border border-line p-4">{r.text}</div>
            </div>
          );
        }}
      </Load>
      <PaymentReviews key={id} candidate={id} />
    </Panel>
  );
}
