/**
 * One person in the service: where they are and who the next move belongs to, then what they want,
 * what they told us, and everything done for them, newest work first.
 */
import { MoreHorizontal } from "lucide-react";
import { useState } from "react";
import type { Candidate } from "@/contracts";
import { useOp } from "@/engine";
import { t } from "@/i18n";
import { said } from "@/i18n/said";
import {
  Button,
  IconButton,
  List,
  Load,
  Menu,
  Row,
  Section,
  Status,
  StateIcon,
  Time,
  date,
  useNow,
  when,
} from "@/kit";
import type { ScreenProps } from "@/shell/feature";
import { useCan } from "@/shell/role";
import { Frame } from "./frame";
import { Applications, Consent, Documents, Jobs, PrivatePage, Told, Wants } from "./person-parts";
import { Emails } from "./emails";
import { Interviews } from "./interviews";
import { Close, Erase, Pause, Reopen, Resume } from "./person-actions";
import { Intake } from "./intake";
import { Payments } from "./payments";
import { Profile } from "./profile";
import { STAGE, TOPICS, WAITING, isLate } from "./words";

type Doing = "pause" | "resume" | "close" | "reopen" | "erase" | null;

export default function PersonScreen({ params }: ScreenProps) {
  const id = params.id ?? "";
  const detail = useOp("careers.candidate", { id }, { topics: TOPICS });
  const [revision, setRevision] = useState(0);
  const [doing, setDoing] = useState<Doing>(null);
  const c = detail.data?.candidate;
  const done = () => setDoing(null);
  return (
    <Frame
      title={c?.name ?? t("Person")}
      up={{ to: "/careers/people", label: t("People") }}
      actions={c && <Actions c={c} onDo={setDoing} />}
    >
      <Load query={detail}>
        {(d) => (
          <div key={id}>
            {doing === "pause" && <Pause c={d.candidate} onClose={done} />}
            {doing === "resume" && <Resume c={d.candidate} onClose={done} />}
            {doing === "close" && <Close c={d.candidate} onClose={done} />}
            {doing === "reopen" && <Reopen c={d.candidate} onClose={done} />}
            {doing === "erase" && <Erase c={d.candidate} onClose={done} />}
            <Where c={d.candidate} />
            {d.questions.length > 0 && (
              <Section title={t("Asked and not answered yet")}>
                <List>
                  {d.questions.map((q) => (
                    <Row
                      stack
                      key={q.id}
                      title={said(q.text)}
                      sub={q.options.join(" · ")}
                      meta={<Time at={q.created_at} />}
                    />
                  ))}
                </List>
              </Section>
            )}
            <Intake c={d.candidate} changed={() => setRevision((n) => n + 1)} />
            <Wants id={id} />
            <Told id={id} />
            <Profile key={revision} id={id} />
            <Jobs c={d.candidate} />
            <Applications id={id} />
            <Documents id={id} />
            <Emails c={d.candidate} />
            <Interviews id={id} />
            <Payments c={d.candidate} />
            <Consent c={d.candidate} />
            <PrivatePage c={d.candidate} />
            <Section title={t("What happened")}>
              <ol className="flex flex-col gap-1.5 text-sm">
                {d.history.map((h, i) => (
                  <li key={`${h.at}-${i}`} className="flex justify-between gap-4">
                    <span className="min-w-0 text-fg2">
                      {t(STAGE[h.to as Candidate["stage"]] ?? h.to)}
                      {h.reason && <span className="text-mute"> · {said(h.reason)}</span>}
                    </span>
                    <span className="shrink-0 text-mute nums">{date(h.at)}</span>
                  </li>
                ))}
              </ol>
            </Section>
          </div>
        )}
      </Load>
    </Frame>
  );
}

/** Where they are, who the next move belongs to, and whether anything is late. */
function Where({ c }: { c: Candidate }) {
  const late = isLate(c, useNow());
  return (
    <div className="mb-10 flex flex-col gap-1.5">
      <p className="text-lg font-semibold">{t(STAGE[c.stage])}</p>
      <div className="flex flex-wrap items-center gap-x-4 gap-y-1 text-fg2">
        {c.clock === "paused" ? (
          <Status tone="quiet">{t("Paused: {why}", { why: c.pause_reason ?? "" })}</Status>
        ) : c.stage === "closed" ? (
          <span>{c.close_reason ? said(c.close_reason) : t("Finished")}</span>
        ) : (
          c.waiting_on && (
            <span>
              {t(WAITING[c.waiting_on])}
              {c.waiting_for && `: ${c.waiting_for}`}
            </span>
          )
        )}
        {late ? (
          <Status tone="needs">{t("Late since {when}", { when: when(c.deadline_at ?? 0) })}</Status>
        ) : (
          <span className="text-mute">{t("Since {day}", { day: date(c.stage_at) })}</span>
        )}
        {c.is_test && <span className="text-mute">{t("Test person, not counted")}</span>}
      </div>
      <p className="text-sm text-mute">
        {[c.phone, c.email, t("Reference {ref}", { ref: c.ref })].filter(Boolean).join(" · ")}
      </p>
      {!c.employers.known && c.stage !== "closed" && (
        <p className="flex items-center gap-1.5 text-sm text-fg2">
          <StateIcon tone="needs" size={14} />
          {t("We do not know where they work yet, so nothing can be sent for them.")}
        </p>
      )}
    </div>
  );
}

function Actions({ c, onDo }: { c: Candidate; onDo: (d: Doing) => void }) {
  const can = useCan();
  const closed = c.stage === "closed";
  const items = [
    !closed &&
      c.clock === "running" &&
      can("careers.candidate_pause") && { label: t("Pause"), onSelect: () => onDo("pause") },
    !closed &&
      can("careers.candidate_close") && {
        label: t("End the service for them"),
        onSelect: () => onDo("close"),
      },
    can("careers.candidate_erase") && {
      label: t("Erase everything about them"),
      onSelect: () => onDo("erase"),
      danger: true,
    },
  ].filter((x) => x !== false);
  return (
    <>
      {closed && can("careers.candidate_reopen") && (
        <Button onClick={() => onDo("reopen")}>{t("Start again")}</Button>
      )}
      {!closed && c.clock === "paused" && can("careers.candidate_resume") && (
        <Button onClick={() => onDo("resume")}>{t("Carry on")}</Button>
      )}
      {items.length > 0 && (
        <Menu
          label={t("More for this person")}
          trigger={<IconButton icon={MoreHorizontal} label={t("More for this person")} />}
          items={items}
        />
      )}
    </>
  );
}
