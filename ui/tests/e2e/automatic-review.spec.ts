import type { Conversation } from "../../src/contracts";
import { expect, reviewModel, reviewProvider, test } from "./fixtures";

const backupModel = "gpt-4.1-mini";
const setting = { key: "permissions.automatic_review" };

test("the owner orders reviewers and an unavailable primary leaves the backup in charge", async ({
  reviewApp: app,
  page,
}) => {
  const ws = await app.workspace("Fictional review workshop");
  app.ai.models = [reviewModel, backupModel];
  await app.call("providers.detect", { id: reviewProvider }, ws);
  await app.open(page, "/settings/ai", ws);
  const choose = async (label: string, model: string) => {
    await page.getByRole("combobox", { name: label }).click();
    await page.getByRole("option", { name: `Review fixture · ${model}`, exact: true }).click();
  };
  await expect(page.getByText("Automatic approval review is off.")).toBeVisible();
  await choose("Primary review model", backupModel);
  await page.getByRole("button", { name: "Add backup review model" }).click();
  await choose("Backup review model 1", reviewModel);
  await page.getByRole("button", { name: "Move review model 2 up" }).click();
  await page.getByLabel("Daily spending cap in US dollars").fill("1.00");
  await page.getByRole("button", { name: "Save automatic review" }).click();
  await expect(page.getByText("Automatic approval review is on.")).toBeVisible();
  expect(await app.call("settings.get", setting, ws)).toEqual({
    reviewers: [
      { provider_id: reviewProvider, model: reviewModel },
      { provider_id: reviewProvider, model: backupModel },
    ],
    daily_limit_cents: 100,
  });

  const chat = (await app.call("conversations.create", { title: "Folder work" }, ws)) as Conversation;
  await app.call(
    "agents.update",
    { id: chat.agent_ids[0], provider_id: reviewProvider, model: backupModel, autonomy: "prepare" },
    ws,
  );
  const decisions = async () =>
    ((await app.call("permissions.decisions", {}, ws)) as { tool: string; review?: unknown }[]).filter(
      (d) => d.tool === "files.mkdir" && d.review,
    );
  const names = async () =>
    ((await app.call("files.list", {}, ws)) as { name: string }[]).map((entry) => entry.name);
  const approved = "fictional-folder-allowed";
  const held = "fictional-folder-held";
  const change = (prompt: string, folder: string) => ({
    when: prompt,
    steps: [
      () => ({ tool: { name: "files.mkdir", input: { path: folder } } }),
      () => ({ text: "Folder work finished." }),
    ],
  });
  app.ai.refused = [reviewModel];
  app.ai.asked = [];
  app.ai.turns.push(
    { when: "folder_create", steps: [() => ({ text: '{"decision":"allow"}' })] },
    change("First folder request", approved),
  );
  await app.call("messages.send", { conversation_id: chat.id, text: "First folder request" }, ws);
  await expect.poll(names).toContain(approved);
  await expect.poll(decisions).toEqual([
    expect.objectContaining({
      review: expect.objectContaining({ attempts: ["unavailable", "allow"], outcome: "allowed" }),
    }),
  ]);

  app.ai.turns.push(
    { when: "folder_create", steps: [() => ({ text: '{"decision":"ask"}' })] },
    change("Second folder request", held),
  );
  await app.call("messages.send", { conversation_id: chat.id, text: "Second folder request" }, ws);
  await expect
    .poll(async () => (await decisions())[0]?.review)
    .toMatchObject({
      attempts: ["unavailable", "ask"],
      outcome: "asked",
    });
  expect(await names()).not.toContain(held);
  expect(JSON.stringify(await decisions())).not.toContain("fictional-folder");
  const reviewerRequests = (app.ai.asked ?? []).filter((req) =>
    JSON.stringify(req.input).includes("folder_create"),
  );
  expect(reviewerRequests.map((req) => req.model)).toEqual([backupModel, backupModel]);
  for (const req of reviewerRequests) {
    expect(req.tools ?? []).toHaveLength(0);
    expect(JSON.stringify(req.input)).not.toContain("fictional-folder");
  }

  await page.goto(app.url + "/permissions");
  await expect(
    page.getByText(/Primary review model · Unavailable · Backup review model 1 · Allowed/),
  ).toBeVisible();
  await page.addInitScript(() => localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi" })));
  await page.reload();
  await expect(page.getByText(/समीक्षा मॉडल ने फ़ैसला आप पर छोड़ा/)).toBeVisible();
  await page.goto(app.url + "/settings/ai");
  await page.getByRole("button", { name: "अपने आप होने वाली समीक्षा बंद करें" }).click();
  await expect(page.getByText("अपने आप होने वाले कामों की समीक्षा बंद है।")).toBeVisible();
  expect(await app.call("settings.get", setting, ws)).toBeNull();
});
