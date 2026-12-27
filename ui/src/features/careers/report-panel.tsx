/**
 * A person's weekly report, in the words they get it, the newest first; older weeks can be opened.
 * Only reports already made are shown: looking never writes one.
 */
import { useState } from "react";
import { useOp } from "@/engine";
import { t } from "@/i18n";
import { Load, Select } from "@/kit";
import type { PanelProps } from "@/shell/feature";
import { Panel } from "@/shell/panel";
import { TOPICS } from "./words";

export default function ReportPanel({ id }: PanelProps) {
  const reports = useOp("careers.reports", { candidate_id: id }, { topics: TOPICS });
  const person = useOp("careers.candidate", { id }, { topics: TOPICS });
  const [week, setWeek] = useState<string>();
  return (
    <Panel
      title={
        person.data ? t("{name}'s weekly report", { name: person.data.candidate.name }) : t("Weekly report")
      }
    >
      <Load
        query={reports}
        isEmpty={(all) => all.length === 0}
        empty={<p className="text-fg2">{t("No report has been made for this person yet.")}</p>}
      >
        {(all) => {
          const r = all.find((x) => x.week === week) ?? all[0]!;
          return (
            <div>
              {all.length > 1 && (
                <Select
                  label={t("Week")}
                  value={r.week}
                  onChange={setWeek}
                  options={all.map((x) => ({ value: x.week, label: x.week }))}
                />
              )}
              <p className="mb-2 mt-3 text-sm text-mute">{t("As the person gets it")}</p>
              <div className="whitespace-pre-wrap rounded-md border border-line p-4">{r.text}</div>
            </div>
          );
        }}
      </Load>
    </Panel>
  );
}
