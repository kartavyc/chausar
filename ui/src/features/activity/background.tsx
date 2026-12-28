/**
 * Work the engine does in the background, in words. What stopped for good is with the other things
 * that need the person on Home, to try again or drop; what is going or waiting is one quiet line
 * there that opens the list. The job's own name and numbers show only when one is opened.
 */
import { useState } from "react";
import type { Job } from "@/contracts";
import { useAction, useHas, useOp, useWorkspace } from "@/engine";
import { t, tn } from "@/i18n";
import { said } from "@/i18n/said";
import { Button, Dialog, List, Row, StateLabel, type StateWords, Time, cx, toast, useNow } from "@/kit";
import { useCan } from "@/shell/role";

/** What a kind of work is, said plainly. The most specific name wins, then its area. */
const named: [prefix: string, words: string][] = [
  ["agents.learn", "Learning from finished work"],
  ["agents.memory_tidy", "Tidying what the agents know"],
  ["agents.task_due", "Checking tasks that are due"],
  ["agents.timer", "A reminder"],
  ["agents.watch", "Watching for a change"],
  ["agents.leave_session", "Closing an AI program's session"],
  ["agents", "An agent's work"],
  ["workflows", "A workflow"],
  ["routines", "A routine"],
  ["inbox.send", "Sending a message"],
  ["inbox.dispatch", "Sending a message"],
  ["inbox", "The inbox"],
  ["outreach.send", "Sending an outreach message"],
  ["outreach", "Outreach"],
  ["content.render_video", "Making a video"],
  ["content.generation", "Making a picture or video"],
  ["content.analyse", "Looking at a picture or video"],
  ["content", "Pictures and videos"],
  ["files.index", "Reading files so they can be found"],
  ["files.cleanup", "Cleaning up files that are no longer needed"],
  ["files", "Files"],
  ["business.daily", "The daily look at your business"],
  ["business", "Looking for what needs doing"],
  ["careers", "Job search"],
  ["connect", "Checking a connection"],
  ["market", "The marketplace"],
  ["kernel.approval_expiry", "Closing requests nobody answered"],
  ["kernel.agent_scratch_cleanup", "Cleaning up an agent’s temporary folder"],
  ["kernel.approved_call", "Doing what you said yes to"],
  ["kernel.forget_again", "Forgetting what you asked to forget"],
];
export const whatJob = (j: Job) =>
  t(named.find(([p]) => j.kind === p || j.kind.startsWith(`${p}.`))?.[1] ?? "Background work");

const words: StateWords = {
  queued: ["working", "Going"],
  running: ["working", "Going"],
  waiting: ["quiet", "Waiting"],
  failed: ["trouble", "Stopped"],
};
/** Soon enough to count as going now; a daily check set for tonight is not news. */
const SOON = 5 * 60_000;

export function useBackground() {
  const has = useHas("jobs.list");
  const q = useOp("jobs.list", {}, { enabled: has });
  const now = useNow();
  const ws = useWorkspace().id;
  // The list covers every workspace the device sees: only this one's is shown here. An agent's own
  // work is shown as that work (Working now), not twice.
  const all = (q.data ?? []).filter((j) => j.workspace_id === ws && j.kind !== "agents.run");
  return {
    failed: all.filter((j) => j.state === "failed"),
    going: all.filter(
      (j) =>
        j.state === "running" || (j.state === "queued" && j.run_at <= now + SOON) || j.state === "waiting",
    ),
  };
}

/** What stopped for good: with the other things that need the person. */
export function BackgroundTrouble() {
  const { failed } = useBackground();
  if (!failed.length) return null;
  return (
    <section aria-label={t("Background work that stopped")} className="mb-10 flex flex-col gap-3">
      {failed.map((j) => (
        <Stopped key={j.id} j={j} />
      ))}
    </section>
  );
}

function Stopped({ j }: { j: Job }) {
  const can = useCan();
  const retry = useAction("jobs.retry", { quiet: true, onSuccess: () => toast(t("Trying again")) });
  const drop = useAction("jobs.cancel", { quiet: true, onSuccess: () => toast(t("Dropped")) });
  const [open, setOpen] = useState(false);
  return (
    <div className="rounded-lg border border-line-strong p-4">
      <h3 className="font-medium">{t("{what} stopped", { what: whatJob(j) })}</h3>
      <p className="mt-0.5 text-fg2">
        {tn(
          j.attempts,
          "It was tried once and will not try again by itself.",
          "It was tried {n} times and will not try again by itself.",
        )}{" "}
        <Time at={j.updated_at} />
      </p>
      {open && <Details j={j} />}
      <div className="mt-3 flex flex-wrap gap-2">
        {can("jobs.retry") && (
          <Button kind="primary" busy={retry.isPending} onClick={() => retry.mutate({ id: j.id })}>
            {t("Try again")}
          </Button>
        )}
        {can("jobs.cancel") && (
          <Button busy={drop.isPending} onClick={() => drop.mutate({ id: j.id })}>
            {t("Drop it")}
          </Button>
        )}
        <Button kind="ghost" aria-expanded={open} onClick={() => setOpen(!open)}>
          {open ? t("Fewer details") : t("What went wrong")}
        </Button>
      </div>
    </div>
  );
}

/** The plain reason first, then what a technician would ask for. */
function Details({ j }: { j: Job }) {
  return (
    <div className="mt-3 rounded-md bg-inner p-3 text-sm">
      {j.error?.message && <p className="mb-2">{said(j.error.message)}</p>}
      <p className="font-mono text-xs text-mute">
        {j.kind} · {j.id} · {t("tries {n} of {most}", { n: j.attempts, most: j.max_attempts })}
      </p>
    </div>
  );
}

/** One quiet line on Home while something goes on in the background; it opens the list. */
export function BackgroundLine() {
  const { going } = useBackground();
  const [open, setOpen] = useState(false);
  if (!going.length) return null;
  const waiting = going.filter((j) => j.state === "waiting").length;
  return (
    <>
      <p className="mb-10 flex flex-wrap items-center gap-x-2 text-fg2">
        {waiting === going.length
          ? tn(waiting, "One thing waits in the background.", "{n} things wait in the background.")
          : waiting
            ? t("In the background: {going} going, {waiting} waiting.", {
                going: going.length - waiting,
                waiting,
              })
            : tn(
                going.length,
                "One thing is going on in the background.",
                "{n} things are going on in the background.",
              )}
        <Button size="sm" kind="ghost" onClick={() => setOpen(true)}>
          {going.length === 1 ? t("See it") : t("See them")}
        </Button>
      </p>
      {open && <BackgroundWindow list={going} onClose={() => setOpen(false)} />}
    </>
  );
}

function BackgroundWindow({ list, onClose }: { list: Job[]; onClose: () => void }) {
  return (
    <Dialog open onOpenChange={(o) => !o && onClose()} title={t("In the background")} width="md">
      <List>
        {list.map((j) => (
          <Going key={j.id} j={j} />
        ))}
      </List>
    </Dialog>
  );
}

function Going({ j }: { j: Job }) {
  const can = useCan();
  const stop = useAction("jobs.cancel", { quiet: true, onSuccess: () => toast(t("Stopped")) });
  const [open, setOpen] = useState(false);
  return (
    <Row
      title={whatJob(j)}
      sub={
        j.state === "waiting"
          ? t("Waiting for something else first")
          : j.state === "running"
            ? t("Going now")
            : t("Starts soon")
      }
      meta={<StateLabel state={j.state} words={words} />}
      stack
      onOpen={() => setOpen(!open)}
      showActions
      actions={
        can("jobs.cancel") && (
          <Button size="sm" busy={stop.isPending} onClick={() => stop.mutate({ id: j.id })}>
            {t("Stop it")}
          </Button>
        )
      }
    >
      <div className={cx(!open && "hidden")}>
        <Details j={j} />
      </div>
    </Row>
  );
}
