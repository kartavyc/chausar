/** One job for one person: how well it fits and why, in the posting's words and theirs. */
import type { Opportunity } from "@/contracts";
import { useOp } from "@/engine";
import { t } from "@/i18n";
import { said } from "@/i18n/said";
import { Button, Load, StateLabel, Status, date } from "@/kit";
import type { PanelProps } from "@/shell/feature";
import { Panel, openPanel } from "@/shell/panel";
import { Prepare } from "./matching";
import { usePosting, vacancyMessage } from "./posting-panel";
import { Answer } from "./shortlist";
import { GRADE, OPPORTUNITY, TOPICS } from "./words";

export default function FitPanel({ id }: PanelProps) {
  const o = useOp("careers.opportunity", { id }, { topics: TOPICS });
  return (
    <Panel title={o.data ? `${o.data.title}, ${o.data.company}` : t("Job")}>
      <Load query={o}>{(o) => <Body o={o} />}</Load>
    </Panel>
  );
}

function Body({ o }: { o: Opportunity }) {
  const claims = useOp("careers.evidence", { id: o.candidate_id }, { topics: TOPICS });
  const { data: posting } = usePosting(o.role_id);
  const roleId = o.role_id;
  const claim = (id: string) => claims.data?.find((e) => e.id === id)?.text;
  return (
    <div className="flex flex-col gap-5">
      <div className="flex flex-col gap-1">
        <div className="flex flex-wrap items-center gap-x-3">
          {o.grade && <Status tone={o.grade === "no" ? "quiet" : "done"}>{t(GRADE[o.grade][1])}</Status>}
          <StateLabel state={o.state} words={OPPORTUNITY} />
        </div>
        {o.summary && <p className="text-fg2 text-pretty">{said(o.summary)}</p>}
        <p className="text-sm text-mute">
          {[o.city, o.posted_at && t("Posted {day}", { day: date(o.posted_at) })].filter(Boolean).join(" · ")}
        </p>
      </div>
      {o.fit && (
        <section className="flex flex-col gap-1">
          <h3 className="font-semibold">{t("Why it was left out")}</h3>
          <p>{said(o.fit.text)}</p>
        </section>
      )}
      {o.reasons.length > 0 && (
        <section className="flex flex-col gap-3">
          <h3 className="font-semibold">{t("Why it fits")}</h3>
          {o.reasons.map((r, i) => (
            <div key={i} className="flex flex-col gap-1">
              <p>{r.says}</p>
              <p className="text-sm text-fg2">
                {t("The posting says:")} "{r.posting_quote}"
              </p>
              {r.evidence_ids.map((e) => (
                <p key={e} className="text-sm text-fg2">
                  {t("They told us:")} {claim(e) ?? t("something they confirmed")}
                </p>
              ))}
            </div>
          ))}
        </section>
      )}
      {o.gaps.length > 0 && (
        <section className="flex flex-col gap-1">
          <h3 className="font-semibold">{t("What may be missing")}</h3>
          <ul className="flex list-disc flex-col gap-1 pl-5">
            {o.gaps.map((g) => (
              <li key={g}>{g}</li>
            ))}
          </ul>
        </section>
      )}
      {o.decline_reason && <p className="text-fg2">{t("They said no: {why}", { why: o.decline_reason })}</p>}
      {roleId ? (
        <Button kind="ghost" onClick={() => openPanel("job-posting", roleId)}>
          {t("Open posting and sources")}
        </Button>
      ) : (
        o.url && <p className="text-sm text-mute wrap-anywhere">{o.url}</p>
      )}
      {posting && posting.state !== "open" && <Status tone="trouble">{vacancyMessage("unavailable")}</Status>}
      <Answer o={o} />
      {o.state === "accepted" && claims.data && (!roleId || posting?.state === "open") && (
        <Prepare key={o.id} o={o} claims={claims.data} />
      )}
    </div>
  );
}
