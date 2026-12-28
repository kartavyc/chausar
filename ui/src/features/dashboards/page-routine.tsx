/**
 * Routines on a page. The owner approves one on the version they read, and a press starts it once,
 * in the private chat the page came from. The engine checks all of it again.
 */
import { Play, Repeat } from "lucide-react";
import { useState } from "react";
import type { Dashboard, PageRoutineList, RoutineRow } from "@/contracts";
import { type EngineError, useAction, useHas, useOp, useWorkspace } from "@/engine";
import { eventWatch } from "@/features/routines/mcp-event";
import { Reads } from "@/features/workflows/read-first";
import { t } from "@/i18n";
import { Button, Dialog, ErrorNote, Field, List, Row, Select, toast } from "@/kit";
import { useOwner } from "@/shell/role";
import { Link } from "@/shell/router";

/** What was on screen when it was pressed. A second try sends exactly this again. */
type Press = { routine: RoutineRow; version: number; key: string };

/**
 * Presses whose answer never came, kept when the dialog or the page is closed: pressing again asks
 * about that press instead of making a new one.
 */
const unanswered = new Map<string, Press>();

/** It may have started, or it was never sent. Either way the same press is safe to send again. */
const lost = (e: EngineError | null) =>
  !!e && ["uncertain", "unavailable", "timeout", "cancelled", "internal"].includes(e.code);

export function PageRoutines({ d, page }: { d: Dashboard; page: string }) {
  const workspace = useWorkspace().id;
  const owner = useOwner() === true;
  const has = useHas("routines.run_from_page");
  const enabled = owner && has;
  const pages = useOp(
    "dashboards.page_routines",
    { id: d.id },
    { enabled, topics: ["conversations", "agents"] },
  );
  const routines = useOp("routines.list", {}, { enabled });
  const [press, setPress] = useState<Press>();
  const [managing, manage] = useState<{ start?: RoutineRow }>();
  const here = pages.data?.find((p) => p.page === page);
  if (!enabled || !here || !routines.data) return null;

  const place = (id: string) => JSON.stringify([workspace, d.id, page, id]);
  const saved = here.routines.flatMap((x) => {
    const routine = routines.data.find((r) => r.id === x.routine_id);
    return routine ? [{ routine, current: x.current && x.version === d.version }] : [];
  });
  return (
    <section aria-label={t("Routines on this page")} className="mb-4 flex flex-wrap items-center gap-2">
      {saved.map(({ routine, current }) => {
        const before = unanswered.get(place(routine.id));
        return current || before ? (
          <Button
            key={routine.id}
            icon={Play}
            onClick={() => setPress(before ?? { routine, version: d.version, key: crypto.randomUUID() })}
          >
            {routine.title}
          </Button>
        ) : (
          <Button key={routine.id} kind="ghost" onClick={() => manage({ start: routine })}>
            {t("Check “{name}” again", { name: routine.title })}
          </Button>
        );
      })}
      <Button kind="ghost" size="sm" icon={Repeat} onClick={() => manage({})}>
        {saved.length ? t("Change routines") : t("Add a routine")}
      </Button>
      {press && (
        <RunFromPage
          key={press.key}
          d={d}
          page={page}
          press={press}
          now={routines.data.find((r) => r.id === press.routine.id)}
          waiting={unanswered.has(place(press.routine.id))}
          keep={(open) => {
            if (open) unanswered.set(place(press.routine.id), press);
            else unanswered.delete(place(press.routine.id));
          }}
          close={() => setPress(undefined)}
        />
      )}
      {managing && (
        <ManageRoutines
          key={JSON.stringify([d.id, page, d.version])}
          d={d}
          here={here}
          routines={routines.data}
          start={managing.start}
          changed={() => void pages.refetch()}
          close={() => manage(undefined)}
        />
      )}
    </section>
  );
}

function RunFromPage({
  d,
  page,
  press,
  now,
  waiting,
  keep,
  close,
}: {
  d: Dashboard;
  page: string;
  press: Press;
  now?: RoutineRow;
  waiting: boolean;
  keep: (open: boolean) => void;
  close: () => void;
}) {
  const { routine, version, key } = press;
  const run = useAction("routines.run_from_page", {
    quiet: true,
    onSuccess: () => {
      keep(false);
      toast(t("Routine started"));
      close();
    },
  });
  const [again, retry] = useState(waiting);
  // A press that may have worked is asked about as it was. A new one needs what is on screen now.
  const changed = !again && (version !== d.version || now?.revision !== routine.revision);
  const refused = !!run.error && !lost(run.error);
  return (
    <Dialog
      open
      onOpenChange={(o) => !o && !run.isPending && close()}
      title={again ? t("Could not confirm that it started") : t("Run “{name}” now?", { name: routine.title })}
      about={
        again
          ? t("It may be running already. Trying again finds that run and does not start a second one.")
          : t("It runs once and reports in the chat this page came from. Its next time stays the same.")
      }
      actions={
        <>
          <Button onClick={close} disabled={run.isPending}>
            {t("Not now")}
          </Button>
          <Button
            kind="primary"
            busy={run.isPending}
            disabled={changed || refused}
            onClick={() => {
              // Kept before it leaves, so a closed window cannot turn one press into two.
              keep(true);
              run.mutate(
                {
                  dashboard_id: d.id,
                  page,
                  version,
                  routine_id: routine.id,
                  expected: routine.revision,
                  key,
                },
                {
                  onError: (e) => {
                    keep(lost(e));
                    retry(lost(e));
                  },
                },
              );
            }}
          >
            {again ? t("Try again") : t("Run now")}
          </Button>
        </>
      }
    >
      <div className="space-y-4">
        <Reads lines={routine.reads} />
        {changed && !run.isPending && (
          <p role="alert" className="text-danger">
            {t("The page or the routine changed. Close this and look at both again.")}
          </p>
        )}
        {run.error && <ErrorNote error={run.error} />}
      </div>
    </Dialog>
  );
}

/** Same agent, same chat. The engine judges it again, and more than this. */
export function fitting(routines: RoutineRow[], origin: PageRoutineList["origin"]) {
  return routines.filter(
    (r) =>
      origin &&
      r.state !== "removed" &&
      "prompt" in r.do &&
      r.do.conversation_id === origin.conversation_id &&
      (!r.do.agent_id || r.do.agent_id === origin.agent_id) &&
      !eventWatch(r.check),
  );
}

function ManageRoutines({
  d,
  here,
  routines,
  start,
  changed,
  close,
}: {
  d: Dashboard;
  here: PageRoutineList;
  routines: RoutineRow[];
  start?: RoutineRow;
  changed: () => void;
  close: () => void;
}) {
  const ready = new Set(
    here.routines.filter((x) => x.current && x.version === d.version).map((x) => x.routine_id),
  );
  const choices = fitting(routines, here.origin).filter((r) => !ready.has(r.id));
  const [picked, pick] = useState(() => choices.find((r) => r.id === start?.id) ?? choices[0]);
  const chosen = picked ?? choices[0];
  // What was read is what is approved. If it changes underneath, it has to be chosen again.
  const stale = !!picked && routines.find((r) => r.id === picked.id)?.revision !== picked.revision;
  const add = useAction("routines.put_on_page", {
    quiet: true,
    onSuccess: () => {
      changed();
      close();
    },
  });
  const remove = useAction("dashboards.page_routine_remove", { quiet: true, onSuccess: changed });
  const busy = add.isPending || remove.isPending;
  const error = add.error ?? remove.error;
  return (
    <Dialog
      open
      width="lg"
      onOpenChange={(o) => !o && !busy && close()}
      title={t("Routines on this page")}
      about={t("Only you see these buttons. When the page changes, you check them again.")}
      actions={
        <>
          <Button onClick={close} disabled={busy}>
            {t("Close")}
          </Button>
          {chosen && (
            <Button
              kind="primary"
              busy={add.isPending}
              disabled={busy || stale}
              onClick={() =>
                add.mutate({
                  dashboard_id: d.id,
                  page: here.page,
                  version: d.version,
                  routine_id: chosen.id,
                  expected: chosen.revision,
                })
              }
            >
              {t("Add to version {n}", { n: d.version })}
            </Button>
          )}
        </>
      }
    >
      <div className="space-y-4">
        {here.routines.length > 0 && (
          <List aria-label={t("Routines on this page")}>
            {here.routines.map((x) => (
              <Row
                key={x.routine_id}
                title={routines.find((r) => r.id === x.routine_id)?.title ?? t("Removed routine")}
                sub={
                  ready.has(x.routine_id)
                    ? undefined
                    : t("Added to version {n}. Check it again to use it here.", { n: x.version })
                }
                actions={
                  <Button
                    size="sm"
                    disabled={busy}
                    onClick={() => remove.mutate({ id: d.id, page: here.page, routine_id: x.routine_id })}
                  >
                    {t("Take off")}
                  </Button>
                }
                showActions
              />
            ))}
          </List>
        )}
        {chosen ? (
          <>
            <Field label={t("Routine")}>
              <Select
                label={t("Routine")}
                value={chosen.id}
                onChange={(id) => pick(choices.find((r) => r.id === id))}
                options={choices.map((r) => ({ value: r.id, label: r.title }))}
              />
            </Field>
            <Reads lines={chosen.reads} />
            {stale && (
              <p role="alert" className="text-danger">
                {t("This routine changed. Choose it again to read it as it is now.")}
              </p>
            )}
          </>
        ) : here.origin ? (
          <p className="text-fg2">
            {t("No other routine reports in the chat this page came from.")}{" "}
            <Link
              className="underline underline-offset-2"
              to={"/chat/" + encodeURIComponent(here.origin.conversation_id)}
            >
              {t("Ask for one there")}
            </Link>
          </p>
        ) : (
          <p className="text-fg2">
            {t("The private chat this page came from is closed or has others in it now.")}
          </p>
        )}
        {error && <ErrorNote error={error} />}
      </div>
    </Dialog>
  );
}
