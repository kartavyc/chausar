import type { Agent, AgentGuidance } from "../../src/contracts";
import { expect, KEYS, test } from "./fixtures";

test("workspace guidance reaches the lead and an existing agent, with a reversible style override", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("Willow Workshop");
  const other = await app.workspace("Clover Workshop");
  const lead = (await app.call("agents.lead", {}, ws)) as Agent;
  const editor = (await app.call(
    "agents.create",
    { name: "Editor", instructions: "Start quotes with a date." },
    ws,
  )) as Agent;
  const style = "Write in a gentle, conversational voice.";
  const instructions = "Use the workshop calendar.";
  const own = "Write like a technical editor.";
  const profile = (id: string) => app.call("agents.get", { id }, ws);
  const ask = async (agent_id: string) => {
    app.ai.asked = [];
    await app.call("agents.ask", { agent_id, prompt: "Check tomorrow's schedule." }, ws);
    return JSON.stringify(app.ai.asked);
  };

  app.ai.asked = [];
  await app.open(page, "/agents", ws);
  await page.getByRole("button", { name: /Shared instructions and style/ }).click();
  const dialog = page.getByRole("dialog", { name: "Shared instructions and style" });
  const save = dialog.getByRole("button", { name: "Save for workspace" });
  const shared = dialog.getByRole("textbox", { name: "Workspace reply style" });
  await expect(save).toBeDisabled();
  await shared.fill("x".repeat(1201));
  await expect(save).toBeDisabled();
  await shared.fill(style);
  await dialog.getByRole("textbox", { name: "Workspace instructions" }).fill(instructions);
  await save.click();
  await expect(dialog).toHaveCount(0);
  expect(app.ai.asked).toEqual([]);
  expect(await app.call("agents.guidance", {}, other)).toMatchObject({
    shared: { instructions: "", personality: "" },
  });
  await page.goto(app.url + "/agents/" + lead.id + "?tab=details");
  const local = page.getByRole("textbox", { name: "How it talks", exact: true });
  await expect(page.getByText("Using workspace style", { exact: true })).toBeVisible();
  await expect(local).toHaveValue("");
  await local.focus();
  await local.blur();
  expect(await profile(lead.id)).toMatchObject({ personality: lead.personality });
  expect(await ask(lead.id)).toContain(style);
  await page.goto(app.url + "/agents/" + editor.id);
  await expect(page.getByText(instructions, { exact: true })).toBeVisible();
  await expect(page.getByText(/This agent follows both sets/)).toBeVisible();
  await expect(page.getByText(style, { exact: true })).toBeVisible();
  await page.getByRole("button", { name: "Edit this agent’s style" }).click();
  await local.fill(own);
  await local.blur();
  await expect(page.getByText("Workspace style replaced for this agent")).toBeVisible();
  await page.reload();
  await expect(local).toHaveValue(own);
  const custom = await ask(editor.id);
  expect(custom).toContain(own);
  expect(custom).toContain(instructions);
  expect(custom).toContain("Start quotes with a date.");
  expect(custom).not.toContain(style);
  const reset = page.getByRole("button", { name: "Use workspace style" });
  await local.focus();
  await app.call("agents.update", { id: editor.id, personality: "Use short headings." }, ws);
  await expect(reset).toBeDisabled();
  await expect(local).toHaveValue(own);
  await local.blur();
  await expect(local).toHaveValue("Use short headings.");
  await reset.click();
  await expect(page.getByText("Using workspace style", { exact: true })).toBeVisible();
  expect(await ask(editor.id)).toContain(style);
  expect(await profile(editor.id)).toMatchObject({
    personality: "",
    instructions: editor.instructions,
    autonomy: editor.autonomy,
    tools: editor.tools,
  });
});

test("a stale workspace edit keeps its draft and cannot replace newer text", async ({ app, page }) => {
  const ws = await app.workspace("Maple Studio");
  const current = (await app.call("agents.guidance", {}, ws)) as AgentGuidance;
  await app.open(page, "/agents", ws);
  await page.getByRole("button", { name: /Shared instructions and style/ }).click();
  const dialog = page.getByRole("dialog");
  const mine = dialog.getByRole("textbox", { name: "Workspace instructions" });
  await mine.fill("Check the new dates.");
  const latest = { instructions: "Confirm dates with dispatch.", personality: "Be concise." };
  await app.call("agents.set_guidance", { workspace_id: ws, expected: current.shared, shared: latest }, ws);
  await dialog.getByRole("button", { name: "Save for workspace" }).click();
  await expect(dialog.getByText(/Shared instructions or style changed/)).toBeVisible();
  await expect(mine).toHaveValue("Check the new dates.");
  expect(await app.call("agents.guidance", {}, ws)).toMatchObject({ shared: latest });
  await dialog.getByRole("button", { name: "Cancel" }).click();
  await page.setViewportSize({ width: 390, height: 844 });
  await page.addInitScript(() => localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi" })));
  await page.reload();
  await page.getByRole("button", { name: /साझा निर्देश और शैली/ }).click();
  const text = dialog.getByRole("textbox", { name: "कार्यस्थान के निर्देश" });
  await expect(text).toHaveValue(latest.instructions);
  await text.fill("समय के साथ दिन भी लिखें।");
  await dialog.getByRole("button", { name: "कार्यस्थान के लिए सहेजें" }).click();
  await expect(dialog).toHaveCount(0);
  expect(await app.call("agents.guidance", {}, ws)).toMatchObject({
    shared: { ...latest, instructions: "समय के साथ दिन भी लिखें।" },
  });
});

test("server instructions apply across workspaces, reject a stale draft and can be withdrawn", async ({
  fresh,
  page,
}) => {
  await fresh.call("providers.connect", { id: "openai", key: KEYS.good });
  const ws = await fresh.workspace("Tulip Centre");
  const other = await fresh.workspace("Marigold Station");
  const serverText = "Always give dates in the Willow format.";
  const ask = async (workspace: string) => {
    const lead = (await fresh.call("agents.lead", {}, workspace)) as Agent;
    fresh.ai.asked = [];
    await fresh.call("agents.ask", { agent_id: lead.id, prompt: "What day is it?" }, workspace);
    expect(fresh.ai.asked.length).toBeGreaterThan(0);
    return JSON.stringify(fresh.ai.asked);
  };
  await fresh.open(page, "/settings/servers", ws);
  const edit = page.getByRole("button", { name: "Edit server instructions and style" });
  const editor = page.getByRole("dialog", { name: "Server instructions and style" });
  const field = editor.getByRole("textbox", { name: "Server instructions", exact: true });
  const save = editor.getByRole("button", { name: "Save for every agent" });
  await edit.click();
  await field.fill(serverText);
  await save.click();
  await expect(editor).toHaveCount(0);
  expect(await ask(ws)).toContain(serverText);
  expect(await ask(other)).toContain(serverText);

  await page.reload();
  await edit.click();
  await expect(field).toHaveValue(serverText);
  await field.fill("My unsaved replacement");
  const before = (await fresh.call("agents.server_guidance", {}, ws)) as { revision: string };
  await fresh.call(
    "agents.set_server_guidance",
    {
      revision: before.revision,
      shared: { personality: "", instructions: "" },
    },
    other,
  );
  await save.click();
  await expect(editor.getByText(/Shared instructions or style changed/)).toBeVisible();
  await expect(field).toHaveValue("My unsaved replacement");
  await editor.getByRole("button", { name: "Cancel" }).click();
  await edit.click();
  await expect(field).toHaveValue("");
  expect(await ask(other)).not.toContain(serverText);
});
