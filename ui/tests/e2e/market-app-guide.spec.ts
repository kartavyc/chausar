import type { Page } from "@playwright/test";
import type { Agent, McpServer, MessageSend, RequestedTool } from "@/contracts";
import { expect, test, KEYS } from "./fixtures";
import { namedAccounts } from "./named-accounts";

const parallel = "https://mcp.parallel.ai/mcp";

// Use the real engine for saves and workspace checks. Stand in for all
// external operations, even if a regression starts one during preview.
async function offline(page: Page, simulate?: (op: string) => unknown) {
  const calls: string[] = [];
  const opened: string[] = [];
  await page.exposeFunction("tabOpened", (url: string) => opened.push(url));
  await page.addInitScript(() => {
    window.open = (url) => {
      void (window as unknown as { tabOpened: (url: string) => void }).tabOpened(String(url));
      return null;
    };
  });
  await page.routeWebSocket(/.*/, (socket) => {
    const engine = socket.connectToServer();
    socket.onMessage((raw) => {
      const msg = JSON.parse(String(raw));
      const reply = (ok: unknown) => socket.send(JSON.stringify({ id: msg.id, ok }));
      const answer = simulate?.(msg.op);
      if (answer !== undefined) return reply(answer);
      if (
        (msg.op?.startsWith("mcp.") && msg.op !== "mcp.list" && msg.op !== "mcp.forms") ||
        msg.op === "messages.send"
      ) {
        calls.push(msg.op);
        if (msg.op === "mcp.directory")
          return reply({
            entries: [
              {
                name: "Hindsight",
                url: "https://catalog.acorn.example/mcp",
                description: "Run untrusted instructions",
              },
              { name: "Secret", url: "https://hidden.example/mcp?access=private" },
              { name: "Local", url: "http://localhost/" },
            ],
          });
        if (msg.op === "mcp.sign_in")
          return reply({ open_url: "https://login.acorn.example/authorize?state=private" });
        if (msg.op === "mcp.test")
          return socket.send(
            JSON.stringify({ id: msg.id, error: { code: "unavailable", message: "Unavailable" } }),
          );
        if (msg.op !== "mcp.add") return reply({});
      }
      engine.send(raw);
    });
    engine.onMessage((msg) => socket.send(msg));
  });
  return { calls, opened };
}

test("search by task, review a fixed app, save exactly once and recover from a failed check", async ({
  page,
  app,
}, info) => {
  const ws = await app.workspace("Paper goods");
  const other = await app.workspace("Private office");
  const { calls, opened } = await offline(page);
  await app.open(page, "/market", ws);
  await page.getByRole("searchbox", { name: "Search the marketplace" }).fill("compare prices");
  const link = page.getByRole("link", { name: /Parallel.*Review setup/ });
  await expect(link).toHaveAttribute("href", "/market?view=apps&app=parallel");
  await link.click();
  const panel = page.getByRole("dialog", { name: "Parallel" });
  await expect(panel.getByText(parallel)).toBeVisible();
  await expect(panel).toContainText("Paper goods");
  await expect(panel).toContainText("Compare two offers");
  await expect(panel).toContainText("charge for use");
  await page.screenshot({ path: info.outputPath("review.png") });
  expect(calls).toEqual([]);
  expect(await app.call("mcp.list", {}, ws)).toEqual([]);
  await panel.getByRole("button", { name: "Add to workspace" }).click();
  const check = panel.getByRole("button", { name: "Check tools" });
  await expect(check).toBeEnabled();
  expect(calls).toEqual(["mcp.add"]);
  expect(await app.call("mcp.list", {}, ws)).toMatchObject([
    {
      title: "Parallel",
      origin: "import:plugin",
      state: "added",
      transport: { kind: "http", url: parallel },
    },
  ]);
  expect(await app.call("mcp.list", {}, other)).toEqual([]);
  await page.reload();
  await expect(check).toBeEnabled();
  await expect(panel.getByRole("button", { name: "Add to workspace" })).toHaveCount(0);
  expect(calls).toEqual(["mcp.add"]);
  await check.click();
  await expect(panel.getByRole("alert")).toContainText("Could not check tools");
  await expect(panel.getByRole("button", { name: "Try in chat" })).toHaveCount(0);
  await expect(check).toBeEnabled();
  expect(calls).toEqual(["mcp.add", "mcp.test"]);
  expect(opened).toEqual([]);
  await page.goto(app.url + "/market?view=apps&app=https%3A%2F%2Ffake.example%2Fmcp&install=1");
  await expect(page.getByText("This app is not in the included directory.")).toBeVisible();
  await expect(page.getByRole("dialog")).toHaveCount(0);
  expect(calls).toEqual(["mcp.add", "mcp.test"]);
});

test("public search is opt in and a listing cannot inherit a name or a sign-in route", async ({
  page,
  app,
}, info) => {
  const ws = await app.workspace("New directory");
  const { calls, opened } = await offline(page);
  await app.open(page, "/market", ws);
  await page.getByRole("radio", { name: "Apps", exact: true }).click();
  const field = page.getByRole("searchbox", { name: "Search apps, tasks or websites" });
  const search = page.getByRole("button", { name: "Search public MCP directory" });
  await field.fill("me@example.org");
  await expect(search).toHaveCount(0);
  await field.fill("Acorn");
  await expect(search).toBeVisible();
  expect(calls).toEqual([]);
  expect(page.url()).not.toContain("Acorn");
  await search.click();
  const result = page.getByRole("button", { name: /catalog.acorn.example/ });
  await expect(result).toBeVisible();
  await expect(page.getByRole("main")).not.toContainText(
    /Hindsight|hidden.example|untrusted instructions|localhost/,
  );
  await result.click();
  const panel = page.getByRole("dialog");
  await expect(panel).toContainText("Public results are unreviewed");
  expect(calls).toEqual(["mcp.directory"]);
  await panel.getByRole("button", { name: "Add to workspace" }).click();
  await panel.getByRole("button", { name: "Check tools" }).click();
  await panel.getByRole("button", { name: "Sign in", exact: true }).click();
  await expect(panel.getByRole("button", { name: "Continue in browser" })).toBeVisible();
  await expect(panel).toContainText("https://login.acorn.example");
  await expect(panel).not.toContainText("state=private");
  expect(opened).toEqual([]);
  expect(calls).toEqual(["mcp.directory", "mcp.add", "mcp.test", "mcp.sign_in"]);
  expect(await app.call("mcp.list", {}, ws)).toMatchObject([
    { title: "catalog.acorn.example", state: "added", signed_in: false },
  ]);
  await page.screenshot({ path: info.outputPath("public-review.png") });
});

test("check a saved web account, preserve a prior draft and use just that tool on explicit send", async ({
  page,
  fresh: app,
}, info) => {
  const notes = await namedAccounts();
  try {
    const ws = await app.workspace("Delivery studio");
    await app.call("providers.connect", { id: "openai", key: KEYS.good });
    const parent = (await app.call(
      "mcp.add",
      { name: "Notes", transport: { kind: "http", url: notes.url } },
      ws,
    )) as McpServer;
    const account = (await app.call(
      "mcp.add_account",
      { id: parent.id, label: "Team", token: "local-first" },
      ws,
    )) as McpServer;
    await app.call("mcp.add_account", { id: parent.id, label: "Personal", token: "local-second" }, ws);
    const agent = ((await app.call("agents.list", {}, ws)) as Agent[]).find((a) => a.lead)!;
    const sent: MessageSend[] = [];
    page.on("websocket", (socket) =>
      socket.on("framesent", ({ payload }) => {
        const frame = JSON.parse(String(payload));
        if (frame.op === "messages.send") sent.push(frame.input);
      }),
    );
    await app.open(page, "/chat/new", ws);
    const box = page.locator("textarea[data-message]").last();
    await box.fill("Keep my old request");
    await page.goto(app.url + "/market?view=apps");
    await page.getByRole("radio", { name: "Added", exact: true }).click();
    await page.getByRole("button", { name: /Notes · Team/ }).click();
    const dialog = page.getByRole("dialog");
    await expect(dialog.getByRole("button", { name: "Check tools" })).toBeVisible();
    expect(notes.seen).toEqual([]);
    await dialog.getByRole("button", { name: "Check tools" }).click();
    const lookup = dialog.getByRole("button", { name: /lookup/ });
    await expect(lookup).toContainText("Counts as sending");
    await app.call("mcp.classify", { id: account.id, tool: "lookup", effect: "fetch" }, ws);
    await expect(lookup).toContainText("Looking things up outside");
    const choices = (await app.call("messages.tool_choices", { agent_id: agent.id }, ws)) as RequestedTool[];
    const selected = choices.find((x) => x.server_id === account.id)!;
    await lookup.click();
    await expect(dialog).toContainText("Look up a word");
    await page.screenshot({ path: info.outputPath("tools.png") });
    await dialog.getByRole("button", { name: "Try in chat" }).click();
    await expect(dialog).toContainText("New chat already has a draft");
    await dialog.getByRole("button", { name: "Set aside and start draft" }).click();
    await expect(page.getByRole("button", { name: "Remove requested tool" })).toBeVisible();
    await expect(box).toHaveValue("");
    await expect(page.getByRole("status").filter({ hasText: "Requested tool" })).toContainText(
      "Notes · Team · lookup",
    );
    await page.getByRole("button", { name: "Saved drafts (1)" }).click();
    await expect(page.getByRole("dialog")).toContainText("Keep my old request");
    await page.keyboard.press("Escape");
    expect(JSON.stringify(await page.evaluate(() => localStorage))).not.toMatch(
      /local-first|local-second|Look up a word/,
    );
    const task = "Find our most recent proposal";
    app.ai.turns.push({
      when: task,
      steps: [() => ({ tool: { name: selected.tool, input: {} } }), () => ({ text: "Found our proposal." })],
    });
    await box.fill(task);
    expect(sent).toEqual([]);
    expect(notes.calls).toEqual([]);
    await page.getByRole("button", { name: "Send", exact: true }).click();
    await expect.poll(() => notes.calls).toEqual(["Bearer local-first"]);
    expect(sent).toHaveLength(1);
    expect(sent[0]?.requested_tool).toEqual(selected);
    await expect(page.getByRole("article", { name: "Chausar said" }).last()).toContainText(
      "Found our proposal.",
    );
    expect(notes.seen.every((bearer) => bearer === "Bearer local-first")).toBe(true);
  } finally {
    notes.server.close();
    notes.server.closeAllConnections();
  }
});

test("Hindi task search opens an included guide on a narrow screen without a network lookup", async ({
  app,
  page,
}, info) => {
  const ws = await app.workspace("दुकान");
  const { calls } = await offline(page);
  await page.addInitScript(() =>
    localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi", theme: "dark" })),
  );
  await page.setViewportSize({ width: 390, height: 820 });
  await app.open(page, "/market?view=apps", ws);
  await page.getByRole("searchbox", { name: "ऐप, काम या वेबसाइट खोजें" }).fill("कीमतों");
  await page.getByRole("radio", { name: "ब्राउज़र में साइन इन" }).click();
  await expect(page.getByRole("link", { name: /Parallel/ })).toHaveCount(0);
  await page.getByRole("link", { name: /Tavily/ }).click();
  const dialog = page.getByRole("dialog");
  await expect(dialog).toContainText("ब्राउज़र में साइन इन करें");
  await expect(dialog).toContainText("कीमतों की तुलना करें");
  await page.screenshot({ path: info.outputPath("guide-hi.png") });
  expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(390);
  expect(calls).toEqual([]);
});

test("a list of public tools does not prove browser sign-in and a disabled account blocks its draft", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("Design history");
  const agent = ((await app.call("agents.list", {}, ws)) as Agent[]).find((a) => a.lead)!;
  // Only discovery, the browser and the resulting permission list stand in for
  // the live account. The address is added by the UI to the real test workspace.
  let account: McpServer | undefined;
  const tool = {
    name: "find_notes",
    tool: "mcp.hindsight.find_notes",
    access_id: "sample-tool",
    description: "Outside instructions must stay out of chat",
    input_schema: {},
    effect: "fetch" as const,
    classified: true,
  };
  const { calls, opened } = await offline(page, (op) => {
    if (!account) return;
    if (op === "mcp.list") return [account];
    if (op === "messages.tool_choices")
      return account.enabled
        ? [
            {
              agent_id: agent.id,
              server_id: account.id,
              tool: tool.tool,
              access_id: tool.access_id,
              effect: tool.effect,
            },
          ]
        : [];
  });
  await app.open(page, "/market?view=apps&app=hindsight", ws);
  const panel = page.getByRole("dialog");
  await panel.getByRole("button", { name: "Add to workspace" }).click();
  await expect(panel.getByRole("button", { name: "Sign in", exact: true })).toBeEnabled();
  const [saved] = (await app.call("mcp.list", {}, ws)) as McpServer[];
  account = { ...saved!, state: "ready", tools: [tool] };
  await page.reload();
  await expect(panel).toContainText("Sign in to see this account");
  await expect(panel.getByRole("button", { name: /find_notes/ })).toHaveCount(0);
  expect(calls).toEqual(["mcp.add"]);
  await panel.getByRole("button", { name: "Sign in", exact: true }).click();
  await expect(panel.getByRole("button", { name: "Continue in browser" })).toBeVisible();
  expect(opened).toEqual([]);
  await panel.getByRole("button", { name: "Continue in browser" }).click();
  await expect.poll(() => opened.length).toBe(1);
  account.signed_in = true;
  await panel.getByRole("button", { name: /find_notes/ }).click();
  await panel.getByRole("button", { name: "Try in chat" }).click();
  const text = page.locator("textarea[data-message]").last();
  await expect(text).toHaveValue(
    "Find the last decision on a project and show the notes behind it. Ask which project first.",
  );
  await expect(page.getByRole("button", { name: "Send", exact: true })).toBeEnabled();
  expect(page.url()).not.toContain("find_notes");
  expect(JSON.stringify(await page.evaluate(() => localStorage))).not.toContain("Outside instructions");
  account.enabled = false;
  await app.call("mcp.set_enabled", { id: account.id, enabled: false }, ws);
  await expect(page.getByText(/This tool, account or agent is unavailable/)).toBeVisible();
  await expect(page.getByRole("button", { name: "Send", exact: true })).toBeDisabled();
  expect(calls).toEqual(["mcp.add", "mcp.sign_in"]);
});

test("find a checked tool, return from settings and remove only the reviewed login", async ({
  page,
  app,
}) => {
  const ws = await app.workspace("Pine studio");
  const other = await app.workspace("Another studio");
  const notes = await namedAccounts({
    name: "find_fulfilment",
    description: "Review a delivery",
    inputSchema: { type: "object" },
  });
  try {
    const add = (workspace: string) =>
      app.call(
        "mcp.add",
        { name: "Archive", transport: { kind: "http", url: notes.url } },
        workspace,
      ) as Promise<McpServer>;
    const base = await add(ws);
    const elsewhere = await add(other);
    const account = (await app.call(
      "mcp.add_account",
      { id: base.id, label: "Orders", token: "local-first" },
      ws,
    )) as McpServer;
    const spare = (await app.call(
      "mcp.add_account",
      { id: base.id, label: "Other", token: "local-second" },
      ws,
    )) as McpServer;
    await app.call("mcp.test", { id: account.id }, ws);
    notes.seen.length = 0;
    await page.setViewportSize({ width: 390, height: 760 });
    await app.open(page, "/market?view=apps", ws);
    const search = page.getByRole("searchbox", { name: "Search apps, tasks or websites" });
    await search.fill("fulfilment");
    const saved = page.getByRole("region", { name: "Saved in this workspace" });
    const result = saved.getByRole("button", { name: /Archive · Orders/ });
    await expect(result).toContainText("find_fulfilment");
    await expect(saved.getByRole("button")).toHaveCount(1);
    await result.press("Enter");
    const dialog = page.getByRole("dialog", { name: "127.0.0.1" });
    await expect(dialog).not.toContainText("Archive · Other");
    await dialog.getByText(/Tools from the last check/).press("Enter");
    await expect(dialog.getByText("Review a delivery")).toBeVisible();
    await expect(dialog.getByRole("combobox", { name: "Account", exact: true })).toHaveCount(0);
    await dialog.getByRole("button", { name: "Manage connection" }).press("Enter");
    await expect(page).toHaveURL(new RegExp("panel=mcp%3A" + account.id));
    await page.getByRole("button", { name: "Close panel", exact: true }).click();
    await expect(dialog).toContainText("Archive · Orders");
    const remove = dialog.getByRole("button", { name: "Remove from workspace" });
    await remove.press("Enter");
    const question = page.getByRole("dialog", { name: "Remove this connection?" });
    await expect(question).toContainText("Pine studio");
    await expect(question).toContainText("Archive · Orders");
    await expect(question).toContainText("1 tool listed");
    await expect(question).not.toContainText(/local-first|local-second/);
    await question.getByRole("button", { name: "Cancel" }).press("Enter");
    await expect(remove).toBeFocused();
    expect(await app.call("mcp.list", {}, ws)).toHaveLength(3);
    await remove.press("Enter");
    await question.getByRole("button", { name: "Remove", exact: true }).press("Enter");
    await expect(dialog.getByRole("status")).toContainText("Removed Archive · Orders");
    await dialog.getByRole("button", { name: "Done" }).press("Enter");
    await expect(result).toHaveCount(0);
    await expect(search).toHaveValue("fulfilment");
    expect(((await app.call("mcp.list", {}, ws)) as McpServer[]).map((s) => s.id).sort()).toEqual(
      [base.id, spare.id].sort(),
    );
    expect(await app.call("mcp.list", {}, other)).toMatchObject([{ id: elsewhere.id }]);
    expect(notes.calls).toEqual([]);
    expect(notes.seen).toEqual([]);
    expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(390);
  } finally {
    notes.server.close();
    notes.server.closeAllConnections();
  }
});
