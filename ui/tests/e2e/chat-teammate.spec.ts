import type { Page } from "@playwright/test";
import { expect, test, type Stage } from "./fixtures";
import type { Agent, Conversation, Pairing } from "../../src/contracts";

const idea = {
  name: "Asha",
  title: "Interview coordinator",
  color: "teal",
  instructions:
    "Compare candidate availability with proposed interview times. Flag missing details. Never promise an interview.",
  task: "Draft a short checklist for confirming an interview slot.",
};
const fence = (data: unknown) => "\x60\x60\x60teammate\n" + JSON.stringify(data) + "\n\x60\x60\x60";
const composer = (page: Page) => page.getByRole("textbox", { name: /Message/ }).last();
const agents = async (app: Stage, ws: string) => (await app.call("agents.list", {}, ws)) as Agent[];
async function propose(app: Stage, page: Page, ws: string, reply = fence(idea)) {
  const c = (await app.call("conversations.create", { title: "Weekly planning" }, ws)) as Conversation;
  const when = "Suggest an agent for interview scheduling";
  app.ai.turns.push({ when, steps: [() => ({ text: "Here is my suggestion.\n\n" + reply })] });
  await app.open(page, "/chat/" + c.id, ws);
  await composer(page).fill(when);
  await composer(page).press("Enter");
  await expect(page.getByText("Here is my suggestion.", { exact: true })).toBeVisible();
  return c;
}

test("from a normal chat review a teammate and prepare its own unsent first assignment", async ({
  app,
  page,
}, info) => {
  const ws = await app.workspace("Interview desk");
  const other = await app.workspace("Personal");
  await app.open(page, "/chat/new", ws);
  await page.getByRole("button", { name: "Design a teammate" }).click();
  await expect(composer(page)).toHaveValue(/Help me create an agent/);
  await composer(page).fill("Unrelated new draft");
  const c = await propose(app, page, ws);
  const review = page.getByRole("button", { name: "Review teammate" });
  await expect(review).toBeVisible();
  await composer(page).fill("Keep these words in weekly planning");
  await page.screenshot({ path: info.outputPath("suggestion.png") });
  await review.click();
  const dialog = page.getByRole("dialog", { name: "Review teammate" });
  await expect(dialog.getByLabel("Standing instructions")).toHaveValue(idea.instructions);
  await expect(dialog.getByLabel("First assignment")).toHaveValue(idea.task);
  await expect(dialog.getByRole("button", { name: "Teal" })).toHaveAttribute("aria-pressed", "true");
  await page.keyboard.press("Escape");
  expect((await agents(app, ws)).some((a) => a.name === idea.name)).toBe(false);
  await review.click();
  await dialog.getByLabel("Name", { exact: true }).fill("Mira");
  await dialog.getByLabel("Job title").fill("Interview planner");
  await dialog.getByLabel("Standing instructions").fill("Only draft. Ask me about unclear dates.");
  await dialog.getByRole("button", { name: "Violet" }).click();
  const task = "Write three questions for the candidate";
  await dialog.getByLabel("First assignment").fill(task);
  await page.screenshot({ path: info.outputPath("review.png") });
  await page.setViewportSize({ width: 390, height: 844 });
  await page.screenshot({ path: info.outputPath("review-phone.png") });
  expect(await dialog.evaluate((d) => d.scrollWidth <= d.clientWidth)).toBe(true);
  await dialog.getByRole("button", { name: "Add and open draft" }).click();
  await expect(composer(page)).toHaveValue(task);
  const a = (await agents(app, ws)).find((a) => a.name === "Mira")!;
  expect(a).toMatchObject({
    role: "Interview planner",
    instructions: "Only draft. Ask me about unclear dates.",
    avatar: { color: "#7c3aed" },
    tools: ["view.show"],
    skills: ["@none"],
    autonomy: "suggest",
  });
  expect((await agents(app, other)).some((x) => x.name === "Mira")).toBe(false);
  const id = page.url().split("/chat/")[1]!;
  expect(await app.call("conversations.get", { id }, ws)).toMatchObject({ agent_ids: [a.id] });
  expect(await app.call("messages.list", { conversation_id: id }, ws)).toEqual([]);
  await page.reload();
  await expect(composer(page)).toHaveValue(task);
  await page.goto(app.url + "/chat/" + c.id);
  await expect(page.getByText("Added to the team")).toBeVisible();
  await expect(review).toHaveCount(0);
  await expect(composer(page)).toHaveValue("Keep these words in weekly planning");
  await page.goto(app.url + "/chat/new");
  await expect(composer(page)).toHaveValue("Unrelated new draft");
});

test("a failed chat handoff can retry without adding two agents", async ({ app, page }) => {
  const ws = await app.workspace("Local retry");
  let fail = true;
  await page.routeWebSocket("**/rpc", (socket) => {
    const host = socket.connectToServer();
    socket.onMessage((message) => {
      const frame = JSON.parse(String(message));
      if (fail && frame.op === "conversations.create") {
        fail = false;
        socket.send(
          JSON.stringify({ id: frame.id, error: { code: "unavailable", message: "Simulated interruption" } }),
        );
      } else host.send(message);
    });
  });
  await propose(app, page, ws);
  await page.getByRole("button", { name: "Review teammate" }).click();
  await page.getByRole("button", { name: "Add and open draft" }).click();
  const dialog = page.getByRole("dialog", { name: "Review teammate" });
  await expect(dialog.getByText(/The agent was added/)).toBeVisible();
  await dialog.getByLabel("First assignment").fill("Updated task after interruption");
  await dialog.getByRole("button", { name: "Open draft", exact: true }).click();
  await expect(composer(page)).toHaveValue("Updated task after interruption");
  expect((await agents(app, ws)).filter((a) => a.name === idea.name)).toHaveLength(1);
});

test("another member cannot create a suggested teammate and unexpected fields stay text", async ({
  app,
  page,
  browser,
}) => {
  const ws = await app.workspace("Local sharing");
  const c = await propose(app, page, ws, fence(idea) + "\n\n" + fence({ ...idea, name: "Another" }));
  await expect(page.getByRole("button", { name: "Review teammate" })).toHaveCount(1);
  const { code } = (await app.call("devices.pair_start", {
    name: "Member",
    role: "member",
    workspaces: [ws],
  })) as Pairing;
  const response = await fetch(app.url + "/api/pair", {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ code }),
  });
  const { ok } = (await response.json()) as { ok: { token: string } };
  const member = await browser.newPage();
  try {
    await member.goto(app.url + "/#token=" + ok.token);
    await member.goto(app.url + "/chat/" + c.id);
    await expect(member.getByText(idea.task, { exact: true })).toBeVisible();
    await expect(member.getByRole("button", { name: "Review teammate" })).toHaveCount(0);
  } finally {
    await member.close();
  }
  await propose(app, page, ws, fence({ ...idea, tools: ["files.write"] }));
  await expect(page.getByText(/This preview is incomplete/)).toBeVisible();
  await expect(page.getByRole("button", { name: "Review teammate" })).toHaveCount(0);
  expect((await agents(app, ws)).some((a) => a.name === idea.name)).toBe(false);
});

test("a second owner reviewing the same proposal sees it has already been added", async ({
  app,
  page,
  browser,
}) => {
  const ws = await app.workspace("Two reviewers");
  const source = await propose(app, page, ws);
  const second = await browser.newPage();
  try {
    await app.open(second, "/chat/" + source.id, ws);
    for (const view of [page, second]) await view.getByRole("button", { name: "Review teammate" }).click();
    const add = (view: Page) => view.getByRole("button", { name: "Add and open draft" });
    const task = page.getByLabel("First assignment");
    await task.fill("Help @Chausar start a second job");
    await expect(add(page)).toBeDisabled();
    await task.fill(idea.task);
    await page.getByLabel("Name", { exact: true }).fill("A different name");
    await add(page).click();
    await expect(composer(page)).toHaveValue(idea.task);
    await expect(second.getByText(/already on the team/)).toBeVisible();
    await expect(add(second)).toBeDisabled();
    expect(
      (await agents(app, ws)).filter((a) => a.name === "A different name" || a.name === idea.name),
    ).toHaveLength(1);
  } finally {
    await second.close();
  }
});
