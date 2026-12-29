/**
 * Today: what needs the owner, how the people are doing, and whether anything is wrong. Each thing
 * that needs a yes says what the yes does, and is answered from here.
 */
import { useQueries } from "@tanstack/react-query";
import { type ReactNode, useState } from "react";
import type { Application, Candidate, Flag, Todo } from "@/contracts";
import { opQuery, useAction, useEngine, useOp, useWorkspace } from "@/engine";
import { t, tn } from "@/i18n";
import { said } from "@/i18n/said";
import {
  Button,
  Empty,
  Field,
  List,
  Load,
  Row,
  Section,
  StateIcon,
  Status,
  Textarea,
  Time,
  toast,
  useNow,
  when,
} from "@/kit";
import { openPanel } from "@/shell/panel";
import { Link } from "@/shell/router";
import { useCan, useOwner } from "@/shell/role";
import { Frame } from "./frame";
import { at } from "./interviews";
import { ServiceConnections } from "./connections";
import { usePaymentFollowUp } from "./payment-review";
import { WhoIsThis, WhoseIsIt } from "./who";
import { OWNER_WORK, STAGE, TOPICS, flagWord, isLate, openDecisions } from "./words";

export default function TodayScreen() {
  const known = useOwner() !== undefined;
  const can = useCan();
  const people = useOp("careers.candidates", {}, { topics: TOPICS });
  const todos = useOp("careers.todos", {}, { topics: TOPICS });
  const flags = useOp("careers.flags", {}, { topics: TOPICS, enabled: can("careers.flags") });
  // Who wrote, and whose reply it is: asked only where this device may read them.
  const strangers = useOp("careers.strangers", {}, { topics: TOPICS, enabled: can("careers.strangers") });
  const unplaced = useOp(
    "careers.replies_unplaced",
    {},
    { topics: TOPICS, enabled: can("careers.replies_unplaced") },
  );
  const names = new Map((people.data ?? []).map((c) => [c.id, c] as const));
  const who = strangers.data ?? [];
  const whose = unplaced.data ?? [];
  // What has a row of its own is left out of the plain list, once that row is there.
  const shown = new Set([
    ...(strangers.data ? ["unknown_sender"] : []),
    ...(unplaced.data ? ["reply_match"] : []),
  ]);
  const open = openDecisions(flags.data, todos.data).filter((f) => !shown.has(f.kind));
  const yes = (todos.data ?? []).filter((x) => OWNER_WORK.has(x.kind));
  const work = (todos.data ?? []).filter((x) => !OWNER_WORK.has(x.kind));
  const waiting = useWaitingApplications(people.data ?? []);
  const count = open.length + yes.length + who.length + whose.length;
  const nothing = count === 0;
  return (
    <Frame>
      <ServiceConnections />
      <Load
        query={people}
        isEmpty={(all) => all.length === 0 && nothing}
        empty={
          <Empty title={t("Nobody is in the service yet")}>
            {t("People you take on, and sign-ups you pick, appear here.")}
          </Empty>
        }
      >
        {(all) => (
          <div>
            {known && !can("careers.flags") ? (
              <p className="text-fg2">{t("Decisions and approvals here are the owner's.")}</p>
            ) : (
              <Section title={t("Needs you")} aside={!nothing && <span className="nums">{count}</span>}>
                {flags.error ? (
                  <Load query={flags}>{() => null}</Load>
                ) : nothing && flags.data && todos.data ? (
                  <p className="py-2 text-fg2">
                    {all.some(ownerReminder) ? t("No decisions pending.") : t("Nothing needs you right now.")}
                  </p>
                ) : (
                  <List>
                    {yes.map((x) => (
                      <Approval key={x.id} todo={x} who={names.get(x.candidate_id ?? "")} />
                    ))}
                    {who.map((s) => (
                      <WhoIsThis
                        key={s.id}
                        s={s}
                        people={people.data ?? []}
                        may={can("careers.stranger_is")}
                      />
                    ))}
                    {whose.map((r) => (
                      <WhoseIsIt key={r.message_id} r={r} may={can("careers.reply_is")} />
                    ))}
                    {open.map((f) =>
                      f.kind === "money" && f.candidate_id ? (
                        <MoneyDecision
                          key={f.id}
                          flag={f}
                          candidate={f.candidate_id}
                          who={names.get(f.candidate_id)}
                        />
                      ) : (
                        <Decide key={f.id} flag={f} who={names.get(f.candidate_id ?? "")} />
                      ),
                    )}
                  </List>
                )}
              </Section>
            )}
            {waiting.length > 0 && (
              <Section
                title={t("Waiting for their yes")}
                aside={<span className="nums">{waiting.length}</span>}
              >
                <List>
                  {waiting.map((a) => {
                    const who = names.get(a.candidate_id);
                    return (
                      <Row
                        stack
                        key={a.id}
                        title={t("{name}: application to {company}", {
                          name: who?.name ?? "",
                          company: a.pack.company,
                        })}
                        sub={t("If they said yes to you directly, you can record it here.")}
                        meta={<Time at={a.created_at} />}
                        onOpen={() => openPanel("job-application", a.id)}
                      />
                    );
                  })}
                </List>
              </Section>
            )}
            <Trouble />
            <People all={all} reviews={yes.filter((x) => x.kind === "interview_review")} />
            {work.length > 0 && <Work work={work} names={names} />}
          </div>
        )}
      </Load>
    </Frame>
  );
}

/** Applications that wait for the candidate. Only people at that stage are asked about. */
function useWaitingApplications(people: Candidate[]): Application[] {
  const engine = useEngine();
  const ws = useWorkspace().id;
  const asked = people.filter((c) => c.stage === "awaiting_approval");
  const q = useQueries({
    queries: asked.map((c) => ({
      ...opQuery(engine, ws, "careers.applications", { candidate_id: c.id }, TOPICS),
    })),
  });
  return q.flatMap((r) => (r.data ?? []).filter((a) => a.state === "ready"));
}

/** An email or an application waiting for the owner's review. */
function Approval({ todo, who }: { todo: Todo; who?: Candidate }) {
  const data = (todo.data ?? {}) as { sequence_id?: string; application_id?: string; interview_id?: string };
  if (todo.kind === "interview_review") {
    const { company, starts_at } = todo.data as { company: string; starts_at: number };
    const interview = data.interview_id;
    const person = todo.candidate_id;
    return (
      <Row
        stack
        lead={<StateIcon tone="needs" />}
        title={t("Check the interview for {name}", { name: who?.name ?? t("Interview") })}
        sub={[company, at(starts_at), t("Not counted until checked")].join(" · ")}
        meta={<Time at={todo.created_at} />}
        onOpen={interview && person ? () => openPanel("job-interview", person + "~" + interview) : undefined}
      />
    );
  }
  if (todo.kind === "calendar") {
    const interview = data.interview_id;
    const person = todo.candidate_id;
    return (
      <Row
        stack
        lead={<StateIcon tone="needs" />}
        title={t("Check the calendar for {name}", { name: who?.name ?? t("Interview") })}
        sub={said(todo.detail)}
        meta={<Time at={todo.created_at} />}
        onOpen={interview && person ? () => openPanel("job-interview", person + "~" + interview) : undefined}
      />
    );
  }
  if (todo.kind === "check_application") {
    const { bridge, title, application_id } = todo.data as {
      bridge: boolean;
      title: string;
      application_id: string;
    };
    return (
      <Row
        stack
        lead={<StateIcon tone="needs" />}
        title={t("Check whether {name}’s application arrived", { name: who?.name ?? t("Someone") })}
        sub={
          <span className="whitespace-normal wrap-anywhere">
            {title} · {said(todo.detail)}
          </span>
        }
        actions={
          <Button size="sm" onClick={() => openPanel("job-application", application_id)}>
            {bridge ? t("Check application status") : t("Did it arrive")}
          </Button>
        }
        showActions
      />
    );
  }
  const email = todo.kind === "release_email";
  return (
    <Row
      stack
      lead={<StateIcon tone="needs" />}
      title={
        email
          ? t("Review an employer email for {name}", { name: who?.name ?? t("Someone") })
          : t("{name} said yes to an application", { name: who?.name ?? t("Someone") })
      }
      sub={said(todo.detail)}
      meta={<Time at={todo.created_at} />}
      actions={
        <Button
          size="sm"
          onClick={() =>
            email ? openPanel("job-email", todo.id) : openPanel("job-application", data.application_id ?? "")
          }
        >
          {t("Read it")}
        </Button>
      }
      showActions
    />
  );
}

type Decision = { flag: Flag; who?: Candidate };

function MoneyDecision({ candidate, ...props }: Decision & { candidate: string }) {
  const { payment, error } = usePaymentFollowUp(candidate, props.flag.id);
  return <Decide {...props} payment={payment} error={error} />;
}

/** Something only a person should decide. The decision is kept in the owner's own words. */
function Decide({ flag, who, payment, error }: Decision & { payment?: ReactNode; error?: ReactNode }) {
  const [open, setOpen] = useState(false);
  const [words, setWords] = useState("");
  const decide = useAction("careers.flag_decide", {
    onSuccess: () => {
      toast({ title: t("Decision kept"), tone: "done" });
      setOpen(false);
    },
  });
  const now = useNow();
  const may = useCan()("careers.flag_decide");
  const late = flag.deadline_at < now;
  return (
    <Row
      stack
      lead={<StateIcon tone="needs" />}
      title={said(flag.summary)}
      sub={
        who && !flag.summary.includes(who.name) ? `${flagWord(flag.kind)} · ${who.name}` : flagWord(flag.kind)
      }
      meta={
        late ? (
          <Status tone="needs">{t("Late")}</Status>
        ) : (
          <span className="text-sm text-mute">{t("Answer by {time}", { time: when(flag.deadline_at) })}</span>
        )
      }
      actions={
        may &&
        !open && (
          <Button size="sm" onClick={() => setOpen(true)}>
            {payment ? t("Add a note") : t("Decide")}
          </Button>
        )
      }
      showActions
    >
      {error ?? payment}
      {open && (
        <form
          className="flex flex-col gap-3 pb-4 pl-10 narrow:pl-0"
          onSubmit={(e) => {
            e.preventDefault();
            if (words.trim()) decide.mutate({ id: flag.id, decision: words.trim() });
          }}
        >
          <Field
            label={t("What you decided")}
            hint={
              payment
                ? t("Saving a note closes this reminder. Only the payment provider can confirm payment.")
                : t("It is kept with this, in your words, and this leaves the list.")
            }
            error={decide.error?.message}
          >
            <Textarea autoFocus value={words} onChange={(e) => setWords(e.target.value)} />
          </Field>
          <div className="flex gap-2">
            <Button
              type="submit"
              kind="primary"
              busy={decide.isPending}
              why={!words.trim() && t("Write what you decided first.")}
            >
              {payment ? t("Save note and close reminder") : t("Keep this decision")}
            </Button>
            <Button kind="ghost" onClick={() => setOpen(false)}>
              {t("Cancel")}
            </Button>
          </div>
        </form>
      )}
    </Row>
  );
}

function ownerReminder(c: Candidate) {
  if (c.is_test || c.stage === "closed" || c.clock !== "running" || c.waiting_on !== "us") return;
  return c.waiting_for?.trim();
}

/** How the people are doing, in one line, and who is late. */
function People({ all, reviews }: { all: Candidate[]; reviews: Todo[] }) {
  const now = useNow();
  const active = all.filter((c) => c.stage !== "closed" && !c.is_test);
  const late = active
    .filter((c) => isLate(c, now))
    .sort((a, b) => (a.deadline_at ?? 0) - (b.deadline_at ?? 0));
  const paused = active.filter((c) => c.clock === "paused");
  // The interview stage defaults to a third-party wait. A booking under
  // review needs us first, even when an employer has already answered.
  const checking = new Set(reviews.map((x) => x.candidate_id));
  const running = active.filter((c) => c.clock === "running");
  const next = (c: Candidate) => {
    if (checking.has(c.id)) return "review";
    if (c.stage === "interview" && c.waiting_on === "third_party" && !c.waiting_for) return "interview";
    return c.waiting_on;
  };
  const action = (c: Candidate) => !checking.has(c.id) && ownerReminder(c);
  const upcoming = running.filter((c) => action(c) && !isLate(c, now));
  const by = (on: string) => running.filter((c) => next(c) === on).length;
  const parts = [
    [by("review"), "1 with a booking to check", "{n} with bookings to check"],
    [by("us"), "1 waiting for us", "{n} waiting for us"],
    [by("candidate"), "1 waiting for them", "{n} waiting for them"],
    [by("third_party"), "1 waiting for an employer", "{n} waiting for an employer"],
    [by("interview"), "1 interviewing", "{n} interviewing"],
    [paused.length, "1 paused", "{n} paused"],
  ] as const;
  return (
    <Section title={t("Your people")} aside={<Link to="/careers/people">{t("See everyone")}</Link>}>
      <p className="py-1 text-fg2">
        <span className="nums">
          {tn(active.length, "1 person in the service", "{n} people in the service")}
        </span>
        {parts.map(
          ([n, one, many]) =>
            n > 0 && (
              <span key={one} className="nums">
                {" · "}
                {tn(n, one, many)}
              </span>
            ),
        )}
      </p>
      {upcoming.length > 0 && (
        <List>
          {upcoming.map((c) => (
            <Row
              key={c.id}
              stack
              title={c.name}
              sub={<span className="whitespace-normal wrap-anywhere">{action(c)}</span>}
              to={`/careers/people/${c.id}`}
            />
          ))}
        </List>
      )}
      {late.length > 0 && (
        <List aria-label={t("Late")}>
          {late.map((c) => (
            <Row
              stack
              key={c.id}
              title={c.name}
              sub={<span className="whitespace-normal wrap-anywhere">{action(c) || t(STAGE[c.stage])}</span>}
              meta={
                <Status tone="needs">{t("Late since {when}", { when: when(c.deadline_at ?? now) })}</Status>
              }
              to={`/careers/people/${c.id}`}
            />
          ))}
        </List>
      )}
      {late.length === 0 && active.length > 0 && <p className="text-mute">{t("Nobody is late.")}</p>}
    </Section>
  );
}

/** Work that came due for whoever runs the service. Marking one done sends nothing. */
function Work({ work, names }: { work: Todo[]; names: Map<string, Candidate> }) {
  const [all, setAll] = useState(false);
  const finish = useAction("careers.todo_finish");
  const may = useCan()("careers.todo_finish");
  const shown = all ? work : work.slice(0, 5);
  return (
    <Section title={t("Work in hand")} aside={<span className="nums">{work.length}</span>}>
      <List>
        {shown.map((x) => {
          const who = names.get(x.candidate_id ?? "");
          return (
            <Row
              stack
              key={x.id}
              title={said(x.detail)}
              sub={who?.name}
              meta={<Time at={x.created_at} />}
              actions={
                may && (
                  <Button
                    size="sm"
                    kind="ghost"
                    busy={finish.isPending && finish.variables?.id === x.id}
                    title={t("Marks it done. Nothing is sent.")}
                    onClick={() => finish.mutate({ id: x.id })}
                  >
                    {t("Mark done")}
                  </Button>
                )
              }
              to={who ? `/careers/people/${who.id}` : undefined}
            />
          );
        })}
      </List>
      {work.length > 5 && (
        <Button kind="ghost" size="sm" className="mt-2" onClick={() => setAll(!all)}>
          {all ? t("Show fewer") : tn(work.length - 5, "Show 1 more", "Show {n} more")}
        </Button>
      )}
      <p className="mt-2 text-sm text-mute">{t("Marking work done sends nothing.")}</p>
    </Section>
  );
}

/** What is wrong with the service itself, only when something is. */
function Trouble() {
  const cover = useOp("careers.sources_coverage", {}, { topics: TOPICS });
  const c = cover.data;
  if (!c || c.failing + c.blocked === 0) return null;
  return (
    <Section title={t("Something is wrong")}>
      <List>
        <Row
          stack
          lead={<StateIcon tone="trouble" />}
          title={tn(c.failing + c.blocked, "1 job site cannot be read", "{n} job sites cannot be read")}
          sub={t("New jobs from them are not being found.")}
          to="/careers/jobs"
        />
      </List>
    </Section>
  );
}
