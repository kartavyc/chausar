import type { Agent, Conversation, Pairing } from "../../src/contracts";
import { expect, KEYS, test, type Stage } from "./fixtures";
import { caller } from "./seed";

type Member = { key: string; name: string };
type Review = { revision: string; people: Member[] };

async function pair(app: Stage, ws: string, name: string) {
  const invite = (await app.call("devices.pair_start", {
    name,
    role: "member",
    workspaces: [ws],
  })) as Pairing;
  const response = await fetch(app.url + "/api/pair", {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ code: invite.code, name }),
  });
  expect(response.ok).toBe(true);
  const { ok } = (await response.json()) as { ok: { token: string; device_id: string } };
  return { ...ok, call: caller(app.url, ok.token) };
}

test("selected members persist across an engine restart and selection does not grant access", async ({
  fresh,
  page,
}) => {
  await fresh.call("providers.connect", { id: "openai", key: KEYS.good });
  const ws = await fresh.workspace("Print workshop");
  const lead = (await fresh.call("agents.lead", {}, ws)) as Agent;
  const chosen = await pair(fresh, ws, "Mira fixture");
  const other = await pair(fresh, ws, "Ravi fixture");
  const review = (await fresh.call("conversations.channel_members", { agent_ids: [lead.id] }, ws)) as Review;
  expect(review.people.map((p) => p.name).sort()).toEqual(["Mira fixture", "Ravi fixture"]);
  const selected = review.people.find((p) => p.name === "Mira fixture")!;

  await fresh.open(page, "/chat/new", ws);
  await page.getByRole("button", { name: "New team chat", exact: true }).click();
  const dialog = page.getByRole("dialog", { name: "New team chat", exact: true });
  await dialog.getByLabel("Chat name").fill("Print planning");
  await expect(
    dialog.getByText("Everyone who already has access can still read this chat.", { exact: false }),
  ).toBeVisible();
  await dialog.getByRole("checkbox", { name: "Mira fixture", exact: true }).check();
  await expect(dialog.getByText("Members selected: 1")).toBeVisible();
  await dialog.getByRole("button", { name: "Create team chat", exact: true }).click();
  await expect(page.getByRole("heading", { name: "Print planning", exact: true })).toBeVisible();
  const [chat] = (await fresh.call("conversations.list", {}, ws)) as Conversation[];
  const selection = () =>
    fresh.call("conversations.channel_members", { id: chat!.id }, ws) as Promise<Review>;
  expect((await selection()).people).toEqual([selected]);
  expect(await chosen.call("conversations.get", { id: chat!.id }, ws)).toMatchObject({
    selected_member: true,
  });
  expect(await other.call("conversations.get", { id: chat!.id }, ws)).not.toHaveProperty(
    "selected_member",
    true,
  );

  await fresh.kill();
  await fresh.restart();
  expect((await selection()).people).toEqual([selected]);
  expect(await chosen.call("conversations.get", { id: chat!.id }, ws)).toMatchObject({
    selected_member: true,
  });
  expect(await other.call("conversations.get", { id: chat!.id }, ws)).not.toHaveProperty(
    "selected_member",
    true,
  );
  await page.goto(fresh.url + "/chat/" + chat!.id);
  await page.getByRole("button", { name: "Team and tasks", exact: true }).click();
  await expect(page.getByRole("region", { name: "Selected members" })).toContainText("Mira fixture");
});

test("Hindi creation rejects a revoked selection and lets the owner review again", async ({
  fresh,
  page,
}) => {
  await fresh.call("providers.connect", { id: "openai", key: KEYS.good });
  const ws = await fresh.workspace("Hindi workshop");
  const lead = (await fresh.call("agents.lead", {}, ws)) as Agent;
  const revoked = await pair(fresh, ws, "नीला fixture");
  const retained = await pair(fresh, ws, "दीया fixture");
  await page.addInitScript(() =>
    localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi", theme: "dark" })),
  );
  await fresh.open(page, "/chat/new", ws);
  await page.getByRole("button", { name: "टीम की नई बातचीत", exact: true }).click();
  const dialog = page.getByRole("dialog", { name: "टीम की नई बातचीत", exact: true });
  await dialog.getByLabel("बातचीत का नाम").fill("कार्य योजना");
  await dialog.getByRole("checkbox", { name: "नीला fixture", exact: true }).check();
  await fresh.call("devices.revoke", { id: revoked.device_id });
  const submit = dialog.getByRole("button", { name: "टीम की बातचीत शुरू करें", exact: true });
  // An event can invalidate the review before submission; otherwise the engine rejects the stale revision.
  if (await submit.isEnabled()) await submit.click();
  await expect(dialog.getByRole("alert").filter({ hasText: "टीम बदल गई है" })).toBeVisible();
  await expect(submit).toBeDisabled();
  expect(await fresh.call("conversations.list", {}, ws)).toEqual([]);
  await dialog.getByRole("button", { name: "सदस्यों का चयन हटाएँ", exact: true }).click();
  await expect(dialog.getByRole("checkbox", { name: "नीला fixture", exact: true })).toHaveCount(0);
  await dialog.getByRole("checkbox", { name: "दीया fixture", exact: true }).check();
  await expect(submit).toBeEnabled();
  await submit.click();
  await expect(page.getByRole("heading", { name: "कार्य योजना", exact: true })).toBeVisible();
  const [chat] = (await fresh.call("conversations.list", {}, ws)) as Conversation[];
  const saved = (await fresh.call("conversations.channel_members", { id: chat!.id }, ws)) as Review;
  expect(saved.people.map((p) => p.name)).toEqual(["दीया fixture"]);
  await fresh.kill();
  await fresh.restart();
  expect(
    ((await fresh.call("conversations.channel_members", { id: chat!.id }, ws)) as Review).people,
  ).toEqual(saved.people);
  expect(await retained.call("conversations.get", { id: chat!.id }, ws)).toMatchObject({
    selected_member: true,
  });
  await expect(revoked.call("conversations.get", { id: chat!.id }, ws)).rejects.toThrow();
  expect(
    ((await fresh.call("conversations.channel_members", { agent_ids: [lead.id] }, ws)) as Review).people.map(
      (p) => p.name,
    ),
  ).toEqual(["दीया fixture"]);
});
