import type { Agent, RoutineRow } from "../../src/contracts";
import { expect, test } from "./fixtures";

test("an agent check-in previews local time, preserves other tasks and pauses from its profile", async ({
  app,
  page,
}, info) => {
  const ws = await app.workspace("Garden studio");
  const who = (await app.call(
    "agents.create",
    { name: "Arun", role: "Account manager", provider_id: "openai" },
    ws,
  )) as Agent;
  const other = (await app.call("agents.create", { name: "Meera" }, ws)) as Agent;
  await app.call(
    "routines.save",
    {
      title: "Other work",
      schedule: { cron: "5 16 * * *" },
      do: { agent_id: other.id, prompt: "Read inventory" },
    },
    ws,
  );
  // Let the card receive the resumed routine before its panel can read the new revision.
  let holdDetails = false;
  const heldDetails: (() => void)[] = [];
  await page.routeWebSocket("**/rpc", (socket) => {
    const host = socket.connectToServer();
    const detailRequests = new Set<number>();
    socket.onMessage((raw) => {
      const request = JSON.parse(String(raw));
      if (holdDetails && request.op === "routines.get") detailRequests.add(request.id);
      host.send(raw);
    });
    host.onMessage((raw) => {
      const response = JSON.parse(String(raw));
      if (holdDetails && detailRequests.delete(response.id)) heldDetails.push(() => socket.send(raw));
      else socket.send(raw);
    });
  });
  await app.open(page, "/agents/" + who.id, ws);
  const card = page.getByRole("region", { name: "Check-ins" });
  await expect(card.getByText("Other work")).toHaveCount(0);
  await card.getByRole("button", { name: "Add check-in" }).click();
  const box = page.getByRole("dialog");
  await box
    .getByRole("textbox", { name: "What should Arun check?" })
    .fill("Which client questions are still open? Show the oldest first.");
  await box.locator('input[type="time"]').fill("00:10");
  await expect(box.getByText(/Next run on/)).toContainText("Asia/Kolkata");
  await page.screenshot({ path: info.outputPath("check-in.png") });
  await box.getByRole("button", { name: "Schedule check-in" }).click();
  await expect(box).toBeHidden();
  await expect(card).toContainText("Which client questions");
  await expect(card).toContainText("Next run on");
  const read = async () =>
    ((await app.call("routines.list", {}, ws)) as RoutineRow[]).filter(
      (r) => "prompt" in r.do && r.do.agent_id === who.id,
    );
  expect(await read()).toMatchObject([
    { schedule: { cron: "10 0 * * 1-5" }, catch_up: "skip", quiet: true, state: "active" },
  ]);
  await page.reload();
  await card.getByRole("button", { name: "Pause check-in" }).click();
  await expect(card).toContainText("Paused");
  await expect(card).not.toContainText("Next run on");
  await card.getByRole("button", { name: "Details and history" }).click();
  const panel = page.getByRole("complementary", { name: "Details" });
  const run = panel.getByRole("button", { name: "Do it now", exact: true });
  const resume = panel.getByRole("button", { name: "Resume", exact: true });
  await expect(run).toBeEnabled();
  holdDetails = true;
  await resume.click();
  await expect(card.getByRole("button", { name: "Pause check-in" })).toBeVisible();
  expect((await read()).length).toBe(1);
  await expect.poll(() => heldDetails.length).toBeGreaterThan(0);
  await expect(resume).toBeVisible();
  await expect(run).toBeDisabled();
  holdDetails = false;
  heldDetails.forEach((release) => release());
  await expect(panel.getByRole("button", { name: "Pause", exact: true })).toBeVisible();
  await run.click();
  await expect(card).toContainText("Here is a short answer.", { timeout: 12000 });
  const [checkIn] = await read();
  expect(checkIn?.last).toMatchObject({ source: "manual", outcome: "done", run_id: expect.any(String) });
  await page.keyboard.press("Escape");
  await card.getByRole("link", { name: "Open last run" }).click();
  await expect(page).toHaveURL(`${app.url}/workflows/runs/${checkIn?.last?.run_id}`);
  const runs = (await app.call("runs.list", { agent_id: who.id }, ws)) as { agent_id: string }[];
  expect(runs.map((r) => r.agent_id)).toEqual([who.id]);
});

test("without the agent’s selected AI, explain the next step and never schedule a run", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("Hill Studio");
  const a = (await app.call("agents.create", { name: "Jaya", provider_id: "anthropic" }, ws)) as Agent;
  await app.open(page, "/agents/" + a.id, ws);
  const card = page.getByRole("region", { name: "Check-ins" });
  await expect(card.getByRole("button", { name: "Add check-in" })).toHaveCount(0);
  await card.getByRole("link", { name: /Connect and test/ }).click();
  await expect(page).toHaveURL(/settings\/ai/);
  expect(await app.call("routines.list", {}, ws)).toEqual([]);
});

test("a specialist’s first task is editable and a stale recipient never redirects a draft", async ({
  app,
  page,
}, info) => {
  const ws = await app.workspace("Assignment studio");
  const who = (await app.call("agents.create", { name: "Rita", role: "Sales planner" }, ws)) as Agent;
  await app.open(page, "/chat/new", ws);
  await page.getByPlaceholder("Message Chausar", { exact: true }).fill("Keep the lead draft");
  await page.goto(app.url + "/chat/new?with=" + who.id);
  const cards = page.getByRole("group", { name: "First assignments for Rita" });
  await expect(cards.getByRole("button")).toHaveCount(3);
  await expect(cards.getByText(/Sales planner/)).toBeVisible();
  await page.screenshot({ path: info.outputPath("first-task.png") });
  await cards.getByRole("button", { name: /Plan a first assignment/ }).click();
  const box = page.getByPlaceholder("Message Rita", { exact: true });
  await expect(box).toHaveValue(/Ask me one question/);
  await box.fill("Use only the accounts in the workbook");
  const choose = page.waitForEvent("filechooser");
  await page.getByRole("button", { name: "Attach files", exact: true }).click();
  await (
    await choose
  ).setFiles({
    name: "workbook.csv",
    mimeType: "text/csv",
    buffer: Buffer.from("Account\nCedar"),
  });
  await expect(page.getByText(/Saved attachments stay/)).toBeVisible();
  await app.call("agents.archive", { id: who.id }, ws);
  await expect(page.getByText(/An agent you chose/)).toBeVisible();
  await expect(page.getByRole("button", { name: "Send", exact: true })).toBeHidden();
  await page.getByRole("button", { name: "Review recipients" }).click();
  const original = page.getByRole("textbox", { name: "Original draft" });
  await expect(original).toHaveValue("Use only the accounts in the workbook");
  await expect(original).not.toBeEditable();
  await expect(page.getByText("workbook.csv", { exact: true })).toBeVisible();
  await expect(page.getByRole("button", { name: "Send", exact: true })).toHaveCount(0);
  await page.getByRole("button", { name: "Review for Chausar" }).click();
  const lead = page.getByPlaceholder("Message Chausar", { exact: true });
  await expect(lead).toHaveValue("Keep the lead draft");
  await expect(page.getByText("workbook.csv", { exact: true })).toHaveCount(0);
  await page.getByRole("button", { name: "Add to your draft" }).click();
  await expect(lead).toHaveValue("Keep the lead draft\n\nUse only the accounts in the workbook");
  await page.goto(app.url + "/chat/new?with=" + who.id);
  await page.getByRole("button", { name: "Review recipients" }).click();
  await expect(original).toHaveValue("Use only the accounts in the workbook");
  expect(await app.call("runs.list", {}, ws)).toEqual([]);
});
