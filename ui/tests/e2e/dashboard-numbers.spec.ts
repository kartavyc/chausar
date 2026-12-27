import { DatabaseSync } from "node:sqlite";
import { join } from "node:path";
import { expect, test } from "./fixtures";
import type { Agent, Alert, Dashboard, Routine } from "../../src/contracts";

test("agent and workflow dashboards keep every run across pages, including tied times", async ({ app }) => {
  const ws = await app.workspace("Report counts");
  const other = await app.workspace("Separate reports");
  const agent = (await app.call("agents.create", { name: "Asha", provider_id: "openai" }, ws)) as Agent;
  const routine = (await app.call(
    "routines.save",
    {
      title: "Count samples",
      schedule: { cron: "5 16 * * *" },
      do: { agent_id: agent.id, prompt: "Count samples" },
    },
    ws,
  )) as Routine;
  await app.call("routines.run_now", { id: routine.id }, ws);
  await expect
    .poll(() => app.call("routines.history", { id: routine.id }, ws))
    .toContainEqual(expect.objectContaining({ source: "manual", outcome: "done" }));
  const db = new DatabaseSync(join(app.home, "chausar.sqlite"));
  try {
    db.exec("PRAGMA busy_timeout=4000");
    // Duplicate only completed fixture rows without starting jobs. Every row has
    // the same timestamp, so a time-only cursor would lose the remaining pages.
    db.prepare(
      `WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i+1 FROM n WHERE i<502)
      INSERT INTO runs (id,workspace_id,conversation_id,agent_id,root_run_id,depth,kind,title,state,budget,choice,autonomy,actor,created_at,updated_at)
      SELECT 'report_run_'||i,workspace_id,conversation_id,agent_id,'report_run_'||i,0,kind,title,state,budget,choice,autonomy,actor,created_at,updated_at
      FROM (SELECT * FROM runs WHERE workspace_id=? AND state='done' LIMIT 1), n`,
    ).run(ws);
    db.prepare(
      `WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i+1 FROM n WHERE i<402)
      INSERT INTO workflow_runs (id,workspace_id,hash,title,state,mode,cause,input,options,root_run_id,depth,created_at,updated_at)
      SELECT 'report_flow_'||i,workspace_id,hash,title,state,mode,cause,input,options,'report_flow_'||i,0,created_at,updated_at
      FROM (SELECT * FROM workflow_runs WHERE workspace_id=? AND state='done' LIMIT 1), n`,
    ).run(ws);
  } finally {
    db.close();
  }
  expect(await app.call("dashboards.agent_work", {}, ws)).toMatchObject({ total: 503 });
  expect(await app.call("dashboards.workflow_health", {}, ws)).toMatchObject({ total: 403 });
  expect(await app.call("dashboards.agent_work", {}, other)).toMatchObject({ total: 0 });
  expect(await app.call("dashboards.workflow_health", {}, other)).toMatchObject({ total: 0 });
  await expect(app.call("runs.list", { before_id: "report_run_1" }, other)).rejects.toThrow();
  await expect(app.call("workflows.runs", { before_id: "report_flow_1" }, other)).rejects.toThrow();
});

test("an alert tracks only the chosen group through refresh and reload", async ({ app, page }, info) => {
  const ws = await app.workspace("Watch website enquiries");
  const add = (name: string, source: string) =>
    app.call("objects.create", { type: "lead", fields: { name, source } }, ws);
  await add("One", "event");
  await add("Two", "website");
  const d = (await app.call("dashboards.from_template", { template: "conversion" }, ws)) as Dashboard;
  await app.open(page, "/dashboards/" + d.id, ws);
  const show = async () => {
    await page
      .getByRole("region", { name: "Leads by source" })
      .getByRole("button", { name: "About Leads by source" })
      .click();
    await page.getByRole("menuitem", { name: "Watch this number" }).click();
    return page.getByRole("dialog", { name: "Watch Leads by source" });
  };
  const watch = await show();
  await watch.getByRole("combobox", { name: "Which number" }).click();
  await page.getByRole("option", { name: /website/i }).click();
  await watch.getByLabel("This number").fill("1.5");
  await expect(watch.getByRole("button", { name: "Watch it" })).toHaveAttribute("aria-disabled", "true");
  await watch.getByLabel("This number").fill("1");
  await page.screenshot({ path: info.outputPath("watch.png") });
  await watch.getByRole("button", { name: "Watch it" }).click();
  await expect(watch.getByText(/Tell me when it goes above 1/)).toBeVisible();
  const [alert] = (await app.call("dashboards.alerts", { id: d.id }, ws)) as Alert[];
  expect(alert).toMatchObject({ measure: "leads", target: { group: { source: "website" } }, value: 1 });
  const notices = async () => {
    await app.call("dashboards.snapshot", { id: d.id }, ws);
    return ((await app.call("insights.list", {}, ws)) as { id: string; kind: string; body: string }[]).filter(
      (a) => a.kind === "dashboard_alert",
    );
  };
  await add("Three", "event");
  expect(await notices()).toEqual([]);
  const fourth = (await add("Four", "website")) as { id: string };
  const first = await notices();
  expect(first).toEqual([expect.objectContaining({ body: expect.stringContaining("website") })]);
  await app.call("insights.dismiss", { id: first[0]?.id }, ws);
  expect(await notices()).toEqual([]);
  // A missing group would not prove the number fell. Keep one website lead,
  // observe the real drop, then bring the same person back into that group.
  await app.call("objects.update", { id: fourth.id, fields: { source: "event" } }, ws);
  expect(await notices()).toEqual([]);
  await app.call("objects.update", { id: fourth.id, fields: { source: "website" } }, ws);
  const next = await notices();
  expect(next).toHaveLength(1);
  expect(next[0]?.id).not.toBe(first[0]?.id);
  expect((await notices())[0]?.id).toBe(next[0]?.id);
  await page.reload();
  await show();
  await expect(watch.getByText(/website/i)).toBeVisible();
});
