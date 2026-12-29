import type { Agent, Conversation, Pairing } from "../../src/contracts";
import { expect, test } from "./fixtures";

test("terminal, settings and temporary questions share keyboard tabs beside a chat", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("Workshop desk");
  const agent = (await app.call("agents.create", { name: "Tara" }, ws)) as Agent;
  const chat = (await app.call(
    "conversations.create",
    { title: "Paper stock", agent_ids: [agent.id] },
    ws,
  )) as Conversation;
  await page.setViewportSize({ width: 1440, height: 880 });
  await app.open(page, "/chat/" + chat.id, ws);

  const main = page.getByRole("main");
  const draft = main.locator("textarea[data-message]");
  const menu = main.getByRole("button", { name: "More for this conversation" });
  const details = page.getByRole("complementary", { name: "Details" });
  const open = async (name: string) => {
    await menu.click();
    await page.getByRole("menuitem", { name, exact: true }).click();
  };
  const pin = details.getByRole("button", { name: "Keep this tab" });
  const action = async (name: string, group?: number) => {
    await details
      .getByRole("button", {
        name: group ? "Side tab options, group " + group : "Side tab options",
        exact: true,
      })
      .press("Enter");
    await page.getByRole("menuitem", { name, exact: true }).click();
  };

  await draft.fill("Leave this in the chat");
  await main.getByRole("button", { name: "Add a side tab" }).click();
  await details.getByRole("button", { name: "Agent terminal", exact: true }).click();
  await expect(details.getByRole("region", { name: "Agent terminal" })).toContainText(
    "No terminal sessions yet.",
  );
  await pin.click();
  await action("Add a side tab");
  await details.getByRole("button", { name: "Agent settings", exact: true }).click();
  await expect(details.getByRole("heading", { name: "Agent settings" })).toBeVisible();
  await pin.click();
  await open("Ask something on the side");
  const question = details.getByRole("textbox", { name: "Side question" });
  await expect(question).toBeFocused();
  await question.fill("Private working question");
  await action("Split down");
  const tab = details.getByRole("tab", { name: "Ask something on the side" });
  await expect(tab).toBeFocused();
  await expect(details.getByRole("tablist", { name: "Side tabs, group 1" }).getByRole("tab")).toHaveCount(2);
  await expect(question).toHaveValue("Private working question");

  await action("Hide side panel", 2);
  await expect(details).toHaveCount(0);
  await page.getByRole("button", { name: "Show side panel" }).press("Enter");
  await expect(tab).toHaveAttribute("aria-selected", "true");
  await expect(question).toHaveValue("Private working question");
  expect(
    await page.evaluate(() => JSON.stringify([location.href, localStorage, sessionStorage])),
  ).not.toContain("Private working question");
  await tab.press("Delete");
  await expect(question).toHaveCount(0);
  await open("Ask something on the side");
  await expect(question).toHaveValue("");
  await page.reload();
  await expect(menu).toBeVisible();
  await expect(question).toHaveCount(0);
  await expect(page).not.toHaveURL(/side-question/);
  await expect(draft).toHaveValue("Leave this in the chat");
  expect(await app.call("terminals.list", {}, ws)).toEqual([]);
  expect(await app.call("messages.list", { conversation_id: chat.id }, ws)).toEqual([]);
});

test("kept chat tabs disappear when an already connected device loses its agent grant", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("Shared workshop");
  const agent = (await app.call("agents.create", { name: "Ravi" }, ws)) as Agent;
  const chat = (await app.call("conversations.create", { agent_ids: [agent.id] }, ws)) as Conversation;
  const side = (await app.call(
    "conversations.create",
    { parent_id: chat.id, kind: "side", title: "Workshop pricing", agent_ids: [agent.id] },
    ws,
  )) as Conversation;
  const pair = (await app.call("devices.pair_start", { role: "member", workspaces: [ws] })) as Pairing;
  const response = await fetch(app.url + "/api/pair", {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ code: pair.code, name: "Workshop member" }),
  });
  expect(response.ok).toBe(true);
  const { ok } = (await response.json()) as { ok: { token: string; device_id: string } };
  const grant = (agents: Record<string, "chat">) =>
    app.call("devices.set_agents", { id: ok.device_id, workspace_id: ws, agents }, ws);
  await grant({ [agent.id]: "chat" });
  await page.setViewportSize({ width: 1440, height: 880 });
  await page.goto(app.url + "/#token=" + ok.token);
  await expect(page.getByRole("main")).toBeVisible();
  const address = app.url + "/chat/" + chat.id + "?panel=" + encodeURIComponent("conversation:" + side.id);
  await page.goto(address);
  const details = page.getByRole("complementary", { name: "Details" });
  await details.getByRole("button", { name: "Keep this tab" }).click();
  await expect(details.getByRole("tab", { name: "Workshop pricing" })).toBeVisible();
  await grant({});
  await expect(details.getByRole("tab", { name: "Workshop pricing" })).toHaveCount(0);
  await expect(details.getByText("Workshop pricing")).toHaveCount(0);
  await page.reload();
  await expect(page.getByRole("main")).toBeVisible();
  await expect(details.getByText("Workshop pricing")).toHaveCount(0);
});

test("switching chats waits for an explicit request to restore that chat’s tabs", async ({ app, page }) => {
  const ws = await app.workspace("Local shop");
  const agent = (await app.call("agents.create", { name: "Anita" }, ws)) as Agent;
  const makeChat = (title: string) =>
    app.call("conversations.create", { title, agent_ids: [agent.id] }, ws) as Promise<Conversation>;
  const first = await makeChat("Supplies");
  const next = await makeChat("Packing");
  await page.setViewportSize({ width: 1280, height: 880 });
  await app.open(page, "/chat/" + first.id, ws);

  const main = page.getByRole("main");
  const details = page.getByRole("complementary", { name: "Details" });
  const settings = details.getByRole("tab", { name: "Anita · Agent settings" });
  const switchTo = async (id: string) => {
    const link = page.locator(`[data-chat-link][href="/chat/${id}"]`).filter({ visible: true });
    if (!(await link.count())) await main.getByRole("button", { name: "Conversations", exact: true }).click();
    await link.click();
    await expect(page).toHaveURL(new RegExp("/chat/" + id + "(?:\\?|$)"));
  };
  await main.getByRole("button", { name: "More for this conversation" }).click();
  await page.getByRole("menuitem", { name: "Agent settings", exact: true }).click();
  await details.getByRole("button", { name: "Keep this tab" }).click();
  await switchTo(next.id);
  await expect(details).toHaveCount(0);
  await expect(page.getByRole("button", { name: "Show side panel" })).toHaveCount(0);
  expect(new URL(page.url()).searchParams.has("panel")).toBe(false);
  await switchTo(first.id);
  await expect(details).toHaveCount(0);
  expect(new URL(page.url()).searchParams.has("panel")).toBe(false);
  await page.getByRole("button", { name: "Show side panel" }).press("Enter");
  await expect(settings).toHaveAttribute("aria-selected", "true");

  await details.getByRole("button", { name: "Side tab options" }).click();
  await page.getByRole("menuitem", { name: "Hide side panel" }).click();
  await switchTo(next.id);
  await expect(details).toHaveCount(0);
  await switchTo(first.id);
  await expect(details).toHaveCount(0);
  await page.getByRole("button", { name: "Show side panel" }).click();
  await expect(settings).toHaveAttribute("aria-selected", "true");
});
