/**
 * Where jobs come from and what is open now. Each employer's page is read on a schedule; one that
 * cannot be read says why, so nobody thinks its jobs were looked at.
 */
import { Plus } from "lucide-react";
import { type FormEvent, useState } from "react";
import type { JobSource } from "@/contracts";
import { useAction, useOp } from "@/engine";
import { t, tn } from "@/i18n";
import { said } from "@/i18n/said";
import {
  Button,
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
  StateLabel,
  date,
  money,
  when,
} from "@/kit";
import { useQueryValue } from "@/shell/router";
import { openPanel } from "@/shell/panel";
import { useCan, useOwner } from "@/shell/role";
import { AddPosting } from "./matching";
import { Frame } from "./frame";
import { ROLE, SOURCE, TOPICS } from "./words";

export default function JobsScreen() {
  const can = useCan();
  return (
    <Frame
      actions={
        <>
          {can("careers.role_add") && <AddPosting />}
          {can("careers.sources_add") && <AddSource />}
        </>
      }
    >
      <Sources />
      <Roles />
    </Frame>
  );
}

function Sources() {
  const known = useOwner() !== undefined;
  const can = useCan();
  const cover = useOp("careers.sources_coverage", {}, { topics: TOPICS });
  const sources = useOp("careers.sources", {}, { topics: TOPICS });
  return (
    <Section title={t("Where jobs come from")}>
      {sources.data && sources.data.length > 0 && (
        <p className="pb-2 text-fg2 nums">
          {[
            tn(sources.data.length, "1 employer", "{n} employers"),
            ...counts(sources.data),
            cover.data && tn(cover.data.open_roles, "1 open job", "{n} open jobs"),
          ]
            .filter(Boolean)
            .join(" · ")}
        </p>
      )}
      <Load
        query={sources}
        empty={
          <Empty title={t("No employers' pages yet")}>
            {t("Add an employer's job board or careers page. It is read every day for new jobs.")}
          </Empty>
        }
      >
        {(all) => (
          <List>
            {all.map((s) => (
              <Source key={s.id} s={s} />
            ))}
          </List>
        )}
      </Load>
      {known && !can("careers.sources_add") && (
        <p className="mt-2 text-sm text-mute">
          {t("Only the owner can add employers or turn them on and off.")}
        </p>
      )}
    </Section>
  );
}

function counts(all: JobSource[]): string[] {
  const n = (f: (s: JobSource) => boolean) => all.filter(f).length;
  const fine = n((s) => s.state === "active" && !!s.last_ok_at);
  const bad = n((s) => s.state === "failing" || s.state === "blocked");
  const fresh = n((s) => s.state === "active" && !s.last_ok_at);
  const off = n((s) => s.state === "off");
  return [
    fine > 0 && tn(fine, "1 read fine", "{n} read fine"),
    bad > 0 && tn(bad, "1 cannot be read", "{n} cannot be read"),
    fresh > 0 && tn(fresh, "1 not read yet", "{n} not read yet"),
    off > 0 && tn(off, "1 turned off", "{n} turned off"),
  ].filter((x): x is string => !!x);
}

function Source({ s }: { s: JobSource }) {
  const can = useCan();
  const off = useAction("careers.sources_off");
  const on = useAction("careers.sources_on");
  const sub =
    s.state === "failing" || s.state === "blocked"
      ? s.last_error
        ? said(s.last_error)
        : t("Cannot be read")
      : s.last_ok_at
        ? t("Read {when} · {n} open", { when: when(s.last_ok_at), n: s.open_roles })
        : s.state === "off"
          ? t("Turned off")
          : t("Not read yet");
  return (
    <Row
      stack
      title={s.company}
      sub={
        <>
          <span className="block">{sub}</span>
          <span className="block text-mute wrap-anywhere">
            {s.platform === "website" ? s.slug : `${s.platform}: ${s.slug}`}
          </span>
        </>
      }
      meta={
        <>
          {s.state === "blocked" && s.resume_at && (
            <span className="text-sm text-mute">{t("Tried again {day}", { day: date(s.resume_at) })}</span>
          )}
          <StateLabel state={s.state} words={SOURCE} />
        </>
      }
      actions={
        can(s.state === "off" ? "careers.sources_on" : "careers.sources_off") &&
        (s.state === "off" ? (
          <Button size="sm" kind="ghost" busy={on.isPending} onClick={() => on.mutate({ id: s.id })}>
            {t("Turn on")}
          </Button>
        ) : (
          <Button
            size="sm"
            kind="ghost"
            busy={off.isPending}
            title={t("Stops reading this page. Its jobs stay until they close.")}
            onClick={() => off.mutate({ id: s.id })}
          >
            {t("Turn off")}
          </Button>
        ))
      }
    />
  );
}

function Roles() {
  const [q, setQ] = useQueryValue("q");
  const [all, setAll] = useState(false);
  const roles = useOp(
    "careers.roles",
    { search: q || null, all, limit: 200 },
    { topics: TOPICS, keep: true },
  );
  return (
    <Section
      title={all ? t("All jobs") : t("Open jobs")}
      aside={
        <Button kind="ghost" size="sm" onClick={() => setAll(!all)}>
          {all ? t("Only open ones") : t("Also closed and old ones")}
        </Button>
      }
    >
      <SearchField
        value={q ?? ""}
        onChange={(v) => setQ(v || null)}
        placeholder={t("Title, company or city")}
        className="mb-2 w-72 narrow:w-full"
      />
      <Load
        query={roles}
        empty={
          <Empty title={q ? t("No job matches") : t("No open jobs yet")}>
            {!q && t("Jobs appear here once an employer's page has been read.")}
          </Empty>
        }
      >
        {(list) => (
          <List>
            {list.map((r) => (
              <Row
                stack
                key={r.id}
                title={`${r.title}, ${r.company}`}
                onOpen={() => openPanel("job-posting", r.id)}
                sub={[
                  r.city,
                  r.remote && t(REMOTE[r.remote] ?? r.remote),
                  r.salary_min && r.salary_max
                    ? `${money(r.salary_min)} to ${money(r.salary_max)}`
                    : r.salary_min && money(r.salary_min),
                ]
                  .filter(Boolean)
                  .join(" · ")}
                meta={
                  <>
                    <span className="text-sm text-mute">{t("Posted {day}", { day: date(r.posted_at) })}</span>
                    {r.state !== "open" && <StateLabel state={r.state} words={ROLE} />}
                  </>
                }
              />
            ))}
          </List>
        )}
      </Load>
    </Section>
  );
}

const REMOTE: Record<string, string> = { remote: "Remote", hybrid: "Hybrid", onsite: "In the office" };

/** An employer's job board or careers page, read every day from now on. */
function AddSource() {
  const [open, setOpen] = useState(false);
  const blank = { company: "", domain: "", url: "" };
  const [f, setF] = useState(blank);
  const add = useAction("careers.sources_add", {
    quiet: true,
    onSuccess: () => {
      setOpen(false);
      setF(blank);
    },
  });
  const submit = (e: FormEvent) => {
    e.preventDefault();
    add.mutate({ company: f.company.trim(), company_domain: f.domain.trim(), url: f.url.trim() });
  };
  return (
    <>
      <Button icon={Plus} onClick={() => setOpen(true)}>
        {t("Add an employer")}
      </Button>
      <Dialog
        open={open}
        onOpenChange={setOpen}
        title={t("Add an employer")}
        about={t("Their page is read once a day. Nothing is sent to them.")}
        actions={
          <>
            <Button onClick={() => setOpen(false)}>{t("Cancel")}</Button>
            <Button
              kind="primary"
              type="submit"
              form="add-source"
              busy={add.isPending}
              why={(!f.company.trim() || !f.domain.trim() || !f.url.trim()) && t("Fill in all three first")}
            >
              {t("Add")}
            </Button>
          </>
        }
      >
        <form id="add-source" onSubmit={submit} className="flex flex-col gap-3">
          <Field label={t("Employer")}>
            <Input autoFocus value={f.company} onChange={(e) => setF({ ...f, company: e.target.value })} />
          </Field>
          <Field label={t("Their website")} hint={t("Such as acme.in")}>
            <Input value={f.domain} onChange={(e) => setF({ ...f, domain: e.target.value })} />
          </Field>
          <Field
            label={t("Their job board or careers page")}
            hint={t("Greenhouse, Lever, Ashby, SmartRecruiters, Workable and Recruitee boards are known.")}
          >
            <Input type="url" value={f.url} onChange={(e) => setF({ ...f, url: e.target.value })} />
          </Field>
          {add.error && <ErrorNote error={add.error} />}
        </form>
      </Dialog>
    </>
  );
}
