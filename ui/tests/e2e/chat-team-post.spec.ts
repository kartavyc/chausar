import type { Page } from "@playwright/test";
import type { Conversation, Pairing, Message } from "../../src/contracts";
import { type Stage, test, expect, KEYS } from "./fixtures";
import { caller } from "./seed";

async function group(app: Stage) {
  const ws = await app.workspace("River studio");
  const { id: a } = (await app.call("agents.create", { name: "Asha" }, ws)) as { id: string };
  const { id: lead } = (await app.call("agents.lead", {}, ws)) as { id: string };
  const { id } = (await app.call(
    "conversations.create",
    { title: "Workshop planning", agent_ids: [a, lead] },
    ws,
  )) as Conversation;
  const messages = async () => (await app.call("messages.list", { conversation_id: id }, ws)) as Message[];
  const runs = async () => (await app.call("runs.list", {}, ws)) as { agent_id: string }[];
  return { ws, id, a, lead, messages, runs };
}

async function connect(app: Stage, ws: string, name: string, role: "member" | "viewer" = "member") {
  const { code } = (await app.call("devices.pair_start", { role, workspaces: [ws] })) as Pairing;
  const r = await fetch(app.url + "/api/pair", {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ code, name }),
  });
  const { ok } = (await r.json()) as { ok: { token: string } };
  const call = caller(app.url, ok.token);
  const me = (await call("people.me", {}, ws)) as { device_id: string };
  async function open(page: Page, id: string) {
    await page.addInitScript(
      ([host, ws]) => {
        localStorage.setItem("chausar.workspace", JSON.stringify({ [host]: ws }));
        sessionStorage.setItem("chausar.window-workspace." + host, ws);
      },
      [new URL(app.url).host, ws] as const,
    );
    await page.goto(app.url + "/#token=" + ok.token);
    await expect(page.locator("main").first()).toBeVisible();
    await page.goto(app.url + "/chat/" + id);
  }
  return { open, call, device: me.device_id };
}
const post = (page: Page) => page.getByRole("radio", { name: "Team post" });
const ask = (page: Page) => page.getByRole("radio", { name: "Ask an agent" });
const teamText = (page: Page) => page.getByRole("textbox", { name: "Write a team post" });
const editor = (page: Page) => page.locator("textarea[data-message]");

test("two members can talk without starting an agent and keep separate drafts when switching", async ({
  fresh: app,
  page,
  browser,
}, info) => {
  // A shared worker may still be processing a different workspace's background request.
  // Keep the no-provider assertion strict by measuring every call on this engine.
  await app.call("providers.connect", { id: "openai", key: KEYS.good });
  app.ai.seen = [];
  app.ai.asked = [];
  const { ws, id, messages, runs, a } = await group(app);
  const mina = await connect(app, ws, "Mina");
  const hari = await connect(app, ws, "Hari");
  const other = await browser.newContext();
  try {
    const tab = await other.newPage();
    await Promise.all([mina.open(page, id), hari.open(tab, id)]);
    await expect(ask(page)).toBeChecked();
    await editor(page).fill("Please count the workshop seats");
    await ask(page).focus();
    await page.keyboard.press("ArrowRight");
    await expect(post(page)).toBeChecked();
    const first = "The room opens at nine. @Asha @everyone";
    await teamText(page).fill(first);
    await expect(page.getByText("2 drafts", { exact: true })).toBeVisible();
    await expect(tab.getByText("2 drafts", { exact: true })).toHaveCount(0);
    await ask(page).click();
    await expect(editor(page)).toHaveValue("Please count the workshop seats");
    await post(page).click();
    await page.reload();
    await expect(teamText(page)).toHaveValue(first);
    await teamText(page).press("Enter");
    await expect(teamText(page)).toHaveValue("");
    await expect(post(page)).toBeChecked();
    await expect(page.getByText("2 drafts", { exact: true })).toHaveCount(0);
    await expect(page.getByText("Draft", { exact: true })).toBeVisible();
    await expect(tab.getByRole("article").filter({ hasText: first })).toContainText("Mina");
    await post(tab).click();
    await teamText(tab).fill("I’ll bring the sign-in sheets.");
    await tab.getByRole("button", { name: "Post to team" }).click();
    await expect(page.getByRole("article").filter({ hasText: "sign-in sheets" })).toContainText("Hari");
    expect((await messages()).map((m) => m.sender)).toEqual([
      { kind: "person", device_id: hari.device },
      { kind: "person", device_id: mina.device },
    ]);
    expect(await runs()).toHaveLength(0);
    expect(app.ai.seen).toHaveLength(0);
    expect(app.ai.asked).toHaveLength(0);
    await teamText(page).fill("I’ll bring the pens.");
    await page.screenshot({ path: info.outputPath("team-post.png"), animations: "disabled" });
    await ask(page).click();
    await expect(editor(page)).toHaveValue("Please count the workshop seats");
    await editor(page).press("Enter");
    await expect.poll(runs).toMatchObject([{ agent_id: a }]);
    await expect.poll(() => JSON.stringify(app.ai.asked)).toContain("Please count the workshop seats");
    const requests = JSON.stringify(app.ai.asked);
    expect(requests).not.toContain("sign-in sheets");
    expect(requests).not.toContain("room opens");
    expect(requests).not.toContain("bring the pens");
    await post(page).click();
    await expect(teamText(page)).toHaveValue("I’ll bring the pens.");
  } finally {
    await other.close();
  }
});

test("the reviewed team must still match and private or direct chats have no team action", async ({
  page,
  app,
}, info) => {
  const { ws, id, a, lead, runs, messages } = await group(app);
  await app.open(page, "/chat/" + id, ws);
  await expect(editor(page)).toBeVisible();
  await expect(post(page)).toHaveCount(0);
  const mina = await connect(app, ws, "Mina");
  await page.reload();
  await post(page).click();
  await teamText(page).fill("The Tuesday schedule");
  await app.call("conversations.update", { id, agent_ids: [lead, a] }, ws);
  await expect(page.getByText("Team draft", { exact: true })).toBeVisible();
  await expect(page.getByRole("button", { name: "Post to team" })).toBeEnabled();
  // Leave the editor entirely and change the audience while the tab is offline.
  const url = page.url();
  await page.goto("about:blank");
  await page.context().setOffline(true);
  await connect(app, ws, "Reena", "viewer");
  await page.context().setOffline(false);
  await page.goto(url);
  const confirm = page.getByRole("button", { name: "Use current team" });
  await expect(confirm).toBeVisible();
  await expect(teamText(page)).toHaveValue("The Tuesday schedule");
  const readers = page.getByRole("region", { name: "Who can read this chat?" });
  await expect(readers).toContainText("Owners and 2 devices");
  await expect(readers).toContainText("Mina (Member)");
  await expect(readers).toContainText("Reena (Viewer)");
  await expect(readers).toContainText("Asha");
  await expect(readers).not.toContainText("Personal");
  await teamText(page).fill("The Tuesday schedule, revised");
  await expect(confirm).toBeVisible();
  await expect(page.getByRole("button", { name: "Post to team" })).toBeDisabled();
  await teamText(page).press("Enter");
  expect(await messages()).toHaveLength(0);
  await page.screenshot({ path: info.outputPath("team-change.png"), animations: "disabled" });
  await confirm.click();
  await expect(confirm).toHaveCount(0);
  await expect(page.getByRole("button", { name: "Post to team" })).toBeEnabled();
  expect(await messages()).toHaveLength(0);
  await app.call("devices.set_role", { id: mina.device, role: "viewer", workspaces: [ws] });
  await page.reload();
  await expect(teamText(page)).toHaveValue("The Tuesday schedule, revised");
  await expect(page.getByRole("button", { name: "Post to team" })).toBeDisabled();
  expect(await messages()).toHaveLength(0);
  expect(await runs()).toHaveLength(0);
  const direct = (await app.call("conversations.create", { title: "Notes" }, ws)) as Conversation;
  await page.goto(app.url + "/chat/" + direct.id);
  await expect(page.getByText("Team draft", { exact: true })).toBeVisible();
  await expect(editor(page)).toHaveValue("");
  await expect(post(page)).toHaveCount(0);
  const privateWs = (await app.call("workspaces.create", { kind: "personal", name: "My notes" })) as {
    id: string;
  };
  await connect(app, privateWs.id, "Member");
  const own = (await app.call("conversations.create", { kind: "group" }, privateWs.id)) as Conversation;
  await app.open(page, "/chat/" + own.id, privateWs.id);
  await expect(editor(page)).toHaveValue("");
  await expect(post(page)).toHaveCount(0);
});

test("Hindi team posts fit a narrow phone and Enter leaves a new line", async ({ app, page }, info) => {
  const { ws, id, runs } = await group(app);
  await connect(app, ws, "Mina");
  await page.setViewportSize({ width: 360, height: 740 });
  await page.addInitScript(() =>
    localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi", theme: "dark" })),
  );
  await app.open(page, "/chat/" + id, ws);
  await page.getByRole("radio", { name: "टीम का संदेश" }).click();
  const box = page.getByRole("textbox", { name: "टीम के लिए संदेश लिखें" });
  await box.fill("कल सुबह नौ बजे मिलें।");
  await box.press("Enter");
  await expect(box).toHaveValue("कल सुबह नौ बजे मिलें।\n");
  await box.pressSequentially("@everyone");
  await page.getByRole("button", { name: "टीम को भेजें" }).click();
  await expect(page.getByRole("article")).toContainText("नौ बजे");
  await expect(box).toHaveValue("");
  expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(360);
  expect(await runs()).toHaveLength(0);
  await page.screenshot({ path: info.outputPath("team-post-hi.png"), animations: "disabled" });
});
