import { DatabaseSync } from "node:sqlite";
import type { Page } from "@playwright/test";
import type { Agent, ChannelSettings, Conversation, Message, Pairing } from "../../src/contracts";
import { expect, test, type Stage } from "./fixtures";

async function teamChat(app: Stage) {
  const ws = await app.workspace("Ceramics workshop");
  const lead = (await app.call("agents.lead", {}, ws)) as Agent;
  const member = (await app.call("agents.create", { name: "Tara" }, ws)) as Agent;
  const channel = (await app.call(
    "conversations.create",
    { title: "Workshop planning", agent_ids: [lead.id, member.id] },
    ws,
  )) as Conversation;
  const discussion = (await app.call(
    "conversations.discuss",
    { channel_id: channel.id, title: "Glaze samples" },
    ws,
  )) as Conversation;
  return { ws, channel, discussion };
}

const details = (page: Page) => page.getByRole("complementary", { name: "Details" });
const panelPath = (chat: string, key: string) => "/chat/" + chat + "?" + new URLSearchParams({ panel: key });

async function tabAction(page: Page, action: string, group?: number) {
  await details(page)
    .getByRole("button", {
      name: group ? "Side tab options, group " + group : "Side tab options",
      exact: true,
    })
    .click();
  await page.getByRole("menuitem", { name: action, exact: true }).click();
}

const privateWords = "fixture provider input that stays private";

async function addReport(app: Stage, ws: string, chat: string) {
  const input = { conversation_id: chat };
  await app.call("messages.send", { ...input, text: "Review the glaze samples" }, ws);
  const answer = async () =>
    ((await app.call("messages.list", input, ws)) as Message[]).find(
      (m) => m.sender.kind === "agent" && m.state === "complete",
    );
  await expect.poll(answer).toBeTruthy();
  const message = (await answer())!;
  const index = message.parts.length;
  const report: Extract<Message["parts"][number], { type: "tool" }> = {
    type: "tool",
    name: "provider_helper",
    call: privateWords,
    title: privateWords,
    state: "done",
    input: { provider: "claude", role: "review", actions: ["read", privateWords], calls: 2, status: "done" },
    output: privateWords,
  };
  const db = new DatabaseSync(app.home + "/chausar.sqlite");
  try {
    db.exec("PRAGMA busy_timeout = 4000");
    db.prepare("INSERT INTO message_parts(message_id,idx,item,body) VALUES(?,?,NULL,?)").run(
      message.id,
      index,
      JSON.stringify(report),
    );
  } finally {
    db.close();
  }
  return { message, index };
}

test("channel settings edit the main channel from a discussion and reopen in its saved tab", async ({
  app,
  page,
}) => {
  const { ws, channel, discussion } = await teamChat(app);
  await page.setViewportSize({ width: 1440, height: 880 });
  await app.open(page, "/chat/" + discussion.id, ws);
  const main = page.getByRole("main");
  const panel = details(page);
  await main.getByRole("button", { name: "Add a side tab", exact: true }).click();
  await panel.getByRole("button", { name: "Workspace files", exact: true }).click();
  await tabAction(page, "Add a side tab");
  await panel.getByRole("button", { name: "Team chat settings", exact: true }).click();
  await expect(page).toHaveURL(app.url + panelPath(discussion.id, "channel-settings:" + channel.id));
  await expect(panel.getByRole("tab", { name: "Team chat settings" })).toHaveAttribute(
    "aria-selected",
    "true",
  );
  const purpose = panel.getByLabel("Purpose", { exact: true });
  const save = panel.getByRole("button", { name: "Save", exact: true });
  await purpose.fill("An earlier edit");

  const settings = (await app.call("conversations.channel", { id: channel.id }, ws)) as ChannelSettings;
  await app.call("conversations.set_channel", { ...settings, purpose: "Plan the kiln schedule" }, ws);
  await expect(panel.getByRole("alert")).toContainText("Team chat settings changed");
  await expect(purpose).toHaveValue("An earlier edit");
  await expect(save).toBeDisabled();
  await panel.getByRole("button", { name: "Discard edits and reload" }).click();
  await expect(purpose).toHaveValue("Plan the kiln schedule");
  await purpose.fill("Review kiln samples");
  await panel.getByLabel("Active assignments at once").fill("0");
  await expect(save).toBeDisabled();
  await panel.getByLabel("Active assignments at once").fill("2");
  await panel.getByRole("checkbox", { name: "Mute alerts for finished replies" }).check();
  await tabAction(page, "Split down");
  await expect(panel.getByRole("tablist", { name: "Side tabs, group 2" })).toBeVisible();
  await expect(purpose).toHaveValue("Review kiln samples");
  await save.click();
  await expect
    .poll(() => app.call("conversations.channel", { id: channel.id }, ws))
    .toMatchObject({ purpose: "Review kiln samples", active_limit: 2, quiet: true });

  await main.getByRole("button", { name: "Back to Workshop planning" }).click();
  await expect(panel).toHaveCount(0);
  await expect(page.getByRole("button", { name: "Show side panel" })).toHaveCount(0);
  await expect(purpose).toHaveCount(0);
  await main.getByRole("button", { name: "Discussions", exact: true }).click();
  await page
    .getByRole("dialog", { name: "Discussions" })
    .getByRole("button", { name: "Glaze samples", exact: true })
    .click();
  await expect(panel).toHaveCount(0);
  await page.getByRole("button", { name: "Show side panel" }).press("Enter");
  await expect(purpose).toHaveValue("Review kiln samples");
  await expect(panel.getByRole("tab", { name: "Workspace files" })).toBeVisible();
  await panel.getByRole("tab", { name: "Team chat settings" }).press("Delete");
  await expect(panel.getByRole("heading", { name: "Workspace files" })).toBeVisible();

  await main.getByRole("button", { name: "Open team chat settings" }).click();
  await expect(purpose).toHaveValue("Review kiln samples");
  await app.call("conversations.archive", { id: channel.id }, ws);
  await expect(panel.getByText("Team chat settings are unavailable here.")).toBeVisible();
  await expect(purpose).toHaveCount(0);
});

test("provider reports restore as tabs and clear when their source is gone", async ({ app, page }) => {
  const { ws, channel, discussion } = await teamChat(app);
  const { message, index } = await addReport(app, ws, channel.id);

  await page.setViewportSize({ width: 1440, height: 880 });
  await app.open(page, "/chat/" + channel.id, ws);
  const main = page.getByRole("main");
  const panel = details(page);
  await main.getByRole("button", { name: "Open team chat settings" }).click();
  await panel.getByRole("button", { name: "Keep this tab" }).click();
  await main.getByRole("button", { name: /Claude helper/ }).click();
  const tab = panel.getByRole("tab", { name: "Claude helper · Review" });
  await expect(tab).toHaveAttribute("aria-selected", "true");
  await tabAction(page, "Split down");
  await expect(panel.getByRole("heading", { name: "Team chat settings" })).toBeVisible();
  const reportBody = panel.getByRole("tabpanel", { name: "Claude helper · Review" });
  await expect(reportBody).toContainText("Reported finished");
  await expect(reportBody).toContainText("2 tool calls");
  await expect(reportBody).toContainText("Read a file");
  await expect(panel).not.toContainText(privateWords);
  expect(decodeURIComponent(page.url())).not.toContain(privateWords);
  await tabAction(page, "Maximize side panel", 2);
  await expect(panel).toHaveAttribute("data-panel-maximized", "true");
  await tabAction(page, "Restore side panel", 2);
  await tabAction(page, "Hide side panel", 2);
  await expect(panel).toHaveCount(0);
  await page.getByRole("button", { name: "Show side panel" }).click();
  await expect(reportBody).toBeVisible();

  const key = "provider-helper:" + [channel.id, channel.id, message.id, index].join(":");
  await page.reload();
  await expect(reportBody).toContainText("Read a file");
  await reportBody.getByRole("button", { name: "Back to the reply" }).click();
  await expect(panel).toHaveCount(0);
  expect(new URL(page.url()).searchParams.get("message")).toBe(message.id);
  await page.goto(app.url + panelPath(discussion.id, key));
  await expect(panel.getByText("This helper report is unavailable in this chat.")).toBeVisible();
  await expect(panel.getByText("Read a file")).toHaveCount(0);

  await page.goto(app.url + panelPath(channel.id, key));
  await expect(reportBody).toContainText("Read a file");
  const { revision } = (await app.call("conversations.clear_preview", { id: channel.id }, ws)) as {
    revision: string;
  };
  await app.call("conversations.clear", { id: channel.id, revision }, ws);
  await expect(panel.getByText("This helper report is unavailable in this chat.")).toBeVisible();
  await expect(panel.getByText("Read a file")).toHaveCount(0);
  await panel.getByRole("button", { name: "Close panel" }).click();
  await expect(panel.getByRole("heading", { name: "Add a side tab" })).toBeVisible();
});

test("a report from a discussion opened beside its channel closes back to that discussion tab", async ({
  app,
  page,
}) => {
  const { ws, channel, discussion } = await teamChat(app);
  const { message } = await addReport(app, ws, discussion.id);
  await page.setViewportSize({ width: 1440, height: 880 });
  await app.open(page, panelPath(channel.id, "conversation:" + discussion.id), ws);
  const panel = details(page);
  await panel.getByRole("button", { name: /Claude helper/ }).click();
  await expect(panel.getByRole("tab", { name: "Glaze samples" })).toBeVisible();
  const report = panel.getByRole("tab", { name: "Claude helper · Review" });
  await expect(report).toHaveAttribute("aria-selected", "true");
  await expect(panel.getByRole("heading", { name: "Recent actions" })).toBeVisible();
  await panel.getByRole("button", { name: "Back to the reply" }).click();
  await expect(panel.getByRole("tab", { name: "Glaze samples" })).toHaveAttribute("aria-selected", "true");
  expect(new URL(page.url()).searchParams.get("side-message")).toBe(discussion.id + ":" + message.id);
  await panel.getByRole("button", { name: /Claude helper/ }).click();
  await report.press("Delete");
  await expect(panel.getByRole("tab", { name: "Glaze samples" })).toHaveAttribute("aria-selected", "true");
});

test("paired members do not get owner channel controls on a copied tab address", async ({ app, page }) => {
  const { ws, channel } = await teamChat(app);
  const { code } = (await app.call("devices.pair_start", { role: "member", workspaces: [ws] })) as Pairing;
  const response = await fetch(app.url + "/api/pair", {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ code, name: "Workshop member" }),
  });
  expect(response.ok).toBe(true);
  const { ok } = (await response.json()) as { ok: { token: string } };
  await page.setViewportSize({ width: 1440, height: 880 });
  await page.addInitScript(
    ([host, workspace]) => {
      localStorage.setItem("chausar.workspace", JSON.stringify({ [host]: workspace }));
      sessionStorage.setItem("chausar.window-workspace." + host, workspace);
    },
    [new URL(app.url).host, ws] as const,
  );
  await page.goto(app.url + "/#token=" + ok.token);
  await expect(page.getByRole("main")).toBeVisible();
  await page.goto(app.url + panelPath(channel.id, "channel-settings:" + channel.id));
  const panel = details(page);
  await expect(panel.getByRole("region", { name: "Shared channel memory" })).toBeVisible();
  await expect(panel.getByLabel("Purpose")).toHaveCount(0);
  await expect(panel.getByRole("button", { name: "Save" })).toHaveCount(0);
  await expect(page.getByRole("button", { name: "Open team chat settings" })).toBeVisible();
});
