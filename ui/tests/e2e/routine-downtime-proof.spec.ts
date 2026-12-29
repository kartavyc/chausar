import { join } from "node:path";
import { DatabaseSync } from "node:sqlite";
import { setTimeout as wait } from "node:timers/promises";
import type {
  QueryResult,
  Routine,
  RoutineLog,
  RoutineRow,
  Transition,
  WorkflowRunsPage,
} from "../../src/contracts";
import { expect, test, type Stage } from "./fixtures";

const minute = 60_000;
const hour = 60 * minute;
const timezone = "Asia/Kolkata";

// Use a non-idempotent local write so a duplicate is visible independently of the run log.
async function timers(app: Stage, every: string) {
  const ws = await app.workspace("Paper lanterns");
  const save = (name: string, catch_up: "once" | "skip") =>
    app.call(
      "routines.save",
      {
        title: name,
        schedule: { every, timezone },
        catch_up,
        do: { op: "objects.create", input: { type: "lead", fields: { name } } },
      },
      ws,
    ) as Promise<Routine>;
  const once = await save("Fable Paper", "once");
  const skip = await save("Finch Lanterns", "skip");
  const history = (r: Routine) => app.call("routines.history", { id: r.id }, ws) as Promise<RoutineLog[]>;
  const read = (r: Routine) => app.call("routines.get", { id: r.id }, ws) as Promise<RoutineRow>;
  async function checkRuns(r: Routine, entries: RoutineLog[]) {
    const { runs } = (await app.call("workflows.runs", { routine_id: r.id }, ws)) as WorkflowRunsPage;
    expect(runs.map((run) => run.id)).toEqual(entries.flatMap((entry) => entry.run_id ?? []));
  }
  async function leads() {
    const records = (await app.call("objects.query", { type: "lead" }, ws)) as QueryResult;
    return records.rows?.map((row) => row.title).sort();
  }
  return { ws, once, skip, history, read, checkRuns, leads };
}

// Age only the first queued ticks in the stopped disposable home. No clock changes,
// inserted decisions, runs or writes. Three hourly slots have passed, the latest 20 minutes ago.
function ageFirstTicks(app: Stage, routines: Routine[]) {
  const db = new DatabaseSync(join(app.home, "chausar.sqlite"));
  const latest = Date.now() - 20 * minute;
  const first = latest - 2 * hour;
  try {
    db.exec("BEGIN IMMEDIATE");
    for (const r of routines) {
      const timer = db
        .prepare("UPDATE routines SET anchor=?, next_at=? WHERE id=? AND next_at=?")
        .run(first - hour, first, r.id, r.next_at!);
      expect(timer.changes).toBe(1);
      const tick = db
        .prepare(
          `UPDATE jobs SET run_at=?, dedupe=?, payload=json_set(payload,'$.at',CAST(? AS INTEGER))
         WHERE kind='routines.tick' AND state='queued' AND dedupe=? AND run_at=?`,
        )
        .run(first, `routine:${r.id}:${first}`, first, `routine:${r.id}:${r.next_at}`, r.next_at!);
      expect(tick.changes).toBe(1);
    }
    db.exec("COMMIT");
  } finally {
    db.close();
  }
  return latest;
}

test("a restart after three late slots records one catch-up and one skip, then honors a new time", async ({
  app,
  page,
}) => {
  const { ws, once, skip, history, read, checkRuns, leads } = await timers(app, "1h");
  await app.kill();
  const latest = ageFirstTicks(app, [once, skip]);
  await app.restart();
  await expect
    .poll(async () => [(await read(once)).last?.outcome, (await read(skip)).last?.outcome], {
      timeout: 15000,
    })
    .toEqual(["done", "missed"]);
  const [caught, missed] = await Promise.all([history(once), history(skip)]);
  for (const [timer, entries] of [
    [once, caught],
    [skip, missed],
  ] as const) {
    expect(entries).toHaveLength(1);
    expect(entries[0]).toMatchObject({
      source: "schedule",
      due_at: latest,
      provenance: {
        by: "system:routines",
        schedule: { every: "1h", timezone },
        catch_up: timer.catch_up,
        missed: 3,
      },
    });
    expect((await read(timer)).next_at).toBe(latest + hour);
    await checkRuns(timer, entries);
  }
  expect(missed[0]!.run_id).toBeFalsy();
  expect(caught[0]!.run_id).toBeTruthy();
  const late = Math.floor((caught[0]!.at - latest) / minute);
  expect(caught[0]!.provenance?.late_by_minutes).toBe(late);
  expect(await leads()).toEqual([once.title]);
  const list = page.getByRole("list", { name: "History", exact: true });
  await app.open(page, "/routines?open=" + skip.id, ws);
  await expect(list).toContainText("3 missed times");
  await expect(list).toContainText("Missed times left out");
  await expect(list.getByRole("link")).toHaveCount(0);
  await page.goto(app.url + "/routines?open=" + once.id);
  await expect(list).toContainText("3 missed times");
  await expect(list).toContainText("Caught up in one run");
  await expect(list).toContainText(`Started ${late} minutes late`);
  await list.getByRole("link").click();
  await expect(page).toHaveURL(app.url + "/workflows/runs/" + caught[0]!.run_id);
  await expect(page.getByRole("main")).toContainText("Caught up in one run");

  // A rescheduled start is also a positive witness that the second engine is processing ticks.
  await page.goto("about:blank");
  const { revision } = await read(skip);
  const next = Date.now() + 4000;
  const schedule = { at: new Date(next).toISOString(), timezone };
  await app.call(
    "routines.save",
    {
      id: skip.id,
      expected: revision,
      title: skip.title,
      schedule,
      catch_up: "skip",
      do: skip.do,
    },
    ws,
  );
  await app.kill();
  expect(Date.now()).toBeLessThan(next);
  await wait(next - Date.now() + 100);
  await app.restart();
  await expect.poll(async () => (await read(skip)).last?.outcome, { timeout: 15000 }).toBe("done");
  expect(await history(once)).toEqual(caught);
  const after = await history(skip);
  expect(after).toEqual([
    expect.objectContaining({ source: "schedule", due_at: next, outcome: "done" }),
    ...missed,
  ]);
  expect(after[0]!.provenance?.schedule).toEqual(schedule);
  expect((await read(skip)).state).toBe("finished");
  await checkRuns(once, caught);
  await checkRuns(skip, after);
  expect(await leads()).toEqual([once.title, skip.title].sort());
});

test("two real minutes offline cover one missed slot and the current slot, respecting a cutoff", async ({
  app,
  page,
}) => {
  // Deliberately use the engine's minimum interval with untouched timers and real elapsed time.
  test.setTimeout(220_000);
  const { ws, once, skip, history, read, checkRuns, leads } = await timers(app, "1m");
  const end = Date.now() + 90_000;
  const limited = (await app.call(
    "routines.save",
    {
      title: "Paper boats",
      schedule: { every: "1m", timezone },
      ends_at: end,
      catch_up: "once",
      do: { op: "objects.create", input: { type: "lead", fields: { name: "Paper boats" } } },
    },
    ws,
  )) as Routine;
  const timersDue = [once, skip];
  await app.kill();
  for (const r of [...timersDue, limited]) expect(r.next_at).toBeGreaterThan(Date.now());
  expect(limited.next_at).toBeLessThan(end);
  const secondDue = Math.max(once.next_at!, skip.next_at!) + minute;
  await wait(secondDue - Date.now() + 250);
  const back = Date.now();
  expect(back).toBeGreaterThanOrEqual(secondDue);
  await app.restart();
  const outcomes = async () => Promise.all(timersDue.map(async (r) => (await read(r)).last?.outcome));
  await expect.poll(outcomes, { timeout: 15000 }).toEqual(["done", "done"]);
  const expired = await history(limited);
  expect(expired).toMatchObject([
    { source: "schedule", outcome: "cutoff", due_at: end },
    { source: "schedule", outcome: "missed", due_at: limited.next_at, provenance: { missed: 1 } },
  ]);
  expect((await read(limited)).state).toBe("finished");
  await checkRuns(limited, []);
  const entries = await Promise.all(timersDue.map(history));
  for (const [i, timer] of timersDue.entries()) {
    const due = timer.next_at! + minute;
    const logs = entries[i]!;
    expect(logs).toMatchObject([
      {
        source: "schedule",
        outcome: "done",
        due_at: due,
        provenance: { by: "system:routines", schedule: timer.schedule, catch_up: timer.catch_up, missed: 1 },
      },
    ]);
    const log = logs[0]!;
    expect(log.at).toBeGreaterThanOrEqual(back);
    expect((await read(timer)).next_at).toBe(due + minute);
    await checkRuns(timer, logs);
    expect(await app.call("workflows.run_get", { id: log.run_id }, ws)).toMatchObject({
      routine_id: timer.id,
      state: "done",
      input: { missed: timer === once ? 1 : 0 },
      routine_log: { id: log.id, due_at: due },
    });
  }
  expect(await leads()).toEqual([once.title, skip.title].sort());

  await app.kill();
  await app.restart();
  const list = page.getByRole("list", { name: "History", exact: true });
  await app.open(page, "/routines?open=" + limited.id, ws);
  await expect(list).toContainText("Deadline reached");
  await expect(list).toContainText("1 missed time");
  await expect(list.getByRole("link")).toHaveCount(0);
  await page.goto(app.url + "/routines?open=" + skip.id);
  await expect(list).toContainText("1 missed time");
  await expect(list).toContainText("Missed times left out");
  await expect(list.getByRole("link")).toHaveCount(1);

  // Let the original cadence fire again after a second restart. A duplicated catch-up
  // would produce an extra run, an extra lead, or the wrong due time here.
  await expect
    .poll(async () => Promise.all(timersDue.map(async (r) => (await read(r)).last?.due_at)), {
      timeout: 80_000,
      intervals: [1000],
    })
    .toEqual(timersDue.map((r) => r.next_at! + 2 * minute));
  await expect.poll(outcomes, { timeout: 15000 }).toEqual(["done", "done"]);
  for (const [i, timer] of timersDue.entries()) {
    const logs = await history(timer);
    expect(logs).toEqual([
      expect.objectContaining({
        source: "schedule",
        outcome: "done",
        due_at: timer.next_at! + 2 * minute,
        provenance: expect.objectContaining({ missed: 0 }),
      }),
      ...entries[i]!,
    ]);
    await checkRuns(timer, logs);
  }
  expect(await history(limited)).toEqual(expired);
  await checkRuns(limited, []);
  expect(await leads()).toEqual([once.title, once.title, skip.title, skip.title].sort());
});

test("an early queue wake re-arms the same job across another process restart", async ({ fresh: app }) => {
  const ws = await app.workspace("Printed stars");
  const due = Date.now() + 15_000;
  const name = "Juniper Prints";
  const { id } = (await app.call(
    "routines.save",
    {
      title: name,
      schedule: { at: new Date(due).toISOString(), timezone },
      do: { op: "objects.create", input: { type: "lead", fields: { name } } },
    },
    ws,
  )) as Routine;
  await app.kill();

  // Simulate an early delivery without rewinding the machine or changing the
  // routine, its payload, or its dedupe key. The runner must claim it and retry.
  const db = new DatabaseSync(join(app.home, "chausar.sqlite"));
  let job: { id: string };
  try {
    const rows = db
      .prepare(
        `UPDATE jobs SET run_at=? WHERE kind='routines.tick' AND state='queued'
       AND dedupe=? AND run_at=? RETURNING id`,
      )
      .all(Date.now() - 1000, `routine:${id}:${due}`, due);
    expect(rows).toHaveLength(1);
    job = { id: String(rows[0]!.id) };
  } finally {
    db.close();
  }
  const changes = () => app.call("activity.states", job, ws) as Promise<Transition[]>;
  const events = async () => (await changes()).map((change) => change.event);
  const leads = () => app.call("objects.query", { type: "lead" }, ws);
  await app.restart();
  await expect.poll(events).toEqual(["claim", "retry"]);
  expect(await app.call("jobs.get", job, ws)).toMatchObject({
    state: "queued",
    attempts: 0,
    run_at: due,
    payload: { id, at: due },
  });
  expect(await app.call("routines.history", { id }, ws)).toEqual([]);
  expect(await leads()).toMatchObject({ total: 0 });
  await app.kill();
  expect(Date.now()).toBeLessThan(due);
  await app.restart();
  await expect.poll(events, { timeout: 25000 }).toEqual(["claim", "retry", "claim", "finish"]);
  const transitions = await changes();
  expect(transitions[1]!.at).toBeLessThan(due);
  expect(transitions[2]!.at).toBeGreaterThanOrEqual(due);
  await expect
    .poll(() => app.call("routines.history", { id }, ws))
    .toMatchObject([{ source: "schedule", outcome: "done", due_at: due }]);
  expect(await leads()).toMatchObject({ total: 1, rows: [{ title: name }] });
});
