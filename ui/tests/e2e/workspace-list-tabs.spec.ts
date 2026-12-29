import type { Agent, Conversation, Pairing } from "../../src/contracts";
import { expect, test } from "./fixtures";

test("browse real workspace files and side threads, keeping the originating chat's tabs", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("Paper workshop");
  const other = await app.workspace("Fabric workshop");
  const agent = (await app.call("agents.create", { name: "Asha" }, ws)) as Agent;
  const chat = (await app.call(
    "conversations.create",
    { title: "Paper sizing", agent_ids: [agent.id] },
    ws,
  )) as Conversation;
  const next = (await app.call(
    "conversations.create",
    { title: "Print run", agent_ids: [agent.id] },
    ws,
  )) as Conversation;
  const side = (await app.call(
    "conversations.create",
    { title: "Order calculations", parent_id: chat.id, kind: "side", agent_ids: [agent.id] },
    ws,
  )) as Conversation;
  await app.call(
    "conversations.create",
    { title: "Other order", parent_id: next.id, kind: "side", agent_ids: [agent.id] },
    ws,
  );
  await app.call("files.write", { path: "Reports/stock.txt", text: "Paper inventory" }, ws);
  await app.call("files.write", { path: "Reports/stock.txt", text: "Fabric inventory" }, other);
  await page.setViewportSize({ width: 1440, height: 880 });
  await app.open(page, "/chat/" + chat.id, ws);

  const main = page.getByRole("main");
  const details = page.getByRole("complementary", { name: "Details" });
  const fileTab = details.getByRole("tab", { name: "Workspace files", exact: true });
  const threadTab = details.getByRole("tab", { name: "Threads", exact: true });
  const add = main.getByRole("button", { name: "Add a side tab", exact: true });
  const openList = async (name: string) => {
    await add.click();
    await details.getByRole("button", { name, exact: true }).click();
  };
  const visitChat = async (id: string) => {
    const link = page.locator(`[data-chat-link][href="/chat/${id}"]`).filter({ visible: true });
    if (!(await link.count())) await main.getByRole("button", { name: "Conversations", exact: true }).click();
    await link.click();
    await expect(page).toHaveURL(new RegExp("/chat/" + id + "(?:\\?|$)"));
  };

  const draft = main.locator("textarea[data-message]");
  await draft.fill("Keep this draft here");
  await openList("Workspace files");
  await details.getByRole("button", { name: "Reports", exact: true }).press("Enter");
  await details.getByRole("button", { name: "stock.txt", exact: true }).click();
  await expect(details.getByText("Paper inventory", { exact: true })).toBeVisible();
  await expect(details.getByText("Fabric inventory", { exact: true })).toHaveCount(0);
  await fileTab.click();
  await expect(details.getByRole("button", { name: "stock.txt", exact: true })).toBeVisible();
  await expect(draft).toHaveValue("Keep this draft here");

  await openList("Threads");
  await expect(details.getByRole("button", { name: "Print run", exact: true })).toBeVisible();
  await expect(details.getByText("Other order", { exact: true })).toHaveCount(0);
  await details.getByRole("button", { name: side.title, exact: true }).click();
  await expect(details.getByRole("heading", { name: side.title })).toBeVisible();
  await expect(threadTab).toBeVisible();
  await expect(page).toHaveURL(new RegExp("/chat/" + chat.id + "\\?panel=conversation%3A" + side.id));

  await fileTab.click();
  await visitChat(next.id);
  await expect(details).toHaveCount(0);
  await expect(fileTab).toHaveCount(0);
  await expect(threadTab).toHaveCount(0);
  await visitChat(chat.id);
  await expect(details).toHaveCount(0);
  await main.getByRole("button", { name: "Show side panel" }).click();
  await expect(fileTab).toHaveAttribute("aria-selected", "true");
  await expect(details.getByRole("button", { name: "stock.txt", exact: true })).toBeVisible();
  await expect(threadTab).toBeVisible();
  await expect(draft).toHaveValue("Keep this draft here");
});

test("the discussions side tab honors a viewer's current workspace access and uses Hindi labels", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("Workshop channel");
  const other = await app.workspace("Other workshop");
  const a = (await app.call("agents.create", { name: "Tara" }, ws)) as Agent;
  const b = (await app.call("agents.create", { name: "Ravi" }, ws)) as Agent;
  const channel = (await app.call(
    "conversations.create",
    { title: "Colour review", kind: "group", agent_ids: [a.id, b.id] },
    ws,
  )) as Conversation;
  const discussion = (await app.call(
    "conversations.discuss",
    { channel_id: channel.id, title: "Blue sample" },
    ws,
  )) as Conversation;
  await app.call("conversations.discuss", { channel_id: channel.id, title: "Yellow sample" }, ws);
  await app.call("files.write", { path: "blue swatch.txt", text: "Workshop swatch" }, ws);
  await app.call("files.write", { path: "red swatch.txt", text: "Other swatch" }, other);
  const { code } = (await app.call("devices.pair_start", {
    role: "viewer",
    workspaces: [ws, other],
  })) as Pairing;
  const response = await fetch(app.url + "/api/pair", {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ code, name: "Workshop viewer" }),
  });
  expect(response.ok).toBe(true);
  const { ok } = (await response.json()) as { ok: { token: string; device_id: string } };
  await page.addInitScript(
    ([host, workspace]) => {
      localStorage.setItem("chausar.workspace", JSON.stringify({ [host]: workspace }));
      sessionStorage.setItem("chausar.window-workspace." + host, workspace);
      localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi" }));
    },
    [new URL(app.url).host, ws] as const,
  );
  await page.setViewportSize({ width: 1440, height: 880 });
  await page.goto(app.url + "/#token=" + ok.token);
  await expect(page.getByRole("main")).toBeVisible();
  await page.goto(app.url + "/chat/" + channel.id);

  await page.getByRole("main").getByRole("button", { name: "चर्चाएँ", exact: true }).click();
  await expect(page.getByRole("dialog").getByRole("button", { name: discussion.title })).toBeVisible();
  await page.keyboard.press("Escape");
  const details = page.locator("aside[data-panel]");
  const add = page.getByRole("main").getByRole("button", { name: "साइड टैब जोड़ें", exact: true });
  await add.click();
  await details.getByRole("button", { name: "कार्यक्षेत्र की फ़ाइलें", exact: true }).click();
  await expect(details.getByRole("button", { name: "blue swatch.txt", exact: true })).toBeVisible();
  await details.getByRole("button", { name: "यह टैब रखें", exact: true }).click();
  await add.click();
  await details.getByRole("button", { name: "चर्चाएँ", exact: true }).click();
  await expect(details.getByRole("tab", { name: "चर्चाएँ", exact: true })).toBeVisible();
  await expect(details.getByRole("button", { name: "Yellow sample", exact: true })).toBeVisible();
  await details.getByRole("button", { name: discussion.title, exact: true }).press("Enter");
  await expect(details.getByRole("heading", { name: discussion.title })).toBeVisible();

  await app.call("devices.set_workspaces", { id: ok.device_id, workspaces: [other] });
  await expect(details.getByText(discussion.title, { exact: true })).toHaveCount(0, { timeout: 15000 });
  await expect(details.getByRole("tab", { name: "चर्चाएँ", exact: true })).toHaveCount(0);
  await expect(details.getByRole("tab", { name: "कार्यक्षेत्र की फ़ाइलें", exact: true })).toHaveCount(0);
  const staleFiles = new URLSearchParams({ panel: "workspace-files:" + ws });
  await page.goto(app.url + "/chat/" + channel.id + "?" + staleFiles);
  await expect(details.getByText("यह अभी यहाँ नहीं दिखाया जा सकता", { exact: true })).toBeVisible();
  await expect(details.getByText("blue swatch.txt", { exact: true })).toHaveCount(0);
  await expect(details.getByText("red swatch.txt", { exact: true })).toHaveCount(0);
  const staleThreads = new URLSearchParams({ panel: "chat-threads:" + channel.id });
  await page.goto(app.url + "/chat/" + channel.id + "?" + staleThreads);
  await expect(details.getByRole("alert")).toBeVisible();
  await expect(details.getByText("Yellow sample", { exact: true })).toHaveCount(0);
});
