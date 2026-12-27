import type { Agent, Conversation, RoutineRow } from "../../src/contracts";
import { expect, test, type Stage } from "./fixtures";

async function setup(app: Stage) {
  const ws = await app.workspace("Editorial desk");
  const agent = (await app.call(
    "agents.create",
    { name: "Mira", instructions: "Check campaign notes each morning.", skills: ["@none"] },
    ws,
  )) as Agent;
  const linked = (await app.call(
    "conversations.create",
    { title: "Existing work", agent_ids: [agent.id] },
    ws,
  )) as Conversation;
  const routine = (title: string, prompt: string, conversation_id?: string) =>
    app.call(
      "routines.save",
      {
        title,
        schedule: { cron: "0 9 * * 1-5" },
        catch_up: "skip",
        do: { prompt, agent_id: agent.id, conversation_id },
      },
      ws,
    );
  const r = (await routine("Morning brief", "Review yesterday’s open enquiries.")) as { id: string };
  await routine("Check links", "Find outdated links.");
  await routine("Private follow-up", "Private prompt", linked.id);
  const all = async () => (await app.call("agents.list", {}, ws)) as Agent[];
  return { ws, agent, r, all };
}

test("copy reviewed repeating checks only, paused, then open the new agent’s permissions", async ({
  page,
  app,
}, info) => {
  const { ws, agent, all } = await setup(app);
  await app.open(page, "/agents/" + agent.id, ws);
  await page.getByRole("button", { name: "More", exact: true }).last().click();
  await page.getByRole("menuitem", { name: "Make a copy" }).click();
  const dialog = page.getByRole("dialog", { name: "Make a copy" });
  await expect(dialog.getByRole("checkbox")).toHaveCount(2);
  await expect(dialog).not.toContainText("Private prompt");
  await dialog.getByLabel("New agent name").fill("Noor");
  const pick = dialog.getByRole("checkbox", { name: "Morning brief" });
  await expect(pick).not.toBeChecked();
  await pick.press("Space");
  await expect(pick).toBeChecked();
  await expect(dialog).toContainText("yesterday’s open enquiries");
  await page.screenshot({ path: info.outputPath("ready.png") });
  await dialog.getByRole("button", { name: "Create copy" }).press("Enter");
  await expect(page.getByRole("heading", { name: "Noor", exact: true })).toBeVisible();
  const copies = (await all()).filter((a) => a.name === "Noor");
  expect(copies).toHaveLength(1);
  const id = copies[0]!.id;
  expect(page.url()).toContain("/agents/" + id + "?tab=may");
  const list = (await app.call("routines.list", {}, ws)) as RoutineRow[];
  const copied = list.filter((r) => "agent_id" in r.do && r.do.agent_id === id);
  expect(copied).toMatchObject([{ state: "paused", do: { prompt: "Review yesterday’s open enquiries." } }]);
  expect(copied[0]!.next_at ?? null).toBeNull();
  expect(list.filter((r) => r.state === "active")).toHaveLength(3);
});
test("a changed check-in cancels the copy, preserves the chosen name and requires a fresh selection", async ({
  page,
  app,
}) => {
  const { ws, agent, r, all } = await setup(app);
  await app.open(page, "/agents/" + agent.id, ws);
  await page.getByRole("button", { name: "More", exact: true }).last().click();
  await page.getByRole("menuitem", { name: "Make a copy" }).click();
  const dialog = page.getByRole("dialog");
  await dialog.getByLabel("New agent name").fill("Evening");
  await dialog.getByRole("checkbox", { name: "Morning brief" }).click();
  await app.call("routines.pause", { id: r.id }, ws);
  await dialog.getByRole("button", { name: "Create copy" }).click();
  await dialog.getByRole("button", { name: "Review again" }).click();
  await expect(dialog.getByRole("checkbox", { name: "Morning brief" })).not.toBeChecked();
  await expect(dialog.getByLabel("New agent name")).toHaveValue("Evening");
  await page.keyboard.press("Escape");
  expect((await all()).some((a) => a.name === "Evening")).toBe(false);
});
test("a narrow Hindi review shows what each check will do without horizontal scrolling", async ({
  page,
  app,
}, info) => {
  const { ws, agent } = await setup(app);
  await page.setViewportSize({ width: 390, height: 844 });
  await page.addInitScript(() =>
    localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi", theme: "dark" })),
  );
  await app.open(page, "/agents/" + agent.id, ws);
  await page.getByRole("main").getByRole("button", { name: "और", exact: true }).click();
  await page.getByRole("menuitem", { name: "प्रति बनाएँ" }).click();
  const dialog = page.getByRole("dialog");
  await dialog.getByRole("checkbox", { name: "Check links" }).click();
  await expect(dialog.getByRole("button", { name: "कॉपी बनाएँ" })).toBeEnabled();
  expect(await dialog.evaluate((e) => e.scrollWidth - e.clientWidth)).toBeLessThanOrEqual(1);
  await page.screenshot({ path: info.outputPath("hi.png") });
});
