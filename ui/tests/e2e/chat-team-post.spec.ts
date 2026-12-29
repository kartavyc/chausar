import type { Page } from "@playwright/test";
import type { ChatAudience, Conversation, File, Pairing, Message, TeamPost } from "../../src/contracts";
import { type Stage, test, expect, KEYS } from "./fixtures";
import { caller } from "./seed";

async function showHistory(page: Page) {
  const history = page.getByRole("button", { name: "Conversations", exact: true });
  await expect(history).toBeVisible();
  if ((await history.getAttribute("aria-expanded")) !== "true") await history.click();
  await expect(page.getByRole("complementary", { name: "Conversations", exact: true })).toBeVisible();
}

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

test("a member can delete only their own team post, and it stays gone after a retry", async ({
  fresh: app,
  page,
  browser,
}) => {
  const { ws, id, a, lead, messages } = await group(app);
  const mina = await connect(app, ws, "Mina");
  const hari = await connect(app, ws, "Hari");
  const [audience] = (await mina.call("people.audiences", { for_post: true }, ws)) as ChatAudience[];
  const draft: TeamPost = {
    conversation_id: id,
    text: "Bring the old seating plan.",
    request_id: crypto.randomUUID(),
    expected_agents: [a, lead].sort(),
    expected_access: audience!.review!.revision,
  };
  const own = (await mina.call("messages.post_to_team", draft, ws)) as Message;
  const peer = (await hari.call(
    "messages.post_to_team",
    { ...draft, text: "The blue signs are ready.", request_id: crypto.randomUUID() },
    ws,
  )) as Message;

  const other = await browser.newContext();
  try {
    const tab = await other.newPage();
    await Promise.all([mina.open(page, id), hari.open(tab, id)]);
    const row = (surface: Page, message: Message) => surface.locator(`article[id="${message.id}"]`);
    const menu = (surface: Page, message: Message) =>
      row(surface, message).getByRole("button", { name: "More for this message" });
    const deleteItem = page.getByRole("menuitem", { name: "Delete", exact: true });
    await menu(page, peer).click();
    await expect(page.getByRole("menuitem", { name: "Copy message" })).toBeVisible();
    await expect(deleteItem).toHaveCount(0);
    await expect(mina.call("messages.remove", { id: peer.id, sender: own.sender }, ws)).rejects.toThrow();
    await page.keyboard.press("Escape");

    await expect(row(tab, own)).toBeVisible();
    await menu(page, own).press("Enter");
    await deleteItem.press("Enter");
    const confirmation = page.getByRole("dialog", { name: "Delete this message?" });
    await expect(confirmation.getByRole("button", { name: "Cancel" })).toBeFocused();
    await confirmation.getByRole("button", { name: "Delete", exact: true }).click();
    await expect(confirmation).toHaveCount(0);
    await expect(row(page, own)).toHaveCount(0);
    await expect(row(tab, own)).toHaveCount(0);
    await expect(mina.call("messages.post_to_team", draft, ws)).rejects.toThrow();
    await page.reload();
    await expect(row(page, peer)).toBeVisible();
    await expect(row(page, own)).toHaveCount(0);
    expect((await messages()).map((m) => m.id)).toEqual([peer.id]);
  } finally {
    await other.close();
  }
});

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
    await Promise.all([showHistory(page), showHistory(tab)]);
    await expect(page.getByText("2 drafts", { exact: true })).toBeVisible();
    await expect(tab.getByText("2 drafts", { exact: true })).toHaveCount(0);
    await ask(page).click();
    await expect(editor(page)).toHaveValue("Please count the workshop seats");
    await post(page).click();
    await page.reload();
    await expect(teamText(page)).toHaveValue(first);
    // The local draft can be restored before the engine has verified the audience.
    await expect(page.getByRole("button", { name: "Post to team" })).toBeEnabled();
    await teamText(page).press("Enter");
    await expect(teamText(page)).toHaveValue("");
    await expect(post(page)).toBeChecked();
    await showHistory(page);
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
  await showHistory(page);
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
  await showHistory(page);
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
  await page.getByRole("article").getByRole("button", { name: "इसका जवाब दें" }).click();
  await expect(box).toBeFocused();
  await expect(page.locator("[data-team-composer]").getByText("कल सुबह नौ बजे मिलें।")).toBeVisible();
  await page.getByRole("button", { name: "इसका जवाब न दें" }).click();
  const chooser = page.waitForEvent("filechooser");
  await page.getByRole("button", { name: "फ़ाइलें जोड़ें" }).click();
  await (
    await chooser
  ).setFiles({
    name: "बहुतलंबीफ़ाइलकानामजोछोटीस्क्रीनपरभीफ़िटहोनाचाहिए.txt",
    mimeType: "text/plain",
    buffer: Buffer.from("synthetic"),
  });
  await expect(page.getByRole("list", { name: "जोड़ी गई फ़ाइलें" })).toBeVisible();
  expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(360);
  expect(await runs()).toHaveLength(0);
  await page.screenshot({ path: info.outputPath("team-post-hi.png"), animations: "disabled" });
});

test("Team replies and prepared files stay out of the agent draft and reject stale versions", async ({
  fresh: app,
  page,
}) => {
  await app.call("providers.connect", { id: "openai", key: KEYS.good });
  const { ws, id, messages, runs } = await group(app);
  await connect(app, ws, "Mina");
  const calls: string[] = [];
  let release: (() => void) | undefined;
  let sent: TeamPost | undefined;
  await page.routeWebSocket("**/rpc", (socket) => {
    const server = socket.connectToServer();
    socket.onMessage((raw) => {
      const frame = JSON.parse(String(raw)) as { op?: string; input?: TeamPost };
      if (frame.op === "messages.send" || frame.op === "messages.post_to_team") calls.push(frame.op);
      if (frame.op === "messages.post_to_team" && frame.input?.reply_to && !release) {
        sent = frame.input;
        release = () => server.send(raw);
      } else server.send(raw);
    });
  });
  await app.open(page, "/chat/" + id, ws);
  await editor(page).fill("Kept in the agent draft.");
  await post(page).click();
  const submit = page.getByRole("button", { name: "Post to team", exact: true });
  await teamText(page).fill("Workshop plan");
  await submit.click();
  const parent = page.getByRole("article").filter({ hasText: "Workshop plan" });
  await expect(parent).toBeVisible();
  const [original] = await messages();
  await parent.getByRole("button", { name: "Reply to this" }).click();
  await expect(teamText(page)).toBeFocused();
  const composer = page.locator("[data-team-composer]");
  await expect(composer.getByText("Workshop plan", { exact: true })).toBeVisible();
  await expect(submit).toBeDisabled();

  const chooser = page.waitForEvent("filechooser");
  await composer.getByRole("button", { name: "Attach files" }).click();
  await (
    await chooser
  ).setFiles({
    name: "chosen.txt",
    mimeType: "text/plain",
    buffer: Buffer.from("Choose this file"),
  });
  const data = await page.evaluateHandle(() => {
    const files = new DataTransfer();
    files.items.add(new File(["Drop this file"], "drop.txt", { type: "text/plain" }));
    return files;
  });
  await teamText(page).dispatchEvent("drop", { dataTransfer: data });
  await data.dispose();
  await expect(composer.getByText("drop.txt", { exact: true })).toBeVisible();
  await composer.getByRole("button", { name: "Remove chosen.txt" }).click();

  await ask(page).click();
  await expect(editor(page)).toHaveValue("Kept in the agent draft.");
  await expect(page.getByText("drop.txt", { exact: true })).toHaveCount(0);
  await expect(page.getByText("Replying to", { exact: true })).toHaveCount(0);
  await post(page).click();
  await expect(composer.getByText("Workshop plan", { exact: true })).toBeVisible();
  await expect(composer.getByText("drop.txt", { exact: true })).toBeVisible();
  await expect(composer.getByText("On device", { exact: false })).toBeVisible();
  await expect(submit).toBeDisabled();
  await composer.getByRole("button", { name: "Upload to workspace" }).click();
  await expect(composer.getByText("Version 1", { exact: true })).toBeVisible();
  const path = "Attachments/drop.txt";
  const file = (await app.call("files.get", { path }, ws)) as File;
  await expect(submit).toBeEnabled();

  await submit.click();
  await expect
    .poll(() => sent)
    .toMatchObject({
      text: "",
      files: [file.id],
      expect_files: [{ id: file.id, version: 1, sha256: file.sha256, name: "drop.txt" }],
      reply_to: original!.id,
      expected_reply_updated_at: original!.updated_at,
    });
  await expect(submit).toBeDisabled();
  await teamText(page).press("Control+Enter");
  expect(calls).toEqual(["messages.post_to_team", "messages.post_to_team"]);
  await app.call("files.write", { path, text: "New bytes", expect_version: 1 }, ws);
  release!();
  await expect(composer.getByText(/An attachment changed/).first()).toBeVisible();
  await expect(composer.getByText("Version 1", { exact: true })).toBeVisible();
  expect(await messages()).toHaveLength(1);

  await composer.getByRole("button", { name: "Browse workspace" }).click();
  const browser = page.getByRole("dialog", { name: "Browse workspace" });
  await browser.getByRole("button", { name: "Attachments" }).click();
  await browser.getByRole("button", { name: /drop\.txt/ }).click();
  await browser.getByRole("button", { name: "Attach this version" }).click();
  await expect(composer.getByText("Version 2", { exact: true })).toBeVisible();
  await submit.click();
  await expect.poll(messages).toMatchObject([
    {
      reply_to: original!.id,
      parts: [{ type: "team_post", attachments: [{ file_id: file.id, version: 2 }] }],
    },
    { id: original!.id },
  ]);
  expect(calls.every((op) => op === "messages.post_to_team")).toBe(true);
  expect(await runs()).toHaveLength(0);
});
