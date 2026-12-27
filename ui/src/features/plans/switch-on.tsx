/**
 * Everything switching on creates, shown whole before the yes: what each part is told, what it may do
 * by itself, what it asks for, and what is not settled yet. The yes covers exactly this list.
 */
import { useEffect, useState } from "react";
import type { Plan, PlanPreview, PlanPreviewItem, PlanUnsettled, WorkflowSchedule } from "@/contracts";
import { useAction, useHasAll, useOp } from "@/engine";
import { READ_MS } from "@/features/approvals/answer";
import { ShownList } from "@/features/approvals/shown";
import { Ask, type Question as AskedBy, typed } from "@/features/market/playbook";
import { scheduleWords } from "@/features/workflows/words";
import { t, tn } from "@/i18n";
import { said as engine } from "@/i18n/said";
import { Button, Dialog, ErrorNote, List, Load, Row, Section, StateIcon, Status } from "@/kit";
import { useCan, useMay, useOwner } from "@/shell/role";
import { go, useQueryValue } from "@/shell/router";
import { type Part, EditPart, canEdit } from "./edit";
import { inOwnWords, list, unsettled } from "./words";

export const partKinds: Record<PlanPreviewItem["kind"], string> = {
  playbook: "Playbook",
  agent: "Agent",
  workflow: "Workflow",
  routine: "Routine",
  dashboard: "Dashboard",
  task: "Task",
  first_task: "First piece of work",
};

/** The button and what it opens. Nothing is created by looking. */
export function SwitchOn({ plan }: { plan: Plan }) {
  const [fix, setFix] = useState<Part | null>(null);
  const mayStart = useMay("plans.activate");
  const mayGoOn = useMay("plans.resume");
  const busy = plan.switching?.state === "working" || plan.switching?.state === "undoing";
  const paused = plan.state === "paused";
  const more = plan.state === "active" && plan.new_parts > 0;
  const [requested, clear] = useQueryValue("reviewPlan");
  const owner = useOwner();
  const supported = useHasAll(["plans.preview", "plans.activate"]);
  // A shortcut opens the current plan only. Consume it on arrival, so closing
  // the review or reloading returns to editing. A stale link opens just the plan.
  const [open, setOpen] = useState<"shortcut" | "manual" | null>(() =>
    !busy && !plan.waiting && plan.state === "ready" && requested === plan.id + "." + plan.version
      ? "shortcut"
      : null,
  );
  useEffect(() => {
    if (requested) clear(null);
  }, [requested, clear]);
  const shortcut =
    open === "shortcut" && owner && supported && mayStart && !busy && !plan.waiting && plan.state === "ready";
  if (paused ? !mayGoOn : !mayStart || (plan.state !== "draft" && plan.state !== "ready" && !more))
    return null;
  return (
    <>
      <Button
        kind={plan.state === "draft" ? undefined : "primary"}
        busy={busy}
        onClick={() => setOpen("manual")}
      >
        {paused ? t("See what goes on") : more ? t("Add the new parts") : t("See what it would create")}
      </Button>
      {(open === "manual" || shortcut) && (
        <Look
          plan={plan}
          onClose={() => setOpen(null)}
          onFix={(p) => {
            setOpen(null);
            setFix(p);
          }}
        />
      )}
      {fix && <EditPart plan={plan} part={fix} onClose={() => setFix(null)} />}
    </>
  );
}

/**
 * Whether the list on the screen has been there long enough to be read. The list is live: when an
 * agent or another screen changes something, the new one takes its place, and the button stays off
 * until that one has been in front of the person too.
 */
function useRead(fingerprint?: string) {
  const [read, setRead] = useState<string>();
  useEffect(() => {
    if (!fingerprint) return;
    // Count from the displayed preview. A delayed React state updater must not
    // start a second clock after the only timer has already been scheduled.
    const timer = window.setTimeout(() => setRead(fingerprint), READ_MS);
    return () => window.clearTimeout(timer);
  }, [fingerprint]);
  return { yet: !!fingerprint && read === fingerprint, changed: !!read && read !== fingerprint };
}

function Look({ plan, onClose, onFix }: { plan: Plan; onClose: () => void; onFix: (p: Part) => void }) {
  const seen = useOp(
    "plans.preview",
    { id: plan.id },
    { topics: ["plans", "agents", "tasks", "workflows", "connections", "policies"] },
  );
  const activate = useAction("plans.activate", { onSuccess: onClose, quiet: true });
  const resume = useAction("plans.resume", { onSuccess: onClose, quiet: true });
  const goesOn = plan.state === "paused";
  const yes = goesOn ? resume : activate;
  const read = useRead(seen.data?.fingerprint);
  return (
    <Dialog
      open
      onOpenChange={(o) => !o && onClose()}
      title={goesOn ? t("What goes on") : t("What switching on creates")}
      about={
        goesOn
          ? t("Nothing has started yet. This is everything that goes on, as it is now.")
          : t("Nothing has been created yet. Your yes covers this list and nothing else.")
      }
      width="lg"
      actions={
        <>
          <Button onClick={onClose}>{t("Not yet")}</Button>
          <Button
            kind="primary"
            busy={yes.isPending}
            disabled={!seen.data?.can || !read.yet}
            why={seen.data && !seen.data.can && t("Settle what is missing first.")}
            onClick={() => seen.data && yes.mutate({ id: plan.id, fingerprint: seen.data.fingerprint })}
          >
            {goesOn ? t("Go on") : t("Switch it on")}
          </Button>
        </>
      }
    >
      {yes.error && (
        <ErrorNote
          className="mb-5"
          error={yes.error}
          onRetry={() => void seen.refetch().then(() => yes.reset())}
        />
      )}
      {read.changed && (
        <p role="status" className="mb-5">
          {t("This list has just changed. Read it again before you say yes.")}
        </p>
      )}
      <Load query={seen}>
        {(p) => (
          // It can be longer than the window: with focus on it, the arrow keys go through it.
          <section tabIndex={0} aria-label={t("The whole list")} className="-mx-2 rounded-md px-2">
            <Seen seen={p} plan={plan} onFix={onFix} />
          </section>
        )}
      </Load>
    </Dialog>
  );
}

/** The order a person asks in: what runs now, what runs by itself later, what only sits there. */
export const startWords: { title: string; starts: PlanPreviewItem["starts"][] }[] = [
  { title: "Starts at once", starts: ["at_once"] },
  { title: "Starts by itself later", starts: ["after_first", "at_times"] },
  { title: "Waits until it is asked", starts: ["when_asked", "when_published"] },
  { title: "Starts nothing", starts: ["never"] },
];

function Seen({ seen, plan, onFix }: { seen: PlanPreview; plan: Plan; onFix: (p: Part) => void }) {
  const asked = seen.unsettled.filter((u) => u.kind === "question");
  const stops = seen.unsettled.filter((u) => unsettled(u).stops && u.kind !== "question");
  const later = seen.unsettled.filter((u) => !unsettled(u).stops);
  const acts = seen.items.some((i) => i.starts === "at_once" || i.starts === "at_times");
  return (
    <>
      {stops.length + asked.length > 0 && (
        <Section title={t("Settle this first")}>
          {stops.length > 0 && (
            <List>
              {stops.map((u, i) => (
                <Open key={i} u={u} onFix={onFix} />
              ))}
            </List>
          )}
          {asked.length > 0 && <Questions all={asked} plan={plan} />}
        </Section>
      )}
      {/* A long list goes on below the edge. All of it is named where the eye begins. */}
      {seen.items.length > 1 && (
        <p className="mb-2">
          {tn(seen.items.length, "{n} thing: {names}", "{n} things: {names}", {
            names: startWords
              .flatMap((s) => seen.items.filter((i) => s.starts.includes(i.starts)))
              .map((i) => i.title)
              .join(", "),
          })}
        </p>
      )}
      {acts && (
        <p className="mb-5 text-fg2">
          {t(
            "Nobody is written to, nothing is published and nothing is paid without asking you first, unless a permission below says otherwise. The work uses your AI account.",
          )}
        </p>
      )}
      {seen.rules.length > 0 && (
        <Section title={t("What you already allow")}>
          <div className="flex flex-col gap-5">
            {seen.rules.map((r, i) => (
              <article key={i} aria-label={r.title}>
                <h4 className="mb-1.5 font-medium">{r.title}</h4>
                <ShownList shown={r.shown} />
              </article>
            ))}
          </div>
        </Section>
      )}
      {startWords.map(({ title, starts }) => {
        const items = seen.items.filter((i) => starts.includes(i.starts));
        return (
          items.length > 0 && (
            <Section key={title} title={t(title)}>
              <div className="flex flex-col gap-6">
                {items.map((i) => (
                  <Made key={`${i.kind}:${i.title}`} item={i} />
                ))}
              </div>
            </Section>
          )
        );
      })}
      {seen.playbook && (
        <Section title={t("Playbook: {title}", { title: seen.playbook.title })}>
          <p className="mb-3 text-mute">
            {t("It is added paused. You switch it on at its own place, where its powers are shown.")}
          </p>
          <ShownList shown={seen.playbook.shown} />
          {seen.playbook.check_before_relying.length > 0 && (
            <>
              <p className="mt-4 font-medium">{t("Check before you rely on it")}</p>
              <ul className="mt-1 list-disc pl-5">
                {seen.playbook.check_before_relying.map((c) => (
                  <li key={c}>{c}</li>
                ))}
              </ul>
            </>
          )}
        </Section>
      )}
      {later.length > 0 && (
        <Section title={t("Can wait")}>
          <List>
            {later.map((u, i) => (
              <Open key={i} u={u} onFix={onFix} />
            ))}
          </List>
        </Section>
      )}
    </>
  );
}

/** Its times in the reader's own language where the words for schedules know them. */
function times(i: PlanPreviewItem): string | undefined {
  const own = i.schedule ? scheduleWords(i.schedule as WorkflowSchedule) : t("On a schedule");
  return own === t("On a schedule") || own === t("No time set") ? engine(i.when) : own;
}

function Made({ item: i }: { item: PlanPreviewItem }) {
  const who = i.who === "you" ? t("You") : i.who;
  const starts = { after_first: t("When the first piece of work is done") }[i.starts as string];
  return (
    <article aria-label={i.title}>
      <h4 className="font-medium">{i.title}</h4>
      <p className="text-sm text-mute">
        {[t(partKinds[i.kind]), who, times(i), starts].filter(Boolean).join(", ")}
      </p>
      {i.kind === "workflow" && (
        <p className="mt-1 text-sm text-fg2">{t("A draft. It runs only after you publish it.")}</p>
      )}
      {i.kind !== "workflow" && i.kind !== "dashboard" && i.by_itself.length > 0 && (
        <p className="mt-1 text-sm text-fg2">{t("By itself: {things}", { things: list(i.by_itself) })}</p>
      )}
      {i.kind !== "workflow" && i.asks.length > 0 && (
        <p className="mt-0.5 text-sm text-fg2">{t("Asks you first: {things}", { things: list(i.asks) })}</p>
      )}
      {i.shown.length > 0 && (
        <div className="mt-2">
          <ShownList shown={i.shown.map(inOwnWords)} />
        </div>
      )}
    </article>
  );
}

/** Something not settled, with the step that settles it. */
function Open({ u, onFix }: { u: PlanUnsettled; onFix: (p: Part) => void }) {
  const w = unsettled(u);
  const can = useCan();
  const part: string | null =
    u.kind === "section"
      ? u.section
      : u.kind === "price"
        ? "figures"
        : u.kind === "name_taken"
          ? "agents"
          : null;
  return (
    <Row
      lead={<Status tone={w.stops ? "needs" : "quiet"}> </Status>}
      title={<span className="font-normal">{w.title}</span>}
      sub={w.sub}
      stack
      showActions
      actions={
        <>
          {part && canEdit(part) && can("plans.save") && (
            <Button size="sm" onClick={() => onFix(part as Part)}>
              {t("Write it")}
            </Button>
          )}
          {u.kind === "connection" && (
            <Button size="sm" onClick={() => go(`/connections?panel=connector:${u.connector}`)}>
              {t("Connect")}
            </Button>
          )}
        </>
      }
    />
  );
}

type Asked = Extract<PlanUnsettled, { kind: "question" }>;
/** What the playbook wants to know, answered together. The controls are the marketplace's own. */
function Questions({ all, plan }: { all: Asked[]; plan: Plan }) {
  const [given, setGiven] = useState<Record<string, { kind: string; text: string }>>({});
  const save = useAction("plans.save");
  const answers = typed(given);
  const keep = () =>
    save.mutateAsync({
      id: plan.id,
      changes: { answers: { ...plan.body.answers, ...answers } },
      why: t("Answered the playbook's questions"),
    });
  return (
    <form
      className="flex flex-col gap-5 pt-3"
      onSubmit={(e) => {
        e.preventDefault();
        void keep();
      }}
    >
      {all.map((u) => {
        const q = u.ask as AskedBy;
        const value = given[u.name]?.text ?? u.wrong ?? "";
        return (
          <div key={u.name}>
            <Ask
              q={q}
              value={value}
              set={(text) => setGiven((g) => ({ ...g, [u.name]: { kind: q.kind, text } }))}
              connect={() => {
                const there = () => go("/connections");
                if (Object.keys(answers).length) void keep().then(there);
                else there();
              }}
            />
            {u.wrong && given[u.name] === undefined && (
              <p className="mt-1.5 flex items-start gap-1.5 text-sm">
                <StateIcon tone="needs" /> {t("This answer does not fit the question. Answer it once more.")}
              </p>
            )}
          </div>
        );
      })}
      {save.error && <ErrorNote error={save.error} />}
      {all.some((u) => (u.ask as AskedBy).kind !== "connection" || (u.ask as AskedBy).choices?.length) && (
        <Button
          type="submit"
          className="self-start"
          busy={save.isPending}
          disabled={!Object.keys(answers).length}
        >
          {t("Save")}
        </Button>
      )}
    </form>
  );
}
