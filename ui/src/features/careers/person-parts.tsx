/** The parts of one person's page. Each reads its own records and leaves itself out when empty. */
import { useState } from "react";
import type { Candidate, Constraint, Money } from "@/contracts";
import { useAction, useOp } from "@/engine";
import { t, tn } from "@/i18n";
import { said } from "@/i18n/said";
import { Button, List, Load, Row, Section, StateLabel, Status, date, money, nice } from "@/kit";
import { openPanel } from "@/shell/panel";
import { MatchJobs } from "./matching";
import { useCan, useMay, useOwner } from "@/shell/role";
import { ShortlistTools } from "./shortlist";
import {
  APPLICATION,
  CHANNEL,
  DOCUMENT,
  GRADE,
  OPPORTUNITY,
  PURPOSE,
  SLOT,
  SOURCE_OF,
  TOPICS,
} from "./words";

const none = <p className="py-1 text-mute">{t("None yet")}</p>;

/** A preference's value in words. */
function valueOf(c: Constraint): string {
  const v = c.value;
  if (Array.isArray(v)) return v.join(", ");
  if (typeof v === "boolean") return v ? t("Yes") : t("No");
  if (v && typeof v === "object" && "minor" in v) return money(v as Money);
  if (typeof v === "number" && c.slot === "notice_days") return tn(v, "1 day", "{n} days");
  return String(v ?? "");
}

/** What they want. Their own words are marked as such; anything we inferred says it is a guess. */
export function Wants({ id }: { id: string }) {
  const q = useOp("careers.candidate_preferences", { id }, { topics: TOPICS });
  return (
    <Section title={t("What they want")}>
      <Load query={q}>
        {(p) => {
          const now = p.history.filter((c) => !c.ended_at);
          if (!now.length) return none;
          return (
            <>
              <dl className="grid grid-cols-[minmax(7rem,auto)_1fr] gap-x-5 gap-y-2.5">
                {now.map((c) => {
                  const guess = !c.explicit || c.source === "inferred";
                  return (
                    <div key={c.id} className="contents">
                      <dt className="text-mute">{t(SLOT[c.slot] ?? c.slot)}</dt>
                      <dd className="min-w-0 wrap-anywhere">
                        {valueOf(c)}
                        <span className="block text-sm text-mute">
                          {guess ? (
                            t("Our guess, not their words")
                          ) : (
                            <>
                              {t(SOURCE_OF[c.source] ?? c.source)}
                              {c.quote && `: "${c.quote}"`}
                            </>
                          )}
                        </span>
                      </dd>
                    </div>
                  );
                })}
              </dl>
              {p.audit.length > 0 && (
                <ul className="mt-3 flex flex-col gap-1 text-sm">
                  {p.audit.map((a) => (
                    <li key={a}>
                      <Status tone="needs">{said(a)}</Status>
                    </li>
                  ))}
                </ul>
              )}
            </>
          );
        }}
      </Load>
    </Section>
  );
}

/** What they told us about themselves. A claim counts only once they confirmed it. */
export function Told({ id }: { id: string }) {
  const q = useOp("careers.evidence", { id }, { topics: TOPICS });
  return (
    <Section title={t("What they told us")}>
      <Load query={q} empty={none}>
        {(all) => (
          <List>
            {all.map((e) => (
              <Row
                stack
                key={e.id}
                title={e.text}
                sub={`"${e.quote}" · ${t(SOURCE_OF[e.said_in] ?? e.said_in)}, ${date(e.said_at)}`}
                meta={
                  e.state === "confirmed" ? (
                    <Status tone="done">{t("Confirmed by them")}</Status>
                  ) : e.state === "rejected" ? (
                    <Status tone="quiet">{t("Not true")}</Status>
                  ) : (
                    <Status tone="needs">{t("Not confirmed yet")}</Status>
                  )
                }
              />
            ))}
          </List>
        )}
      </Load>
    </Section>
  );
}

/** Jobs found and chosen. Opening one says why it fits or not. */
export function Jobs({ c }: { c: Candidate }) {
  const { id } = c;
  const can = useCan();
  const [all, setAll] = useState(false);
  const q = useOp("careers.shortlist", { candidate_id: id, all }, { topics: TOPICS });
  return (
    <Section
      title={t("Jobs")}
      aside={
        <Button kind="ghost" size="sm" onClick={() => setAll(!all)}>
          {all ? t("Only open ones") : t("Also ones that ended")}
        </Button>
      }
    >
      {can("careers.match") &&
        c.consent_at &&
        !c.opted_out_at &&
        c.profile_confirmed_at &&
        c.stage !== "closed" &&
        c.clock === "running" && <MatchJobs id={id} />}
      <ShortlistTools candidate={id} />
      <Load query={q} empty={none}>
        {(list) => (
          <List>
            {list.map((o) => (
              <Row
                stack
                key={o.id}
                title={`${o.title}, ${o.company}`}
                sub={o.fit ? said(o.fit.text) : o.summary}
                meta={
                  <>
                    {o.grade && <span className="text-sm text-fg2">{t(GRADE[o.grade][1])}</span>}
                    <StateLabel state={o.state} words={OPPORTUNITY} />
                  </>
                }
                onOpen={() => openPanel("job-fit", o.id)}
              />
            ))}
          </List>
        )}
      </Load>
    </Section>
  );
}

export function Applications({ id }: { id: string }) {
  const q = useOp("careers.applications", { candidate_id: id }, { topics: TOPICS });
  return (
    <Section title={t("Applications")}>
      <Load query={q} empty={none}>
        {(list) => (
          <List>
            {list.map((a) => (
              <Row
                stack
                key={a.id}
                title={`${a.pack.title}, ${a.pack.company}`}
                sub={a.reference ? t("Employer's reference {ref}", { ref: a.reference }) : undefined}
                meta={<StateLabel state={a.state} words={APPLICATION} />}
                onOpen={() => openPanel("job-application", a.id)}
              />
            ))}
          </List>
        )}
      </Load>
    </Section>
  );
}

export function Documents({ id }: { id: string }) {
  const q = useOp("careers.documents", { candidate_id: id }, { topics: TOPICS });
  return (
    <Section title={t("Documents")}>
      <Load query={q} isEmpty={(l) => !l.some((d) => d.state !== "replaced")} empty={none}>
        {(list) => (
          <List>
            {list
              .filter((d) => d.state !== "replaced")
              .map((d) => (
                <Row
                  stack
                  key={d.id}
                  title={
                    d.kind === "cv"
                      ? t("CV, version {n}", { n: d.version })
                      : t("Cover letter, version {n}", { n: d.version })
                  }
                  sub={
                    d.problems.length
                      ? tn(
                          d.problems.length,
                          "1 line says more than they confirmed",
                          "{n} lines say more than they confirmed",
                        )
                      : tn(d.lines.length, "1 line", "{n} lines")
                  }
                  meta={<StateLabel state={d.state} words={DOCUMENT} />}
                  onOpen={d.file_id ? () => openPanel("file", d.file_id!) : undefined}
                />
              ))}
          </List>
        )}
      </Load>
    </Section>
  );
}

/** Emails to employers, as outreach keeps them. */
export function Emails({ id }: { id: string }) {
  const q = useOp("outreach.about", { type: "candidate", id }, { topics: TOPICS });
  return (
    <Section title={t("Emails")}>
      <Load query={q} isEmpty={(r) => r.sequences.length === 0} empty={none}>
        {(r) => (
          <>
            <p className="pb-2 text-sm text-fg2 nums">
              {[
                tn(r.sent, "1 sent", "{n} sent"),
                r.waiting > 0 && tn(r.waiting, "1 not gone yet", "{n} not gone yet"),
                r.replied > 0 && tn(r.replied, "1 answered", "{n} answered"),
              ]
                .filter(Boolean)
                .join(" · ")}
            </p>
            <List>
              {r.sequences.map((s) => (
                <Row
                  stack
                  key={s.id}
                  title={nice(s.purpose)}
                  sub={
                    s.last_sent_at ? t("Last sent {day}", { day: date(s.last_sent_at) }) : t("Not sent yet")
                  }
                  meta={<StateLabel state={s.state} />}
                  onOpen={() => openPanel("sequence", s.id)}
                />
              ))}
            </List>
          </>
        )}
      </Load>
    </Section>
  );
}

/** What they agreed to, and when. */
export function Consent({ c }: { c: Candidate }) {
  const q = useOp(
    "consent.history",
    { about: { type: "candidate", id: c.id }, limit: 20 },
    { topics: TOPICS },
  );
  return (
    <Section title={t("What they agreed to")}>
      {c.opted_out_at && (
        <p className="pb-2">
          <Status tone="quiet">{t("Asked us to stop on {day}", { day: date(c.opted_out_at) })}</Status>
        </p>
      )}
      <Load
        query={q}
        empty={
          c.consent_at ? (
            <p className="text-fg2">{t("Agreed on {day}", { day: date(c.consent_at) })}</p>
          ) : (
            <p className="text-mute">{t("Has not agreed yet")}</p>
          )
        }
      >
        {(list) => (
          <>
            {list[0]?.evidence.text && <p className="pb-2 text-fg2">"{list[0].evidence.text}"</p>}
            <List>
              {list.map((r) => (
                <Row
                  stack
                  key={r.id}
                  title={`${t(CHANNEL[r.channel ?? ""] ?? nice(r.channel ?? ""))} ${r.address}`}
                  sub={t(PURPOSE[r.purpose] ?? nice(r.purpose))}
                  meta={
                    <>
                      <Status tone={r.granted ? "done" : "quiet"}>
                        {r.granted ? t("Agreed") : t("Refused")}
                      </Status>
                      <span className="text-sm text-mute nums">{date(r.recorded_at)}</span>
                    </>
                  }
                />
              ))}
            </List>
          </>
        )}
      </Load>
    </Section>
  );
}

/** Their private page. The link is shown once, to the owner only, and making another ends the old one. */
export function PrivatePage({ c }: { c: Candidate }) {
  const known = useOwner() !== undefined;
  const owner = useMay("careers.page_link");
  const q = useOp("careers.page", { candidate_id: c.id }, { topics: TOPICS });
  const [link, setLink] = useState<{ url: string; reachable: boolean } | null>(null);
  const make = useAction("careers.page_link", { onSuccess: (l) => setLink(l) });
  const end = useAction("careers.page_revoke", { onSuccess: () => setLink(null) });
  return (
    <Section title={t("Their private page")}>
      <Load query={q}>
        {(p) => (
          <div className="flex flex-col gap-2">
            <p className="text-fg2">
              {p.live ? t("Live until {day}", { day: date(p.expires_at ?? 0) }) : t("No link yet")}
              {p.opened_at && ` · ${t("They opened it {day}", { day: date(p.opened_at) })}`}
              {p.answers > 0 && ` · ${tn(p.answers, "1 answer", "{n} answers")}`}
              {" · "}
              {tn(p.view.items.length, "1 thing on it", "{n} things on it")}
            </p>
            {!owner ? (
              known && <p className="text-sm text-mute">{t("Only the owner can make or end the link.")}</p>
            ) : link ? (
              <div className="flex flex-col gap-1.5 rounded-md bg-inner px-3 py-2.5">
                <p className="text-sm text-fg2">
                  {t("Copy it now. It is not shown again. Send it only to {name}.", { name: c.name })}
                </p>
                <p className="font-mono text-sm select-all wrap-anywhere">{link.url}</p>
                {!link.reachable && (
                  <Status tone="needs">{t("This link only works on this computer.")}</Status>
                )}
              </div>
            ) : (
              <div className="flex flex-wrap gap-2">
                <Button size="sm" busy={make.isPending} onClick={() => make.mutate({ candidate_id: c.id })}>
                  {p.live ? t("Make a new link") : t("Make a link")}
                </Button>
                {p.live && (
                  <Button
                    size="sm"
                    kind="ghost"
                    busy={end.isPending}
                    onClick={() => end.mutate({ candidate_id: c.id })}
                  >
                    {t("End the link")}
                  </Button>
                )}
              </div>
            )}
            {!link && owner && (
              <p className="text-sm text-mute">
                {p.live
                  ? t("A new link ends the old one. Whoever holds it can answer as them.")
                  : t("Whoever holds the link can answer as them.")}
              </p>
            )}
          </div>
        )}
      </Load>
    </Section>
  );
}
