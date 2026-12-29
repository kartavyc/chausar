import { DatabaseSync } from "node:sqlite";
import { test, expect, KEYS } from "./fixtures";
import type { Page } from "@playwright/test";

/** Fake only the desktop boundary. Never enumerate the developer's open windows or move their pointer. */
async function desktop(page: Page) {
  const fixture = {
    instance: "fictional-process",
    pid: 42,
    key: "local.fixture",
    name: "Field Notes",
    allowed: true,
  };
  const state = {
    fixture,
    staleAgent: false,
    sharedDuringReview: false,
    control: true,
    screen: false,
    reviewed: 0,
    listed: true,
    requests: 0,
    sends: [] as string[],
  };
  await page.routeWebSocket(/.*/, (socket) => {
    const host = socket.connectToServer();
    socket.onMessage((raw) => {
      const f = JSON.parse(String(raw));
      if (state.staleAgent && f.op === "agents.get")
        return socket.send(JSON.stringify({ id: f.id, ok: { id: "another-agent", state: "active" } }));
      if (f.op === "computer.apps") {
        state.requests++;
        return socket.send(
          JSON.stringify({
            id: f.id,
            ok: state.listed
              ? [fixture, { ...fixture, name: "Private", pid: 88, key: "other", blocked: "Private app" }]
              : [],
          }),
        );
      }
      if (f.op === "computer.review_window") {
        state.reviewed++;
        return socket.send(
          JSON.stringify({
            id: f.id,
            ok: {
              instance: "review_window_" + state.reviewed,
              window: {
                app: fixture.name,
                id: 32,
                pid: fixture.pid,
                title: "March draft",
                bounds: [0, 0, 200, 100],
                layer: 0,
              },
            },
          }),
        );
      }
      if (f.op === "computer.start_task") {
        state.sends.push(String(raw));
        // Never ask the host to inspect a real PID. Engine tests cover the
        // transaction and native boundary with two fictional applications.
        return socket.send(
          JSON.stringify({ id: f.id, ok: { message_id: "msg_fixture", run_id: "run_fixture" } }),
        );
      }
      if (f.op === "messages.send") state.sends.push(String(raw));
      host.send(raw);
    });
    host.onMessage((raw) => {
      const f = JSON.parse(String(raw));
      if (f.ok?.permissions?.platform && typeof f.ok.state === "string") {
        if (state.sharedDuringReview) f.ok.shared = true;
        f.ok.permissions = {
          control: state.control,
          screen: state.screen,
          verified: false,
          platform: "macos",
          guidance: state.control
            ? []
            : [
                {
                  permission: "accessibility",
                  steps:
                    "On the Mac running Chausar, open System Settings, then Privacy & Security, then Accessibility, and turn on Chausar. If it is already on, turn it off and on again: new versions of Chausar need it again.",
                  settings_url:
                    "x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility",
                },
              ],
        };
        f.ok.stop_shortcut = "ctrl+alt+mod+.";
        return socket.send(JSON.stringify(f));
      }
      socket.send(raw);
    });
  });
  return state;
}

test("Home starts a computer request without changing access or discarding the main draft", async ({
  app,
  page,
}, info) => {
  const env = await desktop(page);
  const ws = await app.workspace("North studio");
  await page.setViewportSize({ width: 1210, height: 800 });
  await app.open(page, "/", ws);
  const main = page.getByRole("main");
  await expect(main.getByText("Ways to start")).toBeVisible();
  await expect(main.getByText("Monthly goal")).toBeVisible();
  await expect(page.getByRole("navigation", { name: "Main" }).getByText("Computer control")).toHaveCount(0);
  await expect(main.getByRole("button", { name: "Use computer" })).toBeVisible();
  expect(env.requests).toBe(0);
  await page.screenshot({ path: info.outputPath("home.png") });
  await page.setViewportSize({ width: 390, height: 844 });
  await expect(main.getByRole("button", { name: "Use computer" })).toBeVisible();
  await page.screenshot({ path: info.outputPath("home-mobile.png") });
  await page.setViewportSize({ width: 1210, height: 800 });
  await main.locator("textarea").first().fill("Keep this separate");
  await main.getByRole("button", { name: "Use computer" }).click();
  const dialog = page.getByRole("dialog");
  await expect(dialog.getByRole("combobox")).toHaveText("Field Notes");
  await dialog.getByRole("textbox").fill("Read the open notes and summarise the delivery dates.");
  await page.screenshot({ path: info.outputPath("computer-start.png") });
  env.listed = false;
  await dialog.getByRole("button", { name: "Start in chat" }).click();
  await expect(dialog.getByText(/Access changed/)).toBeVisible();
  expect(env.sends).toHaveLength(0);
  env.fixture.instance = "reopened-process";
  env.listed = true;
  await dialog.getByRole("button", { name: "Refresh open apps" }).click();
  await expect(dialog.getByRole("combobox")).toHaveText("Choose");
  await expect(dialog.getByRole("button", { name: "Start in chat" })).toBeDisabled();
  await dialog.getByRole("combobox").click();
  await page.getByRole("option", { name: "Field Notes" }).click();
  await dialog.getByRole("button", { name: "Start in chat" }).click();
  await expect(page).toHaveURL(/\/chat\//);
  expect(env.sends).toHaveLength(1);
  expect(env.sends[0]).toContain("Read the open notes");
  expect(JSON.parse(env.sends[0]!)).toMatchObject({
    op: "computer.start_task",
    input: { pid: 42, instance: "reopened-process", revision: expect.any(Number) },
  });
  expect(env.sends[0]).not.toContain("Private");
  // The fake desktop never starts a real turn. Give its empty chat a title
  // so we can still verify the return path through Recent chats.
  const id = JSON.parse(env.sends[0]!).input.conversation_id;
  await app.call("conversations.update", { id, title: "Delivery dates" }, ws);
  await page.getByRole("link", { name: "Home", exact: true }).click();
  await expect(main.locator("textarea").first()).toHaveValue("Keep this separate");
  await expect(main.getByRole("heading", { name: "Recent chats" })).toBeVisible();
});

test("Settings owns computer permissions and Stop survives returning Home", async ({ app, page }, info) => {
  const env = await desktop(page);
  env.control = false;
  const ws = await app.workspace("North studio");
  await app.call("computer.allow_app", { app: "local.closed", name: "Closed editor", allowed: true }, ws);
  await app.open(page, "/", ws);
  await page.getByRole("button", { name: "Use computer" }).click();
  await expect(page.getByRole("dialog")).toContainText("then Accessibility, and turn on Chausar");
  await page.getByRole("button", { name: "Computer settings" }).click();
  await expect(page).toHaveURL(/settings\/computer/);
  const access = page.getByRole("switch", { name: "Allow Closed editor" });
  await expect(access).toBeChecked();
  await expect(page.getByRole("switch", { name: "Allow Private" })).toHaveCount(0);
  await access.click();
  await expect(access).toHaveCount(0);
  await page.screenshot({ path: info.outputPath("computer-settings.png") });
  await page.getByRole("button", { name: "Stop now" }).click();
  await expect(page.getByRole("button", { name: "Allow again" })).toBeVisible();
  await page.getByRole("link", { name: "Home", exact: true }).click();
  await page.getByRole("button", { name: "Use computer" }).click();
  await expect(page.getByRole("dialog")).toContainText("Computer control is stopped.");
  expect(env.sends).toHaveLength(0);
  await page.goto(app.url + "/computer");
  await expect(page).toHaveURL(/settings\/computer/);
  await page.getByRole("button", { name: "Allow again" }).click();
  await expect(page.getByText("Not in use", { exact: true })).toBeVisible();
  await page.setViewportSize({ width: 390, height: 844 });
  await expect(page.getByRole("heading", { name: "Computer control" })).toBeVisible();
  await page.screenshot({ path: info.outputPath("computer-narrow.png") });
});

test("a live computer handoff stays reachable outside of Settings", async ({ app, page }) => {
  await desktop(page);
  const ws = await app.workspace("Laptop");
  await app.call("computer.hand_over", { reason: "Finish signing in" }, ws);
  await app.open(page, "/", ws);
  await page.getByRole("button", { name: "Handed to you" }).click();
  await expect(page.getByText("Finish signing in")).toBeVisible();
  await page.getByRole("button", { name: "Hand back" }).click();
  await page.getByRole("link", { name: "Home", exact: true }).click();
  await expect(page.getByRole("button", { name: "An agent is in control" })).toBeVisible();
  await page.getByRole("button", { name: "Stop now" }).click();
  await expect(page.getByRole("button", { name: "An agent is in control" })).toHaveCount(0);
});

test("a local conversation draft can be resumed from Home without exposing its words", async ({
  app,
  page,
}, info) => {
  const ws = await app.workspace("North studio");
  const c = (await app.call("conversations.create", { title: "Client follow-up" }, ws)) as { id: string };
  await app.open(page, "/chat/" + c.id, ws);
  const draft = page.getByRole("textbox", { name: /Message/ }).last();
  await draft.fill("Do not send my private notes");
  await page.getByRole("link", { name: "Home", exact: true }).click();
  const resume = page.getByRole("link", { name: /Client follow-up/ });
  await expect(resume).toContainText("Draft");
  await expect(page.locator("body")).not.toContainText("my private notes");
  await page.screenshot({ path: info.outputPath("resume.png") });
  await resume.click();
  await expect(draft).toHaveValue("Do not send my private notes");
  await draft.clear();
  await page.getByRole("link", { name: "Home", exact: true }).click();
  await expect(resume).not.toContainText("Draft");
});

test("the host can see another workspace's handover and stop all from Home without reading its reason", async ({
  fresh: app,
  page,
}, info) => {
  await app.call("providers.connect", { id: "openai", key: KEYS.good });
  await desktop(page);
  const first = await app.workspace("Designs");
  const second = await app.workspace("Field notes");
  await app.call("computer.hand_over", { reason: "Only visible in Designs" }, first);
  await app.open(page, "/", second);
  const elsewhere = page.getByRole("button", { name: "Computer in use in Designs" });
  await expect(elsewhere).toBeVisible();
  await expect(page.locator("body")).not.toContainText("Only visible in Designs");
  await elsewhere.click();
  await expect(page.getByRole("button", { name: "Workspace: Field notes" })).toBeVisible();
  await expect(page.locator("body")).not.toContainText("Only visible in Designs");
  await expect(page.getByRole("button", { name: "Manage in Designs" })).toBeVisible();
  await expect(page.getByRole("button", { name: "Stop now" })).toHaveCount(0);
  await page.screenshot({ path: info.outputPath("other.png") });
  await page.getByRole("button", { name: "Manage in Designs" }).click();
  await expect(page.getByText("Only visible in Designs")).toBeVisible();
  await app.open(page, "/settings/computer", second);
  await expect(page.getByRole("button", { name: "Manage in Designs" })).toBeVisible();
  await page.getByRole("button", { name: "Stop computer control in every workspace" }).click();
  await expect(page.getByRole("button", { name: "Allow again" })).toBeVisible();
  await page.getByRole("button", { name: "Allow again" }).click();
  await expect(page.getByText("Not in use", { exact: true })).toBeVisible();
  expect(await app.call("computer.status", {}, first)).toMatchObject({ state: "stopped" });
});

test("unused invitations affect only the workspace they grant and block agents before apps are listed", async ({
  app,
  page,
}) => {
  const state = await desktop(page);
  const home = await app.workspace("Home studio");
  const team = await app.workspace("Project");
  const invitation = (await app.call("devices.pair_start", { role: "viewer", workspaces: [team] }, team)) as {
    id: string;
  };
  expect(await app.call("computer.status", {}, home)).toMatchObject({ shared: false });
  await app.open(page, "/", team);
  await page.getByRole("button", { name: "Use computer" }).click();
  await expect(page.getByRole("dialog")).toContainText("Start computer tasks in an unshared workspace.");
  expect(state.requests).toBe(0);
  await app.call("devices.pair_cancel", { id: invitation.id }, team);
  await expect(page.getByRole("dialog")).toContainText("Field Notes");
});

test("computer activity names the agent, pages back safely and rejects stale hand-back", async ({
  fresh: app,
  page,
}, info) => {
  await desktop(page);
  await app.call("providers.connect", { id: "openai", key: KEYS.good });
  const ws = await app.workspace("Harbour");
  const agent = (await app.call("agents.create", { name: "Mail helper" }, ws)) as { id: string };
  await app.call("computer.allow_app", { app: "local.fixture", name: "Field Notes", allowed: true }, ws);
  const db = new DatabaseSync(app.home + "/chausar.sqlite");
  try {
    db.exec("PRAGMA busy_timeout=3000");
    const insert = db.prepare(
      "INSERT INTO computer_actions(workspace_id,actor,app,action,outcome,at) VALUES(?,?,?,?,?,?)",
    );
    for (let n = 0; n < 27; n++) {
      insert.run(
        ws,
        "agent:" + agent.id,
        "Field Notes",
        JSON.stringify({ do: n === 0 ? "menu" : "tree", path: "Sensitive mailbox", text: "Private text" }),
        n === 0 ? "failed" : "done",
        Date.now() - 30000,
      );
    }
    await app.call("computer.hand_over", { reason: "Review the draft before continuing." }, ws);
    db.prepare(
      "UPDATE computer_control SET app='Field Notes',app_key='local.fixture',agent_id=? WHERE workspace_id=?",
    ).run(agent.id, ws);
    await app.open(page, "/settings/computer", ws);
    await expect(page.getByText("Mail helper (agent)", { exact: true })).toBeVisible();
    await expect(page.getByText("Review the draft before continuing.")).toBeVisible();
    await page.screenshot({ path: info.outputPath("handoff.png") });
    // Simulate a replacement request missed by this open screen.
    db.prepare(
      "UPDATE computer_control SET revision=revision+1,reason='A different request.' WHERE workspace_id=?",
    ).run(ws);
    await page.getByRole("button", { name: "Hand back", exact: true }).click();
    await expect(page.getByText("A different request.", { exact: true })).toBeVisible();
    await expect(page.getByRole("alert")).toContainText("Computer access changed.");
    expect(await app.call("computer.status", {}, ws)).toMatchObject({ state: "person" });
    await page.getByRole("button", { name: "Older activity" }).click();
    await expect(page.getByText("Failed", { exact: true })).toBeVisible();
    await expect(page.locator("body")).not.toContainText("Sensitive mailbox");
    await expect(page.locator("body")).not.toContainText("Private text");
    await page.getByRole("button", { name: "Newer activity" }).click();
    await expect(page.getByRole("button", { name: "Older activity" })).toBeVisible();
    await page.getByRole("switch", { name: "Needs review only" }).click();
    await expect(page.getByText("Failed", { exact: true })).toBeVisible();
    await expect(page.getByText("Read the controls", { exact: true })).toHaveCount(0);
    await expect(page.getByRole("button", { name: "Older activity" })).toHaveCount(0);
    await page.setViewportSize({ width: 390, height: 844 });
    // Settings remounts the subpage when switching from desktop to single-column navigation.
    await expect(page.getByRole("heading", { name: "Computer control", level: 1 })).toBeVisible();
    const review = page.getByRole("switch", { name: "Needs review only", exact: true });
    await expect(review).toBeVisible();
    if (!(await review.isChecked())) await review.click();
    await expect(page.getByText("Menu command", { exact: true })).toBeVisible();
    await page.getByText("Failed", { exact: true }).scrollIntoViewIfNeeded();
    await page.screenshot({ path: info.outputPath("report.png") });
    expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(true);
  } finally {
    db.close();
  }
});

test("a computer task keeps the selected agent, model and plain draft in this chat", async ({
  fresh,
  page,
}, info) => {
  const env = await desktop(page);
  const model = "gpt-5-fixture";
  fresh.ai.models = ["small-test-1", model];
  await fresh.call("providers.connect", { id: "openai", key: KEYS.good });
  const ws = await fresh.workspace("Studio desk");
  const agent = (await fresh.call("agents.create", { name: "Morgan" }, ws)) as { id: string };
  await fresh.open(page, "/chat/new?with=" + agent.id, ws);
  const draft = page.locator("textarea[data-message]");
  const open = page.getByRole("button", { name: "Use computer", exact: true });
  const d = page.getByRole("dialog", { name: "Use computer" });
  const task = d.getByRole("textbox", { name: "What should Morgan do?" });
  const send = d.getByRole("button", { name: "Send to Morgan" });
  await draft.fill("Find the next deadline");
  await page.getByRole("button", { name: /AI for this chat$/ }).click();
  await page.getByRole("combobox", { name: "AI", exact: true }).click();
  await page.getByRole("option", { name: "OpenAI", exact: true }).click();
  await page.getByRole("combobox", { name: "Model", exact: true }).click();
  await page.getByRole("option", { name: model }).click();
  await page.getByRole("button", { name: "Use for this chat" }).click();
  expect(env.requests).toBe(0);
  await open.press("Enter");
  await expect(task).toHaveValue("Find the next deadline");
  await task.fill("Find the next deadline in the open note");
  await d.getByRole("button", { name: "Keep draft" }).click();
  await expect(draft).toHaveValue("Find the next deadline in the open note");
  expect(await fresh.call("conversations.list", {}, ws)).toEqual([]);
  expect(env.sends).toEqual([]);
  await open.click();
  await expect(d.getByRole("combobox")).toHaveText("Field Notes");
  await page.screenshot({ path: info.outputPath("start.png") });
  env.staleAgent = true;
  await send.click();
  await expect(d.getByText(/The chat, agent or draft changed/)).toBeVisible();
  expect(env.sends).toEqual([]);
  env.staleAgent = false;
  await send.click();
  await expect(page).toHaveURL(/\/chat\/[^?/]+$/);
  expect(env.sends).toHaveLength(1);
  const id = new URL(page.url()).pathname.split("/").pop()!;
  const read = async () => (await fresh.call("conversations.get", { id }, ws)) as { active: unknown[] };
  await expect.poll(async () => (await read()).active.length).toBe(0);
  expect(await read()).toMatchObject({ agent_ids: [agent.id], choice: { model } });
  expect(env.sends[0]).toContain("Find the next deadline in the open note");
  expect(JSON.parse(env.sends[0]!)).toMatchObject({
    op: "computer.start_task",
    input: { pid: 42, instance: "fictional-process", revision: expect.any(Number) },
  });
  expect(env.sends[0]).not.toMatch(/local.fixture|Field Notes|Private/);
  await page.setViewportSize({ width: 390, height: 844 });
  await expect(draft).toHaveValue("");
  await draft.fill("Now find the owner");
  await page.screenshot({ path: info.outputPath("draft.png") });
  await open.click();
  await expect(task).toHaveValue("Now find the owner");
  await task.fill("@Chausar do this");
  await expect(send).toBeDisabled();
  await task.fill("Now find the owner");
  await page.screenshot({ path: info.outputPath("small.png") });
  env.listed = false;
  await send.click();
  await expect(d.getByText(/Access changed/)).toBeVisible();
  expect(env.sends).toHaveLength(1);
  env.listed = true;
  await d.getByRole("button", { name: "Refresh open apps" }).click();
  await send.click();
  await expect(d).toHaveCount(0);
  await expect(draft).toHaveValue("");
  expect(env.sends).toHaveLength(2);
  expect(env.sends[1]).toContain(id);
  expect(env.sends[1]).toContain(agent.id);
  expect(JSON.parse(env.sends[1]!)).toMatchObject({
    op: "computer.start_task",
    input: { pid: 42, instance: "fictional-process", agent_id: agent.id, conversation_id: id },
  });
  expect(await fresh.call("conversations.list", {}, ws)).toHaveLength(1);
});

test("computer control inside chat rejects shared rooms and restricted agents before app discovery", async ({
  app,
  page,
}) => {
  const env = await desktop(page);
  const ws = await app.workspace("Work room");
  const restricted = (await app.call("agents.create", { name: "Researcher", tools: ["files.*"] }, ws)) as {
    id: string;
  };
  const open = page.getByRole("button", { name: "Use computer", exact: true });
  const dialog = page.getByRole("dialog", { name: "Use computer" });
  await app.open(page, "/chat/new?with=" + restricted.id, ws);
  await open.click();
  await expect(dialog).toContainText("doesn’t have the tools");
  await app.call("devices.pair_start", { role: "viewer", workspaces: [ws] }, ws);
  await app.open(page, "/chat/new", ws);
  await open.click();
  await expect(dialog).toContainText("Start computer tasks in an unshared workspace");
  expect(env.requests).toBe(0);
  expect(env.sends).toEqual([]);
});

test("a new invitation between opening and sending blocks the request before the app list is read again", async ({
  fresh: app,
  page,
}) => {
  const env = await desktop(page);
  await app.call("providers.connect", { id: "openai", key: KEYS.good });
  const ws = await app.workspace("Before sharing");
  await app.open(page, "/chat/new", ws);
  const draft = page.locator("textarea[data-message]");
  await draft.fill("Review the totals");
  await page.getByRole("button", { name: "Use computer", exact: true }).click();
  const dialog = page.getByRole("dialog", { name: "Use computer" });
  const send = dialog.getByRole("button", { name: "Send to Chausar" });
  await expect(send).toBeEnabled();
  const before = env.requests;
  expect(before).toBeGreaterThan(0);
  env.sharedDuringReview = true;
  await send.click();
  await expect(dialog).toContainText("Start computer tasks in an unshared workspace");
  expect(env.requests).toBe(before);
  expect(env.sends).toEqual([]);
  await page.keyboard.press("Escape");
  await expect(draft).toHaveValue("Review the totals");
});

test("one window stays read only after switching away and requires a fresh review", async ({ app, page }) => {
  const state = await desktop(page);
  state.screen = true;
  await page.setViewportSize({ width: 390, height: 844 });
  await app.open(page, "/", await app.workspace("Field studio"));
  await page.getByRole("button", { name: "Use computer" }).click();
  const panel = page.getByRole("dialog");
  await panel.getByRole("textbox").fill("What date is visible?");
  await panel.getByRole("button", { name: "Ask about one window" }).click();
  await expect(panel).toContainText("March draft");
  await expect(panel).toContainText("It cannot click or type.");
  await page.evaluate(() => window.dispatchEvent(new Event("blur")));
  await expect(panel).not.toContainText("March draft");
  const send = panel.getByRole("button", { name: "Send window question" });
  await expect(send).toBeDisabled();
  await panel.getByRole("button", { name: "Review window again" }).click();
  await expect(send).toBeEnabled();
  await send.click();
  await expect.poll(() => state.sends.length).toBe(1);
  expect(JSON.parse(state.sends[0]!)).toMatchObject({
    op: "computer.start_task",
    input: { pid: 42, instance: "review_window_2", text: "What date is visible?" },
  });
  expect(state.sends[0]).not.toContain("March draft");
});
