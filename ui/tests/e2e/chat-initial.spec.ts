import type { Agent, Conversation, Pairing, PlanSaved, Skill } from "../../src/contracts";
import { expect, test } from "./fixtures";
import type { Page } from "@playwright/test";

const intro = (page: Page) => page.getByRole("region", { name: "Start this conversation" });
const editor = (page: Page) => page.locator("textarea[data-message]").last();

function requests(page: Page) {
  const ops: string[] = [];
  page.on("websocket", (socket) =>
    socket.on("framesent", ({ payload }) => {
      if (String(payload).startsWith("{")) ops.push(JSON.parse(String(payload)).op);
    }),
  );
  return ops;
}

test("an empty conversation offers a real first step without reading files or replacing a draft", async ({
  app,
  page,
}, info) => {
  const ws = await app.workspace("Design studio");
  const other = await app.workspace("Other studio");
  const path = "June brief.txt";
  await app.call("files.write", { path, text: "A draft brief" }, ws);
  await app.call("files.write", { path: "Other report.txt", text: "Unrelated report" }, other);
  const c = (await app.call("conversations.create", { title: "June review" }, ws)) as Conversation;
  const ops = requests(page);
  await app.open(page, "/chat/" + c.id, ws);
  const section = intro(page);
  const explore = section.getByRole("button", { name: /Explore paid work/ });
  await expect(explore).toBeVisible();
  await expect(section).not.toContainText(path);
  expect(ops).not.toContain("files.list");
  expect(ops).not.toContain("files.search");
  await page.screenshot({ path: info.outputPath("first-1752.png"), animations: "disabled" });
  await explore.press("Enter");
  await expect(editor(page)).toBeFocused();
  await expect(editor(page)).toHaveValue(/Ask me one question/);
  await expect(section.getByRole("button")).toHaveCount(0);
  await editor(page).fill("Save my notes");
  await page.reload();
  await expect(editor(page)).toHaveValue("Save my notes");
  await expect(section.getByRole("button")).toHaveCount(0);
  await editor(page).fill("");
  await section.getByRole("button", { name: /Work from a file/ }).click();
  const picker = page.getByRole("dialog", { name: "Browse workspace" });
  await expect(picker.getByRole("button", { name: /June brief/ })).toBeVisible();
  await expect(picker).not.toContainText("Other report");
  await picker.getByRole("button", { name: /June brief/ }).click();
  await expect(picker).toContainText("Version 1");
  await picker.getByRole("button", { name: "Attach this version" }).click();
  await expect(page.getByRole("button", { name: "Remove June brief.txt" })).toBeVisible();
  await expect(editor(page)).toHaveValue("");
  await expect(section.getByRole("button")).toHaveCount(0);
  await app.call("files.write", { path, expect_version: 1, text: "Replacement brief" }, ws);
  await editor(page).fill("Read the brief");
  await editor(page).press("Enter");
  await expect(page.getByText(/June brief.txt changed or was removed/).first()).toBeVisible();
  expect(ops).not.toContain("messages.send");
});

test("a mobile skill shortcut uses the specific permitted agent and version", async ({ app, page }, info) => {
  await page.setViewportSize({ width: 390, height: 844 });
  const ws = await app.workspace("Copy desk");
  const save = async (name: string, body: string) =>
    (await app.call("skills.save", { name, body, description: "Check the draft" }, ws)) as Skill;
  const allowed = await save("review-copy", "Compare the heading with the request");
  await save("hidden-procedure", "Use a different agent");
  const a = (await app.call(
    "agents.create",
    {
      name: "Robin",
      role: "Editor",
      description: "I refine and review your copy.",
      instructions: "Private standing instructions",
      skills: [allowed.id],
    },
    ws,
  )) as Agent;
  const c = (await app.call("conversations.create", { agent_ids: [a.id] }, ws)) as Conversation;
  const ops = requests(page);
  await app.open(page, "/chat/" + c.id, ws);
  const section = intro(page);
  await expect(section).toContainText("I refine and review your copy.");
  await expect(section).not.toContainText(/hidden-procedure|Private standing instructions/);
  const selected = section.getByRole("button", { name: /review-copy/ });
  await expect(selected).toBeInViewport();
  await expect(selected).toContainText("Version 1");
  expect(await section.evaluate((el) => el.scrollWidth <= el.clientWidth)).toBe(true);
  await page.screenshot({ path: info.outputPath("mobile-1752.png"), animations: "disabled" });
  await selected.click();
  await expect(page.getByRole("button", { name: "Remove requested skill" })).toBeVisible();
  await expect(editor(page)).toHaveValue("");
  await editor(page).fill("Proofread my introduction");
  const send = page.getByRole("button", { name: "Send", exact: true });
  await expect(send).toBeEnabled();
  await save("review-copy", "Different instructions");
  await expect(send).toBeDisabled();
  await expect(editor(page)).toHaveValue("Proofread my introduction");
  expect(ops).not.toContain("messages.send");
});

test("a team names the first responder and removes suggestions on pause or when the reader lacks access", async ({
  app,
  page,
}, info) => {
  const ws = await app.workspace("Research desk");
  const lead = (await app.call("agents.lead", {}, ws)) as Agent;
  const a = (await app.call("agents.create", { name: "Mia" }, ws)) as Agent;
  const c = (await app.call(
    "conversations.create",
    { title: "Research notes", agent_ids: [a.id, lead.id], kind: "group" },
    ws,
  )) as Conversation;
  await app.open(page, "/chat/" + c.id, ws);
  const section = intro(page);
  await expect(section).toContainText("Mia answers first.");
  await expect(section).not.toContainText(/Explore paid work|Review your plan|Add a skill/);
  await page.screenshot({ path: info.outputPath("team-1752.png"), animations: "disabled" });
  await section.getByRole("button", { name: /Draft a brief/ }).click();
  await expect(editor(page)).toHaveValue(/Help me write a brief/);
  await editor(page).fill("");
  await app.call("agents.pause", { id: a.id }, ws);
  await expect(section).toContainText("This agent is paused.");
  await expect(section.getByRole("button")).toHaveCount(0);
  const direct = (await app.call(
    "conversations.create",
    { title: "Empty conversation" },
    ws,
  )) as Conversation;
  const { plan } = (await app.call(
    "plans.save",
    { changes: { title: "Design partner outreach" } },
    ws,
  )) as PlanSaved;
  await page.goto(app.url + "/chat/" + direct.id);
  const review = section.getByRole("button", { name: /Review your plan/ });
  await expect(review).toContainText("Design partner outreach");
  await review.click();
  await expect(page).toHaveURL(app.url + "/plans/" + plan.id);
  await page.goto(app.url + "/chat/" + direct.id);
  await editor(page).fill("Private draft");
  const { code } = (await app.call("devices.pair_start", {
    name: "Reader",
    role: "viewer",
    workspaces: [ws],
  })) as Pairing;
  const r = await fetch(app.url + "/api/pair", {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ code }),
  });
  const { ok } = (await r.json()) as { ok: { token: string } };
  const ops = requests(page);
  await page.goto(app.url + "/#token=" + ok.token);
  await expect(page.getByRole("main").first()).toBeVisible();
  await page.goto(app.url + "/chat/" + direct.id);
  await expect(section).toBeVisible();
  await expect(section.getByRole("button")).toHaveCount(0);
  await expect(section).not.toContainText("Design partner outreach");
  await expect(page.locator("main").first()).not.toContainText("Private draft");
  await expect(page.locator("textarea[data-message]")).toHaveCount(0);
  expect(ops).not.toContain("messages.send");
});

test("an incoming first reply replaces the team welcome without touching a local draft", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("Two reviewers");
  const lead = (await app.call("agents.lead", {}, ws)) as Agent;
  const a = (await app.call("agents.create", { name: "Mia" }, ws)) as Agent;
  const { id } = (await app.call(
    "conversations.create",
    { kind: "group", agent_ids: [a.id, lead.id] },
    ws,
  )) as Conversation;
  await app.open(page, "/chat/" + id, ws);
  await expect(intro(page)).toContainText("Mia answers first.");
  await editor(page).fill("I am still writing");
  const when = "Does this brief cover the venue?";
  app.ai.turns.push({ when, steps: [() => ({ text: "A venue is listed." })] });
  await app.call("messages.send", { conversation_id: id, to: [a.id], text: when }, ws);
  await expect(page.getByRole("log", { name: "Conversation" }).getByText("A venue is listed.")).toBeVisible();
  await expect(editor(page)).toHaveValue("I am still writing");
  await expect(intro(page)).toHaveCount(0);
});
