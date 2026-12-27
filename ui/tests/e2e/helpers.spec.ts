import { test, expect, type Stage } from "./fixtures";
import type { Conversation, HelperPage } from "../../src/contracts";

async function delegated(app: Stage, ws: string) {
  const chat = (await app.call("conversations.create", { title: "Launch plans" }, ws)) as Conversation;
  await app.call("agents.create", { name: "Meera", role: "Designer" }, ws);
  await app.call("agents.create", { name: "Asha", role: "Writer" }, ws);
  const pass = (agent: string, title: string) => () => ({
    tool: { name: "tasks.delegate", input: { agent, title } },
  });
  app.ai.turns.push(
    {
      when: "Plan a spring announcement",
      steps: [
        pass("Meera", "Choose the palette"),
        pass("Asha", "Write the newsletter"),
        () => ({ text: "The team is working." }),
      ],
    },
    { when: "Choose the palette", steps: [() => ({ text: "A green and cream palette suits spring." })] },
    {
      when: "Write the newsletter",
      steps: [() => ({ text: "A spring newsletter. ".repeat(320), slow: true })],
    },
  );
  await app.call("messages.send", { conversation_id: chat.id, text: "Plan a spring announcement" }, ws);
  return chat.id;
}

test("follow delegated work in chat and Work, inspect results and stop the right helper", async ({
  page,
  app,
  browser,
}, info) => {
  const ws = await app.workspace("Campaign studio");
  const chat = await delegated(app, ws);
  const snapshot = async () =>
    ((await app.call("runs.helpers", { scope: "chat", id: chat }, ws)) as HelperPage).groups[0];
  await expect
    .poll(async () => (await snapshot())?.find((j) => j.title === "Write the newsletter")?.state)
    .toBe("working");
  await app.open(page, "/chat/" + chat, ws);
  const group = page.getByRole("button", { name: /Working together/ });
  await expect(group).toContainText("1 of 2 finished");
  await group.click();
  const dialog = page.getByRole("dialog", { name: "Working together" });
  await dialog.getByRole("button", { name: /Meera.*Choose the palette/ }).click();
  await expect(dialog.getByRole("heading", { name: "Result" })).toBeVisible();
  await expect(dialog).toContainText("A green and cream palette suits spring.");
  await expect(dialog.getByRole("button", { name: "Stop assignment" })).toHaveCount(0);
  await page.screenshot({ path: info.outputPath("result.png") });
  const panel = await browser.newPage({ viewport: { width: 390, height: 844 } });
  try {
    const pair = (await app.call("devices.pair_start", {
      name: "Guest",
      role: "viewer",
      workspaces: [ws],
    })) as { code: string };
    const res = await fetch(app.url + "/api/pair", {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({ code: pair.code, name: "Guest" }),
    });
    const { ok } = (await res.json()) as { ok: { token: string } };
    await panel.goto(app.url + "/#token=" + ok.token);
    await panel.goto(app.url + "/work");
    await panel.getByRole("button", { name: /Working together/ }).click();
    const readonly = panel.getByRole("dialog", { name: "Working together" });
    await readonly.getByRole("button", { name: /Asha.*Write the newsletter/ }).click();
    await expect(readonly.getByRole("button", { name: "Open chat" })).toBeVisible();
    await expect(readonly.getByRole("button", { name: "Stop assignment" })).toHaveCount(0);
    await expect(readonly.getByRole("button", { name: "Send guidance" })).toHaveCount(0);
    await expect(readonly.getByRole("button", { name: "Task and handoff" })).toHaveCount(0);
    await panel.screenshot({ path: info.outputPath("viewer.png") });
    await readonly.getByRole("button", { name: "Open chat" }).click();
    const asha = (await snapshot())?.find((r) => r.title === "Write the newsletter");
    await expect(panel).toHaveURL(new RegExp("/chat/" + asha?.conversation_id));
  } finally {
    await panel.close();
  }
  await dialog.getByRole("button", { name: /Asha.*Write the newsletter/ }).click();
  await expect(dialog.getByRole("button", { name: "Task and handoff" })).toBeVisible();
  await dialog.getByRole("button", { name: "Stop assignment" }).click();
  await expect(dialog).toContainText("Other branches continue");
  await page.screenshot({ path: info.outputPath("stop.png") });
  await dialog.getByRole("button", { name: "Confirm stop" }).click();
  await expect(dialog.getByRole("button", { name: /Asha.*Write the newsletter/ })).toContainText("Stopped");
  expect((await snapshot())?.find((r) => r.title === "Choose the palette")?.state).toBe("done");
  await page.reload();
  await group.click();
  await expect(dialog).toContainText("Stopped");
});

test("guidance is confirmed only after the named helper receives the correction", async ({
  app,
  page,
}, info) => {
  const ws = await app.workspace("Invitation studio");
  const chat = (await app.call("conversations.create", { title: "Invitation" }, ws)) as Conversation;
  await app.call("agents.create", { name: "Alia", role: "Designer" }, ws);
  let count = 0;
  app.ai.turns.push(
    {
      when: "Prepare the invitation",
      steps: [
        () => ({
          tool: { name: "tasks.delegate", input: { agent: "Alia", title: "Design the invitation" } },
        }),
        () => ({ text: "Asked Alia." }),
      ],
    },
    {
      when: "Design the invitation",
      steps: [() => ({ text: "Here is a first sketch. ".repeat(55), slow: true })],
    },
    {
      when: "Use fern green",
      steps: [
        () => {
          count++;
          return { text: "The invitation is now fern green." };
        },
      ],
    },
  );
  await app.open(page, "/chat/" + chat.id, ws);
  await app.call("messages.send", { conversation_id: chat.id, text: "Prepare the invitation" }, ws);
  await page.getByRole("button", { name: /Working together/ }).click();
  const dialog = page.getByRole("dialog", { name: "Working together" });
  await dialog.getByRole("button", { name: /Alia.*Design the invitation/ }).click();
  const field = dialog.getByRole("textbox", { name: "Guidance for Alia" });
  await field.fill("Use fern green");
  await dialog.getByRole("button", { name: "Send guidance" }).click();
  await expect(dialog.getByText("Alia received your guidance.")).toBeVisible({ timeout: 18000 });
  await expect(dialog).toContainText("The invitation is now fern green.");
  expect(count).toBe(1);
  await page.screenshot({ path: info.outputPath("guide.png") });
});
