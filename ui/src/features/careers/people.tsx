/**
 * Everyone in the service, grouped by where they are, in the order the work goes. Who is late says
 * since when. Sign-ups waiting to be taken on are a view of their own.
 */
import { Plus } from "lucide-react";
import { type FormEvent, useState } from "react";
import type { Candidate, Lead } from "@/contracts";
import { useAction, useOp } from "@/engine";
import { t } from "@/i18n";
import {
  Button,
  Checkbox,
  Dialog,
  Empty,
  ErrorNote,
  Field,
  Input,
  List,
  Load,
  Row,
  SearchField,
  Section,
  Segmented,
  Status,
  Time,
  date,
  useNow,
  when,
} from "@/kit";
import { useCan, useMay, useOwner } from "@/shell/role";
import { go, useQueryValue } from "@/shell/router";
import { Frame } from "./frame";
import { STAGE, STAGES, TOPICS, WAITING, isLate } from "./words";

export default function PeopleScreen() {
  const add = useMay("careers.candidate_create");
  const [show, setShow] = useQueryValue("show");
  const [q, setQ] = useQueryValue("q");
  const view = show ?? "now";
  return (
    <Frame
      actions={add && <AddPerson />}
      tools={
        <>
          <SearchField
            value={q ?? ""}
            onChange={(v) => setQ(v || null)}
            placeholder={t("Find a person")}
            className="w-64 narrow:w-full"
          />
          <Segmented
            label={t("Show")}
            value={view}
            onChange={(v) => setShow(v === "now" ? null : v)}
            options={[
              { value: "now", label: t("In the service") },
              { value: "finished", label: t("Finished") },
              { value: "signups", label: t("Sign-ups") },
            ]}
          />
        </>
      }
    >
      {view === "signups" ? <SignUps q={q ?? ""} /> : <Everyone q={q ?? ""} finished={view === "finished"} />}
    </Frame>
  );
}

const matches = (
  c: { name: string; ref: string; phone?: string | null; email?: string | null },
  q: string,
) => {
  const s = q.trim().toLowerCase();
  return (
    !s ||
    c.name.toLowerCase().includes(s) ||
    c.ref === s ||
    (c.email ?? "").toLowerCase().includes(s) ||
    (c.phone ?? "").replace(/\s/g, "").includes(s.replace(/\s/g, ""))
  );
};

function Everyone({ q, finished }: { q: string; finished: boolean }) {
  const people = useOp("careers.candidates", {}, { topics: TOPICS });
  const now = useNow();
  const add = useMay("careers.candidate_create");
  return (
    <Load
      query={people}
      empty={
        <Empty title={t("Nobody is in the service yet")} action={add && <AddPerson />}>
          {t("Take someone on here, or pick a sign-up.")}
        </Empty>
      }
    >
      {(all) => {
        const shown = all.filter((c) => (c.stage === "closed") === finished && matches(c, q));
        if (!shown.length)
          return (
            <Empty
              title={
                q
                  ? t("Nobody matches")
                  : finished
                    ? t("Nobody has finished yet")
                    : t("Nobody is in the service now")
              }
            />
          );
        const late = shown.filter((c) => isLate(c, now));
        return (
          <div>
            {late.length > 0 && (
              <Section title={t("Late")} aside={<span className="nums">{late.length}</span>}>
                <List>
                  {late.map((c) => (
                    <Person key={c.id} c={c} now={now} />
                  ))}
                </List>
              </Section>
            )}
            {STAGES.map((s) => {
              const here = shown.filter((c) => c.stage === s && !isLate(c, now));
              if (!here.length) return null;
              return (
                <Section key={s} title={t(STAGE[s])} aside={<span className="nums">{here.length}</span>}>
                  <List>
                    {here.map((c) => (
                      <Person key={c.id} c={c} now={now} />
                    ))}
                  </List>
                </Section>
              );
            })}
          </div>
        );
      }}
    </Load>
  );
}

function Person({ c, now }: { c: Candidate; now: number }) {
  const late = isLate(c, now);
  const sub =
    c.stage === "closed"
      ? c.close_reason
      : c.clock === "paused"
        ? t("Paused: {why}", { why: c.pause_reason ?? "" })
        : [late && t(STAGE[c.stage]), c.waiting_on && t(WAITING[c.waiting_on]), c.waiting_for]
            .filter(Boolean)
            .join(" · ");
  return (
    <Row
      stack
      title={
        <>
          {c.name}
          {c.is_test && <span className="ml-2 text-sm font-normal text-mute">{t("test")}</span>}
        </>
      }
      sub={sub}
      meta={
        late ? (
          <Status tone="needs">{t("Late since {when}", { when: when(c.deadline_at ?? now) })}</Status>
        ) : (
          <span className="text-sm text-mute">{t("Since {day}", { day: date(c.stage_at) })}</span>
        )
      }
      to={`/careers/people/${c.id}`}
    />
  );
}

/** People who signed up and wait to be taken on. Taking one on invites them; nothing else is sent. */
function SignUps({ q }: { q: string }) {
  const leads = useOp("careers.leads", {}, { topics: TOPICS });
  const score = useAction("careers.lead_score");
  const owner = useOwner();
  const mayScore = useMay("careers.lead_score");
  return (
    <Load query={leads} empty={<Empty title={t("No sign-ups waiting")} />}>
      {(all) => {
        const shown = all.filter(
          (l) =>
            (l.state === "new" || l.state === "scored" || l.state === "flagged") &&
            matches({ ...l, email: null }, q),
        );
        if (!shown.length) return <Empty title={q ? t("Nobody matches") : t("No sign-ups waiting")} />;
        return (
          <Section
            title={t("Waiting to be taken on")}
            aside={
              <div className="flex items-center gap-2">
                <span className="nums">{shown.length}</span>
                {owner && mayScore && shown.some((l) => l.state === "new") && (
                  <Button
                    size="sm"
                    busy={score.isPending}
                    onClick={() => score.mutate({})}
                    title={t("Score all new sign-ups without inviting anyone.")}
                  >
                    {t("Score new sign-ups")}
                  </Button>
                )}
              </div>
            }
          >
            <List>
              {shown.map((l) => (
                <SignUp key={l.id} l={l} owner={owner === true} />
              ))}
            </List>
          </Section>
        );
      }}
    </Load>
  );
}

function scoreReason(line: string) {
  const points = line.lastIndexOf(": ");
  return points < 0 ? line : t(line.slice(0, points)) + line.slice(points);
}

function SignUp({ l, owner }: { l: Lead; owner: boolean }) {
  const pick = useAction("careers.lead_pick", { onSuccess: (c) => go(`/careers/people/${c.id}`) });
  const clear = useAction("careers.lead_clear");
  const can = useCan();
  const review = { id: l.id, expected_revision: "revision" in l ? l.revision : undefined };
  const form = l.form;
  const about = [form.current_role, form.current_company, form.city].filter(Boolean).join(", ");
  return (
    <Row
      stack
      title={l.name}
      sub={about}
      meta={
        <>
          {l.state === "scored" && l.grade && (
            <span className="text-sm text-fg2">
              {t("Score {grade}", { grade: l.grade })} · {t("{n} points", { n: l.points })}
            </span>
          )}
          <Time at={l.created_at} />
        </>
      }
      actions={
        !owner ||
        !can(l.state === "flagged" ? "careers.lead_clear" : "careers.lead_pick") ? undefined : l.state ===
          "flagged" ? (
          <Button
            size="sm"
            busy={clear.isPending}
            onClick={() => clear.mutate(review)}
            title={t("Lets this sign-up be taken on. Nothing is sent.")}
          >
            {t("It is fine")}
          </Button>
        ) : (
          <Button
            size="sm"
            busy={pick.isPending}
            onClick={() => pick.mutate(review)}
            title={t("Invites them to agree to take part.")}
          >
            {t("Take on")}
          </Button>
        )
      }
      showActions
    >
      {l.state === "flagged" && (
        <div className="break-words pb-2 text-sm text-fg2">
          {t("Check this sign-up before taking them on.")} {l.flagged}
        </div>
      )}
      {l.state === "scored" && l.breakdown.length > 0 && (
        <div className="nums pb-2 text-sm text-fg2">{l.breakdown.map(scoreReason).join(" · ")}</div>
      )}
    </Row>
  );
}

/** Taking someone on directly. They are asked to agree before anything else happens. */
export function AddPerson() {
  const [open, setOpen] = useState(false);
  const blank = { name: "", phone: "", email: "", test: false };
  const [f, setF] = useState(blank);
  const add = useAction("careers.candidate_create", {
    quiet: true,
    onSuccess: (c) => {
      setOpen(false);
      setF(blank);
      go(`/careers/people/${c.id}`);
    },
  });
  const submit = (e: FormEvent) => {
    e.preventDefault();
    add.mutate({
      name: f.name.trim(),
      phone: f.phone.trim() || null,
      email: f.email.trim() || null,
      is_test: f.test,
    });
  };
  return (
    <>
      <Button icon={Plus} onClick={() => setOpen(true)}>
        {t("Add a person")}
      </Button>
      <Dialog
        open={open}
        onOpenChange={setOpen}
        title={t("Add a person")}
        about={t("They are asked to agree before anything is done for them.")}
        actions={
          <>
            <Button onClick={() => setOpen(false)}>{t("Cancel")}</Button>
            <Button
              kind="primary"
              type="submit"
              form="add-person"
              busy={add.isPending}
              why={
                !f.name.trim()
                  ? t("Type a name first")
                  : !f.phone.trim() && !f.email.trim() && t("Give a phone number or an email")
              }
            >
              {t("Add")}
            </Button>
          </>
        }
      >
        <form id="add-person" onSubmit={submit} className="flex flex-col gap-3">
          <Field label={t("Name")}>
            <Input autoFocus required value={f.name} onChange={(e) => setF({ ...f, name: e.target.value })} />
          </Field>
          <Field label={t("Phone")}>
            <Input
              type="tel"
              inputMode="tel"
              value={f.phone}
              onChange={(e) => setF({ ...f, phone: e.target.value })}
            />
          </Field>
          <Field label={t("Email")}>
            <Input type="email" value={f.email} onChange={(e) => setF({ ...f, email: e.target.value })} />
          </Field>
          <Checkbox
            checked={f.test}
            onChange={(v) => setF({ ...f, test: v })}
            label={t("A test person, left out of every number")}
          />
          {add.error && <ErrorNote error={add.error} />}
        </form>
      </Dialog>
    </>
  );
}
