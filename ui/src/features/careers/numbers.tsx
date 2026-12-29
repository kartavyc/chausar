/**
 * Numbers: how the job-search service is doing, counted from records. What needs the owner first,
 * then the people by stage and how many went on from each stage, the work done for them, the money,
 * and what each assistant did. Every figure opens the people or the screen behind it; a share is given
 * only over ten people and always with the counts; what is not known says so.
 */
import { PaymentReviews, usePaymentReviews } from "./payment-review";
import { useOp } from "@/engine";
import { t, tn } from "@/i18n";
import { List, Load, Row, Section } from "@/kit";
import { openPanel } from "@/shell/panel";
import { Frame } from "./frame";
import { STAGE, TOPICS } from "./words";

/** The way through the service as the engine counts it (`careers.figures`). */
const STEP_WORDS: Record<string, string> = {
  picked: "Invited",
  opted_in: "Agreed to take part",
  onboarded: "Profile confirmed",
  targets_approved: "Chose jobs",
  sent: "Applied",
  replied: "An employer replied",
  interview: "Interview",
};

const n = (x: number) => <span className="nums">{x}</span>;

/** Millionths of a unit as money, as precise as a small cost needs. */
export function micros(m: number, currency: string): string {
  return new Intl.NumberFormat(undefined, {
    style: "currency",
    currency,
    maximumFractionDigits: m < 1_000_000 ? 4 : 2,
  }).format(m / 1_000_000);
}

export default function NumbersScreen() {
  const numbers = useOp("careers.numbers", {}, { topics: TOPICS });
  const figures = useOp("careers.figures", {}, { topics: TOPICS });
  const waiting = useOp("careers.applications_waiting", {}, { topics: TOPICS });
  const terms = useOp("careers.terms", {}, { topics: TOPICS });
  return (
    <Frame title={t("Numbers")}>
      <Load query={numbers}>
        {(num) => {
          const owed = (waiting.data ?? []).filter((w) => w.waiting_for === "owner").length;
          const theirs = (waiting.data ?? []).filter((w) => w.waiting_for === "candidate").length;
          return (
            <div>
              <Section title={t("Needs you")}>
                <List>
                  <Row
                    title={t("To decide")}
                    sub={t("Questions and problems only you can settle")}
                    meta={n(num.open_flags)}
                    to="/careers"
                  />
                  <Row
                    title={t("Applications to send or hand over")}
                    sub={t("The person said yes; you send it")}
                    meta={n(owed)}
                    onOpen={() => openPanel("job-numbers", "waiting:owner")}
                  />
                  <Row
                    title={t("Waiting on us")}
                    meta={n(num.waiting_on_us)}
                    onOpen={() => openPanel("job-numbers", "on:us")}
                  />
                </List>
              </Section>

              <Section title={t("Waiting on others")}>
                <List>
                  <Row
                    title={t("Waiting on the person")}
                    sub={tn(
                      theirs,
                      "1 application waits for their yes",
                      "{n} applications wait for their yes",
                    )}
                    meta={n(num.waiting_on_candidate)}
                    onOpen={() => openPanel("job-numbers", "on:candidate")}
                  />
                  <Row
                    title={t("Waiting on an employer or someone else")}
                    meta={n(num.waiting_on_others)}
                    onOpen={() => openPanel("job-numbers", "on:third_party")}
                  />
                </List>
              </Section>

              <Load query={figures}>
                {(f) => (
                  <>
                    <Section title={t("People by stage")} aside={n(num.candidates)}>
                      <List>
                        {f.stages.map((s) => (
                          <Row
                            key={s.stage}
                            title={t(STAGE[s.stage as keyof typeof STAGE] ?? s.stage)}
                            meta={n(s.people.length)}
                            onOpen={() => openPanel("job-numbers", `stage:${s.stage}`)}
                          />
                        ))}
                      </List>
                    </Section>

                    <Section title={t("From one stage to the next")}>
                      <p className="text-sm text-mute">
                        {t(
                          "Of the people who reached a stage, how many went further. A share is given from ten people on.",
                        )}
                      </p>
                      <List>
                        {f.steps.map((s, i) => (
                          <Row
                            key={s.from}
                            title={t("{from}, then {to}", {
                              from: t(STEP_WORDS[s.from] ?? s.from),
                              to: t(STEP_WORDS[s.to] ?? s.to).toLowerCase(),
                            })}
                            sub={
                              s.reached.length === 0
                                ? t("Nobody reached this stage yet")
                                : s.share === null || s.share === undefined
                                  ? t("Too few people for a share")
                                  : t("{share}%", { share: s.share })
                            }
                            meta={
                              <span className="nums">
                                {t("{on} of {all}", { on: s.went_on.length, all: s.reached.length })}
                              </span>
                            }
                            onOpen={
                              s.reached.length ? () => openPanel("job-numbers", `step:${i}`) : undefined
                            }
                          />
                        ))}
                      </List>
                      {f.without_history.length > 0 && (
                        <List>
                          <Row
                            title={tn(
                              f.without_history.length,
                              "1 person is left out: their history came over incomplete",
                              "{n} people are left out: their history came over incomplete",
                            )}
                            onOpen={() => openPanel("job-numbers", "history")}
                          />
                        </List>
                      )}
                    </Section>

                    <Section title={t("Work done")}>
                      <List>
                        <Row title={t("Emails sent")} meta={n(num.emails_sent)} to="/careers/messages" />
                        <Row
                          title={t("Applications sent, with proof")}
                          meta={n(num.applications_confirmed)}
                          to="/careers/jobs"
                        />
                        <Row
                          title={t("Applications on the person's word")}
                          meta={n(num.applications_reported)}
                          to="/careers/jobs"
                        />
                        <Row
                          title={t("Answers from employers")}
                          meta={n(num.replies)}
                          to="/careers/messages"
                        />
                        <Row
                          title={t("Interviews")}
                          sub={t("One per job and round, with a dated reference")}
                          meta={n(num.interviews)}
                          to="/careers/people"
                        />
                        {num.interviews_to_check > 0 && (
                          <Row
                            title={t("Interviews to check")}
                            sub={t("Excluded from the interview total.")}
                            meta={n(num.interviews_to_check)}
                            to="/careers"
                          />
                        )}
                        <Row
                          title={t("Offers, with proof")}
                          meta={n(num.offers_proven)}
                          to="/careers/people"
                        />
                        <Row
                          title={t("Offers on the person's word")}
                          meta={n(num.offers_reported)}
                          to="/careers/people"
                        />
                      </List>
                    </Section>

                    <Money terms={terms.data} assistants={f.assistants} old={f.old_costs} />

                    <PaymentReviews />

                    <Section title={t("Assistants")}>
                      {f.assistants.length === 0 ? (
                        <p className="py-1 text-fg2">{t("No assistant works in the service yet.")}</p>
                      ) : (
                        <List>
                          {f.assistants.map((a) => (
                            <Row
                              key={a.agent_id}
                              title={a.name}
                              sub={
                                <>
                                  {tn(a.runs, "1 piece of work", "{n} pieces of work")}
                                  {a.runs_failed > 0 && `, ${tn(a.runs_failed, "1 stopped", "{n} stopped")}`}
                                  {" · "}
                                  {t(
                                    "asked you {asked}: {yes} yes, {no} no, {gone} unanswered, {open} waiting",
                                    {
                                      asked: a.asked,
                                      yes: a.said_yes,
                                      no: a.refused,
                                      gone: a.not_answered,
                                      open: a.waiting,
                                    },
                                  )}
                                </>
                              }
                              to={`/agents/${a.agent_id}`}
                            />
                          ))}
                        </List>
                      )}
                      <p className="mt-2 text-sm text-mute">
                        {t(
                          "Whether you changed something before saying yes is not recorded yet, so it is not counted.",
                        )}
                      </p>
                    </Section>
                  </>
                )}
              </Load>

              <Reports />
            </div>
          );
        }}
      </Load>
    </Frame>
  );
}

type Figures = NonNullable<ReturnType<typeof useFigures>["data"]>;
const useFigures = () => useOp("careers.figures", {});

function Money({
  terms,
  assistants,
  old,
}: {
  terms: { term: string; is_set: boolean; candidate_id?: string | null }[] | undefined;
  assistants: Figures["assistants"];
  old: Figures["old_costs"];
}) {
  const { rows } = usePaymentReviews();
  const price = terms?.some((x) => x.term === "price" && x.is_set && !x.candidate_id);
  const known = assistants.filter((a) => a.cost_micros !== null && a.cost_micros !== undefined);
  const spent = known.reduce((s, a) => s + (a.cost_micros ?? 0), 0);
  const runs = assistants.reduce((s, a) => s + a.runs, 0);
  const unknown = assistants.reduce((s, a) => s + a.runs_without_cost, 0);
  return (
    <Section title={t("Money")}>
      <List>
        <Row title={t("Price")} sub={price ? t("Decided") : t("No price decided yet")} to="/careers/terms" />
        <Row
          title={t("Fees received and still open")}
          sub={
            rows?.length
              ? t("See each payment check below. The full amount due is unknown.")
              : t("Fees are unknown. Linked payment records still need provider verification.")
          }
        />
        <Row
          title={t("What the AI cost")}
          sub={
            runs === 0
              ? t("No work done by an assistant yet")
              : unknown === runs
                ? t("Not known: the AI service did not say what the work cost.")
                : unknown > 0
                  ? tn(
                      unknown,
                      "1 piece of work did not say what it cost",
                      "{n} pieces of work did not say what they cost",
                    )
                  : t("As the AI service reported it")
          }
          meta={known.length > 0 ? <span className="nums">{micros(spent, "USD")}</span> : undefined}
        />
        <Row title={t("What is left")} sub={t("Not known until the fees are known.")} />
        {old.map((o) => (
          <Row
            key={`${o.kind}:${o.currency}`}
            title={t("Before Chausar: {kind}", { kind: o.kind })}
            sub={tn(o.entries, "1 entry from the old service", "{n} entries from the old service")}
            meta={<span className="nums">{micros(o.micros, o.currency)}</span>}
          />
        ))}
      </List>
    </Section>
  );
}

/** Each person's weekly report, as they get it. Only reports already made: looking makes none. */
function Reports() {
  const people = useOp("careers.candidates", {}, { topics: TOPICS });
  const live = (people.data ?? []).filter((p) => p.stage !== "closed");
  if (!live.length) return null;
  return (
    <Section title={t("Weekly reports")}>
      <List>
        {live.map((p) => (
          <Row
            key={p.id}
            title={p.name}
            sub={t("Read it as they get it")}
            onOpen={() => openPanel("job-report", p.id)}
          />
        ))}
      </List>
    </Section>
  );
}
