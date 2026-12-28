import type { Agent, MarketDetail, MarketInstalled, RoutineRow, Skill } from "../../src/contracts";
import { expect, test } from "./fixtures";

test("install a template with a paused draft, reopen the same edited agent and keep one schedule", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("Weekly desk");
  const ref = { kind: "agent", id: "weekly-reporter", source: "chausar" };
  const detail = (await app.call("market.get", ref, ws)) as MarketDetail;
  const path = "/market?panel=package:agent%2Fweekly-reporter%40chausar";
  await app.open(page, path, ws);
  await page.getByRole("button", { name: "Install", exact: true }).click();
  const dialog = page.getByRole("dialog", { name: "Install Weekly reporter?" });
  await dialog.getByRole("checkbox", { name: "Include a paused routine" }).check();
  await expect(dialog.getByText(/Fridays at 5 pm/)).toBeVisible();
  await dialog.getByRole("button", { name: "Install", exact: true }).click();
  const done = page.getByRole("dialog", { name: "Weekly reporter is installed" });
  await expect(done.getByText(/Routine saved paused/)).toBeVisible();
  const routines = async () => (await app.call("routines.list", {}, ws)) as RoutineRow[];
  const [routine] = await routines();
  expect(routine).toMatchObject({
    state: "paused",
    schedule: { cron: "0 17 * * 5" },
    do: { prompt: "Summarise this week’s sales and unpaid invoices." },
  });
  const id = routine && "agent_id" in routine.do && routine.do.agent_id;
  expect(id).toBeTruthy();
  await app.call("agents.update", { id, instructions: "Review only weekly figures." }, ws);
  const replay = (await app.call(
    "market.install",
    { ...ref, content: detail.content },
    ws,
  )) as MarketInstalled;
  expect(replay.items).toMatchObject([{ kind: "agent", id }]);
  const agent = (await app.call("agents.get", { id }, ws)) as Agent;
  expect(agent.instructions).toBe("Review only weekly figures.");
  const skills = (await app.call("skills.list", {}, ws)) as Skill[];
  expect(skills.filter((s) => s.name === "weekly-summary").map((s) => s.id)).toEqual(agent.skills);
  expect(agent.skills).toHaveLength(1);
  await page.reload();
  await expect(page.getByRole("dialog", { name: "Weekly reporter is installed" })).toBeVisible();
  await expect(done.getByRole("button", { name: "Set a schedule" })).toHaveCount(0);
  await expect(done.getByRole("button", { name: routine!.title, exact: true })).toBeVisible();
  expect(await routines()).toMatchObject([{ id: routine!.id, state: "paused" }]);
  expect(await app.call("runs.list", {}, ws)).toEqual([]);
});
