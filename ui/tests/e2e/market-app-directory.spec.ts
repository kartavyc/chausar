import type { Page } from "@playwright/test";
import type { Connection, McpServer } from "@/contracts";
import { expect, test } from "./fixtures";

type Reply = { ok: unknown } | { error: { code: string; message: string } };
async function offline(
  page: Page,
  url: string,
  accounts: McpServer[] = [],
  respond: (op: string, input: unknown) => Reply | undefined = () => undefined,
) {
  const calls: { op: string; input: unknown }[] = [];
  const outside: string[] = [];
  const origin = new URL(url).origin;
  await page.route("**/*", (route) => {
    if (new URL(route.request().url()).origin === origin) return route.continue();
    outside.push(route.request().url());
    return route.abort();
  });
  await page.routeWebSocket(/.*/, (socket) => {
    const engine = socket.connectToServer();
    socket.onMessage((raw) => {
      const msg = JSON.parse(String(raw));
      const changes =
        /^(mcp\.(add|add_account|test|sign_in|directory|remove)|connections\.(start|finish|repair|test|remove|native_key)|market\.install|messages\.send)$/.test(
          msg.op,
        );
      if (changes) calls.push({ op: msg.op, input: msg.input });
      const reply = respond(msg.op, msg.input);
      if (reply) return socket.send(JSON.stringify({ id: msg.id, ...reply }));
      if (msg.op === "mcp.list") return socket.send(JSON.stringify({ id: msg.id, ok: accounts }));
      if (changes) {
        return socket.send(
          JSON.stringify({
            id: msg.id,
            error: { code: "unavailable", message: "Outside calls are disabled in this fixture." },
          }),
        );
      }
      engine.send(raw);
    });
    engine.onMessage((raw) => socket.send(raw));
  });
  return { calls, outside };
}

test("browse all services, filter the pinned categories and open a service with the keyboard", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("Directory studio");
  const { calls, outside } = await offline(page, app.url);
  await app.open(page, "/market?view=apps", ws);
  const results = page.getByRole("region", { name: "Included services" });
  await expect(results.getByRole("heading")).toHaveText("Services 1–18 of 269");
  await expect(results.getByRole("link")).toHaveCount(18);
  await results.getByRole("button", { name: "Next page" }).press("Enter");
  await expect(results.getByRole("heading")).toHaveText("Services 19–36 of 269");
  await expect(results.getByRole("heading")).toBeFocused();
  await page.getByRole("combobox", { name: "App category" }).click();
  await page.getByRole("option", { name: "Documents", exact: true }).click();
  await expect(results.getByRole("heading")).toHaveText("Services 1–12 of 12");
  const search = page.getByRole("searchbox", { name: "Search apps, tasks or websites" });
  await search.fill("Google Drive");
  const result = results.getByRole("link", { name: /Google Drive/ });
  await expect(result).toBeVisible();
  await result.press("Enter");
  const review = page.getByRole("dialog", { name: "Google Drive" });
  await expect(review).toContainText("Documents");
  await expect(review).toContainText("Ask which folder and file name");
  await expect(review).toContainText("https://drivemcp.googleapis.com/mcp/v1");
  await expect(review).toContainText("your own OAuth app");
  await expect(review.getByRole("button", { name: "Add to workspace" })).toBeEnabled();
  await expect(review.getByRole("button", { name: "Sign in", exact: true })).toHaveCount(0);
  await page.keyboard.press("Escape");
  await expect(result).toBeFocused();
  expect(calls).toEqual([]);
  expect(outside).toEqual([]);
});

test("choose the Customer.io account region before saving, even with a misleading saved title", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("Letter shop");
  const outsideEU = "https://mcp.customer.io/mcp";
  const eu = "https://mcp-eu.customer.io/mcp";
  const { calls, outside } = await offline(page, app.url, [
    {
      id: "old-account",
      name: "old",
      title: "Customer.io EU",
      workspace_id: ws,
      transport: { kind: "http", url: outsideEU },
      state: "added",
      enabled: true,
      signed_in: false,
      own_client: false,
      origin: "owner",
      tools: [],
      created_at: 1,
      updated_at: 1,
    },
  ]);
  await app.open(page, "/market?view=apps", ws);
  const results = page.getByRole("region", { name: "Included services" });
  const search = page.getByRole("searchbox", { name: "Search apps, tasks or websites" });
  await search.fill("Customer.io");
  await expect(results.getByRole("link")).toHaveCount(2);
  await expect(results.getByRole("link", { name: /Outside the EU.*Saved in this workspace/ })).toBeVisible();
  const saved = page.getByRole("region", { name: "Saved in this workspace" });
  await expect(saved.getByRole("button")).toContainText("Outside the EU");
  await search.fill("customer io eu");
  await expect(results.getByRole("link")).toHaveCount(1);
  await results.getByRole("link", { name: /Customer.io EU.*European Union.*Browser sign-in/ }).press("Enter");
  const review = page.getByRole("dialog", { name: "Customer.io EU" });
  await expect(review).toContainText(eu);
  await expect(review).not.toContainText(outsideEU);
  await expect(review).toContainText("only for an EU account");
  await expect(review.getByRole("combobox")).toHaveCount(0);
  expect(calls).toEqual([]);
  await review.getByRole("button", { name: "Add to workspace" }).click();
  await expect
    .poll(() => calls)
    .toEqual([
      {
        op: "mcp.add",
        input: {
          name: "Customer.io EU",
          origin: "import:plugin",
          transport: { kind: "http", url: eu, headers: {} },
        },
      },
    ]);
  expect(outside).toEqual([]);
});

test("Hindi search distinguishes Paper Desktop from web sign-in and reuses the Monid guide", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("कागज़ की दुकान");
  const { calls, outside } = await offline(page, app.url);
  await page.addInitScript(() =>
    localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi", theme: "dark" })),
  );
  await page.setViewportSize({ width: 390, height: 820 });
  await app.open(page, "/market?view=apps", ws);
  const results = page.getByRole("region", { name: "सूची में शामिल सेवाएँ" });
  const search = page.getByRole("searchbox", { name: "ऐप, काम या वेबसाइट खोजें" });
  await search.fill("पेपर");
  await expect(results.getByRole("link")).toHaveCount(2);
  await expect(results.getByRole("link", { name: /Paper.*डेस्कटॉप ऐप.*स्थानीय प्रोग्राम/ })).toBeVisible();
  for (const [term, name, url] of [
    ["पेपर क्लाउड", "Paper Cloud", "https://mcp.paper.design/"],
    ["कस्टमर ईयू", "Customer.io EU", "https://mcp-eu.customer.io/mcp"],
    ["मोनिड", "Monid", "https://mcp.monid.ai/v1"],
    ["प्लगेंट", "Plugent", "https://app.plugent.eu/mcp"],
  ] as const) {
    await search.fill(term);
    await expect(results.getByRole("link")).toHaveCount(1);
    const link = results.getByRole("link", { name: /ब्राउज़र में साइन इन/ });
    await link.click();
    const review = page.getByRole("dialog", { name, exact: true });
    await expect(review).toContainText(url);
    await expect(review.getByRole("button", { name: "कार्यस्थल में जोड़ें" })).toBeEnabled();
    await expect(review.locator("input")).toHaveCount(0);
    await page.keyboard.press("Escape");
    await expect(link).toBeFocused();
  }
  expect(calls).toEqual([]);
  expect(outside).toEqual([]);
  expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(390);
});

test("a Hindi marketplace search opens the original Monid setup once", async ({ app, page }) => {
  const ws = await app.workspace("स्थानीय खोज");
  const { calls, outside } = await offline(page, app.url);
  await page.addInitScript(() => localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi" })));
  await app.open(page, "/market", ws);
  await page.getByRole("searchbox", { name: "बाज़ार में खोजें" }).fill("मोनिड");
  const link = page.getByRole("link", { name: /Monid/ });
  await expect(link).toHaveCount(1);
  await expect(link).toHaveAttribute("href", "/market?view=apps&app=monid");
  await link.press("Enter");
  await expect(page.getByRole("dialog", { name: "Monid" })).toContainText("https://mcp.monid.ai/v1");
  expect(calls).toEqual([]);
  expect(outside).toEqual([]);
});

test("a discovery result uses the existing plugin file review and offers no inferred endpoint", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("Local files studio");
  const { calls, outside } = await offline(page, app.url);
  await app.open(page, "/market", ws);
  await page.getByRole("searchbox", { name: "Search the marketplace" }).fill("HeyReach");
  await page.getByRole("link", { name: /HeyReach.*No built-in setup/ }).click();
  const service = page.getByRole("dialog", { name: "HeyReach" });
  await expect(service).toBeVisible();
  await expect(service).toContainText("no confirmed sign-in address");
  await expect(service.getByRole("button", { name: "Add to workspace" })).toHaveCount(0);
  await expect(service).not.toContainText(/https?:\/\//);
  await service.getByRole("button", { name: "Set up manually" }).click();
  const manual = page.getByRole("dialog", { name: "Add a tool server" });
  await expect(manual.getByLabel("Name", { exact: true })).toHaveValue("");
  await expect(manual.getByLabel("Address", { exact: true })).toHaveValue("");
  await page.keyboard.press("Escape");
  await service.getByRole("button", { name: "Import plugin", exact: true }).click();
  const picker = page.getByRole("dialog", { name: "Import plugin" });
  const file = picker.getByLabel("Plugin file", { exact: true });
  const manifest = (server: object) => ({
    name: "plugin.json",
    mimeType: "application/json",
    buffer: Buffer.from(
      JSON.stringify({
        apps: [{ name: "Untrusted title", server }],
        skills: [],
        prompts: ["Untrusted instruction"],
      }),
    ),
  });
  await file.setInputFiles(manifest({ transport: "stdio", command: "fixture-only" }));
  await expect(picker.getByRole("alert")).toContainText("needs a local program");
  await file.setInputFiles(manifest({ transport: "http", url: "https://tools.orchard.example/mcp" }));
  const review = page.getByRole("dialog", { name: "Review web tool" });
  await expect(review.getByText("https://tools.orchard.example/mcp", { exact: true })).toBeVisible();
  await expect(review).not.toContainText(/Untrusted title|Untrusted instruction|HeyReach/);
  await page.keyboard.press("Escape");
  await expect(service).toBeVisible();
  expect(calls).toEqual([]);
  expect(outside).toEqual([]);
});

test("review a named account explicitly in Hindi without using a name match or another workspace", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("छोटी दुकान");
  const account = (id: string, title: string, url: string, workspace_id = ws): McpServer => ({
    id,
    title,
    workspace_id,
    name: "saved-tool",
    account_of: "saved-tool-parent",
    transport: { kind: "http", url, headers: { Authorization: "" } },
    state: "added",
    enabled: true,
    signed_in: false,
    own_client: false,
    origin: "owner",
    tools: [],
    created_at: 1,
    updated_at: 1,
  });
  const { calls, outside } = await offline(page, app.url, [
    account("similar-000001", "Excalidraw", "https://other.orchard.example/mcp"),
    account("team-000002", "Archive · Team", "https://docs.orchard.example/mcp"),
    account("personal-000003", "Archive · Personal", "https://docs.orchard.example/mcp"),
    account("elsewhere-000004", "Another workspace", "https://docs.orchard.example/mcp", "elsewhere"),
    account("private-000005", "Private route", "https://docs.orchard.example/mcp?private=1"),
    {
      ...account("restricted-000006", "Restricted account", "https://docs.orchard.example/mcp"),
      restricted: true,
    },
  ]);
  await page.addInitScript(() =>
    localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi", theme: "dark" })),
  );
  await page.setViewportSize({ width: 390, height: 820 });
  await app.open(page, "/market?view=apps", ws);
  await page.getByRole("searchbox", { name: "ऐप, काम या वेबसाइट खोजें" }).fill("Excalidraw");
  await page.getByRole("link", { name: /Excalidraw/ }).click();
  const service = page.getByRole("dialog", { name: "Excalidraw" });
  await expect(service).toContainText("काम का सुझाव");
  await expect(service.getByRole("button", { name: "चुना हुआ खाता जाँचें" })).toHaveCount(0);
  await service.getByRole("combobox", { name: "सेव किया हुआ वेब खाता" }).click();
  await expect(page.getByRole("option")).toHaveCount(3);
  await page.getByRole("option", { name: /Archive · Team/ }).click();
  await expect(service).toContainText("https://docs.orchard.example/mcp");
  await expect(service).not.toContainText("other.orchard.example");
  await service.getByRole("button", { name: "चुना हुआ खाता जाँचें" }).click();
  const review = page.getByRole("dialog", { name: "docs.orchard.example" });
  await expect(review).toContainText("Archive · Team");
  await expect(review).not.toContainText("Archive · Personal");
  expect(calls).toEqual([]);
  await review.getByRole("button", { name: "टूल जाँचें", exact: true }).click();
  await expect.poll(() => calls).toEqual([{ op: "mcp.test", input: { id: "team-000002" } }]);
  expect(outside).toEqual([]);
  expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(390);
});

test("start Google Sheets setup from its listing and return from Connections to the same review", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("Planning studio");
  const account: Connection = {
    id: "con_fixture",
    workspace_id: ws,
    connector: "sheets",
    label: "Studio worksheets",
    method: "oauth",
    state: "signing_in",
    scopes: [],
    config: {},
    orphaned: false,
    created_at: 1,
    updated_at: 1,
  };
  let unavailable = true;
  let started = false;
  const { calls, outside } = await offline(page, app.url, [], (op) => {
    if (op === "connections.list") {
      if (unavailable) return { error: { code: "unavailable", message: "Fixture read failed" } };
      return {
        ok: [
          { ...account, id: "con_wrong_connector", connector: "gcal", label: "Wrong connector" },
          { ...account, id: "con_wrong_workspace", workspace_id: "elsewhere", label: "Wrong workspace" },
          ...(started ? [account] : []),
        ],
      };
    }
    if (op === "connections.start") {
      started = true;
      return { error: { code: "unavailable", message: "Fixture sign-in stopped" } };
    }
  });
  await app.open(page, "/market?view=apps", ws);
  await page.getByRole("radio", { name: "Direct setup" }).click();
  const listings = page.getByRole("region", { name: "Included services" });
  await expect(listings.getByRole("heading")).toHaveText("Services 1–7 of 7");
  await listings.getByRole("link", { name: /Google Sheets/ }).click();
  const review = page.getByRole("dialog", { name: "Google Sheets", exact: true });
  await expect(review.getByRole("alert")).toContainText("Could not check your existing connections");
  await expect(review.getByRole("button", { name: "Set up a direct account" })).toHaveCount(0);
  unavailable = false;
  await review.getByRole("button", { name: "Try again" }).click();
  await expect(review).toContainText("No direct account for this service in this workspace.");
  await expect(review).not.toContainText(/Wrong connector|Wrong workspace/);
  expect(calls).toEqual([]);
  await review.getByRole("button", { name: "Set up a direct account" }).click();
  const setup = page.getByRole("dialog", { name: "Connect Google Sheets" });
  await setup.getByText("Enter details manually").click();
  await setup.getByLabel("Google client ID").fill("fixture.apps.googleusercontent.com");
  await setup.getByLabel("Google client secret").fill("synthetic-value");
  await setup.getByRole("button", { name: "Continue to Google" }).click();
  await expect(setup.getByRole("alert")).toContainText("Could not confirm the sign-in");
  await setup.getByRole("button", { name: "Close", exact: true }).click();
  await expect(review).toContainText("Studio worksheets");
  await expect(review).toContainText("Setup incomplete");
  await expect(review.getByRole("button", { name: "Set up a direct account" })).toHaveCount(0);
  await review.getByRole("button", { name: "Manage in Connections" }).click();
  await expect(page).toHaveURL(/app=service-google-sheets.*panel=connector%3Asheets/);
  await expect(review).toHaveCount(0);
  await page.getByRole("button", { name: "Close panel", exact: true }).click();
  await expect(review).toContainText("Studio worksheets");
  expect(calls).toEqual([
    {
      op: "connections.start",
      input: {
        connector: "sheets",
        values: { client_id: "fixture.apps.googleusercontent.com", client_secret: "synthetic-value" },
      },
    },
  ]);
  expect(outside).toEqual([]);
});

test("review a pinned public server, add without running tools and recover after a failed check", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("Build studio");
  const url = "https://mcp.svelte.dev/mcp";
  const server: McpServer = {
    id: "mcp_fixture",
    workspace_id: ws,
    name: "svelte_docs",
    title: "Svelte Docs",
    transport: { kind: "http", url },
    state: "added",
    enabled: true,
    signed_in: false,
    own_client: false,
    origin: "import:plugin",
    tools: [],
    created_at: 1,
    updated_at: 1,
  };
  const accounts = [
    {
      ...server,
      id: "mcp_similar",
      title: "Svelte",
      transport: { kind: "http" as const, url: url + "/other" },
    },
    { ...server, id: "mcp_elsewhere", title: "Elsewhere", workspace_id: "elsewhere" },
  ];
  const { calls, outside } = await offline(page, app.url, accounts, (op) => {
    if (op === "mcp.add") {
      accounts.push(server);
      return { ok: server };
    }
  });
  await app.open(page, "/market?view=apps&app=service-svelte", ws);
  const review = page.getByRole("dialog", { name: "Svelte", exact: true });
  await expect(review).toContainText(url);
  await expect(review.getByRole("combobox", { name: "Account" })).toHaveCount(0);
  expect(calls).toEqual([]);
  await review.getByRole("button", { name: "Add to workspace" }).click();
  const check = review.getByRole("button", { name: "Check tools", exact: true });
  await expect(check).toBeEnabled();
  expect(calls).toEqual([
    {
      op: "mcp.add",
      input: {
        name: "Svelte Docs",
        origin: "import:plugin",
        transport: { kind: "http", url, headers: {} },
      },
    },
  ]);
  await check.click();
  await expect(review.getByRole("alert")).toContainText("Could not check tools.");
  await expect(review.getByRole("button", { name: "Try in chat" })).toHaveCount(0);
  await review.getByRole("button", { name: "Manage connection" }).click();
  await expect(page).toHaveURL(/app=service-svelte.*panel=mcp%3Amcp_fixture/);
  await expect(review).toHaveCount(0);
  await page.getByRole("button", { name: "Close panel", exact: true }).click();
  await expect(check).toBeEnabled();
  await review.getByRole("button", { name: "Manage connection" }).click();
  await expect(review).toHaveCount(0);
  accounts.splice(accounts.indexOf(server), 1, { ...server, id: "mcp_replacement", title: "Replacement" });
  await page.getByRole("button", { name: "Close panel", exact: true }).click();
  await expect(review.getByRole("alert")).toContainText("The account changed");
  await expect(check).toHaveCount(0);
  expect(calls.slice(1)).toEqual([{ op: "mcp.test", input: { id: "mcp_fixture" } }]);
  expect(outside).toEqual([]);
});

test("a web listing saves only its pinned address and separately reviews the sign-in site", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("Design studio");
  const url = "https://mcp.canva.com/mcp";
  const accounts: McpServer[] = [];
  const opened: string[] = [];
  await page.exposeFunction("recordSite", (value: string) => opened.push(value));
  await page.addInitScript(() => {
    window.open = (value) => {
      void (window as unknown as { recordSite: (v: string) => void }).recordSite(String(value));
      return null;
    };
  });
  const { calls, outside } = await offline(page, app.url, accounts, (op) => {
    if (op === "mcp.add") {
      const saved: McpServer = {
        id: "mcp_design",
        workspace_id: ws,
        title: "Canva",
        name: "canva",
        transport: { kind: "http", url, headers: {} },
        enabled: true,
        state: "added",
        signed_in: false,
        own_client: false,
        tools: [],
        origin: "import:plugin",
        created_at: 1,
        updated_at: 1,
      };
      accounts.push(saved);
      return { ok: saved };
    }
    if (op === "mcp.sign_in")
      return { ok: { open_url: "https://login.design.example/authorize?state=private" } };
  });
  await app.open(page, "/market?view=apps&app=service-canva&install=1&url=https%3A%2F%2Fother.example", ws);
  const review = page.getByRole("dialog", { name: "Canva" });
  await expect(review).toContainText(url);
  await expect(review).not.toContainText("other.example");
  expect(calls).toEqual([]);
  await review.getByRole("button", { name: "Add to workspace" }).click();
  const login = review.getByRole("button", { name: "Sign in", exact: true });
  await expect(login).toBeEnabled();
  expect(calls).toEqual([
    {
      op: "mcp.add",
      input: { name: "Canva", origin: "import:plugin", transport: { kind: "http", url, headers: {} } },
    },
  ]);
  await login.click();
  await expect(review.getByRole("button", { name: "Continue in browser" })).toBeVisible();
  await expect(review).toContainText("https://login.design.example");
  await expect(review).not.toContainText("state=private");
  expect(calls.slice(1)).toEqual([{ op: "mcp.sign_in", input: { id: "mcp_design" } }]);
  expect(opened).toEqual([]);
  expect(outside).toEqual([]);
});

test("access key setup waits for every field and clears private inputs after failure", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("Local key review");
  const { calls, outside } = await offline(page, app.url);
  await app.open(page, "/market?view=apps", ws);
  const results = page.getByRole("region", { name: "Included services" });
  await page.getByRole("radio", { name: "No built-in setup" }).click();
  await expect(results.getByRole("heading")).toHaveText("Services 1–2 of 2");
  await expect(results.getByRole("link", { name: /Excalidraw/ })).toBeVisible();
  await expect(results.getByRole("link", { name: /HeyReach/ })).toBeVisible();
  await page.getByRole("radio", { name: "Access key" }).click();
  await expect(results.getByRole("heading")).toHaveText("Services 1–10 of 10");
  await results.getByRole("link", { name: /HighLevel/ }).click();
  const review = page.getByRole("dialog", { name: "HighLevel" });
  await expect(review).toContainText("https://services.leadconnectorhq.com/mcp");
  await expect(review).toContainText("same sub-account");
  const token = review.getByLabel("Bearer token");
  const location = review.getByLabel("locationId");
  const save = review.getByRole("button", { name: "Add to workspace" });
  await token.fill("Bearer synthetic-value");
  await save.click();
  await expect(location).toBeFocused();
  expect(calls).toEqual([]);
  await location.fill("local-west");
  await save.click();
  await expect(review.getByRole("alert")).toContainText("Could not confirm");
  await expect(token).toHaveValue("");
  await expect(location).toHaveValue("");
  expect(calls).toEqual([
    {
      op: "mcp.add",
      input: {
        origin: "import:plugin",
        name: "HighLevel",
        transport: {
          kind: "http",
          url: "https://services.leadconnectorhq.com/mcp",
          headers: { Authorization: "Bearer synthetic-value", locationId: "local-west" },
        },
      },
    },
  ]);
  expect(outside).toEqual([]);
});

test("team policy blocks new catalog setup before asking for a key", async ({ app, page }) => {
  const ws = await app.workspace("Restricted studio");
  const { calls, outside } = await offline(page, app.url, [], (op) => {
    if (op === "devices.team_integration_policy") return { ok: { allow_personal_integrations: false } };
  });
  await app.open(page, "/market?view=apps&app=service-render", ws);
  const review = page.getByRole("dialog", { name: "Render" });
  await expect(review).toContainText("Personal integrations are switched off");
  await expect(review.getByLabel("Bearer token")).toHaveCount(0);
  await expect(review.getByRole("button", { name: "Add to workspace" })).toHaveCount(0);
  for (const id of ["parallel", "service-svelte", "service-obsidian", "service-heyreach"]) {
    await page.goto(app.url + "/market?view=apps&app=" + id);
    const blocked = page.getByRole("dialog");
    await expect(blocked).toContainText("Personal integrations are switched off");
    await expect(
      blocked.getByRole("button", { name: /Add to workspace|Add program|Set up manually|Import plugin/ }),
    ).toHaveCount(0);
    await expect(blocked.locator('input[type="password"]')).toHaveCount(0);
  }
  await page.getByRole("button", { name: "Browse this category" }).press("Enter");
  await expect(page.getByRole("dialog")).toHaveCount(0);
  await expect(page.getByRole("combobox", { name: "App category" })).toContainText("Automation");
  await expect(page.getByRole("link", { name: /Buffer/ })).toBeVisible();
  expect(calls).toEqual([]);
  expect(outside).toEqual([]);
});

test("local program review validates paths and saves manifest settings without running the program", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("Local tools studio");
  const accounts: McpServer[] = [];
  const { calls, outside } = await offline(page, app.url, accounts, (op, input) => {
    if (op === "mcp.add") {
      const add = input as {
        name: string;
        transport: {
          kind: "stdio";
          command: string;
          args: string[];
          cwd: string | null;
          env: Record<string, string>;
        };
      };
      const saved: McpServer = {
        id: "mcp_obsidian",
        workspace_id: ws,
        title: add.name,
        name: "obsidian",
        transport: {
          kind: "stdio",
          command: add.transport.command,
          args: add.transport.args,
          cwd: add.transport.cwd,
          env: Object.fromEntries(Object.keys(add.transport.env).map((key) => [key, ""])),
        },
        state: "added",
        enabled: true,
        signed_in: false,
        own_client: false,
        origin: "import:service-obsidian",
        tools: [],
        created_at: 1,
        updated_at: 1,
      };
      accounts.push(saved);
      return { ok: saved };
    }
  });
  await app.open(page, "/market?view=apps", ws);
  const results = page.getByRole("region", { name: "Included services" });
  await page.getByRole("radio", { name: "Local program" }).click();
  await expect(results.getByRole("heading")).toHaveText("Services 1–8 of 8");
  await results.getByRole("link", { name: /Paper/ }).click();
  const paper = page.getByRole("dialog", { name: "Paper" });
  await expect(paper.getByLabel("Program", { exact: true })).toHaveValue("");
  await expect(paper.getByLabel(/Arguments/)).toHaveValue("mcp");
  await paper.getByLabel("Program", { exact: true }).fill("~/.paper/bin/paper");
  await paper.getByRole("button", { name: "Add program" }).click();
  await expect(paper.getByLabel("Program", { exact: true })).toBeFocused();
  expect(calls).toEqual([]);
  await page.keyboard.press("Escape");

  await expect(paper).toHaveCount(0);
  await expect(page.getByRole("radio", { name: "Local program" })).toBeChecked();
  await expect(results.getByRole("heading")).toHaveText("Services 1–8 of 8");
  await results.getByRole("link", { name: /Obsidian/ }).click();
  const obsidian = page.getByRole("dialog", { name: "Obsidian" });
  await expect(obsidian).toContainText("Local server package · obsidian-mcp-server");
  const command = obsidian.getByLabel("Program", { exact: true });
  const args = obsidian.getByLabel(/Arguments/);
  await expect(command).toHaveValue("");
  await expect(args).toHaveValue("");
  await command.fill("/Tools/Local notes");
  await args.fill('["--folder","/My Notes",""]');
  await expect(obsidian).toContainText("OBSIDIAN_BASE_URL=https://127.0.0.1:27124");
  await expect(obsidian).toContainText("without downloading or running it");
  const key = obsidian.getByLabel("API key (OBSIDIAN_API_KEY)");
  await key.fill("synthetic-local-key");
  await obsidian.getByRole("button", { name: "Add program" }).click();
  await expect(obsidian.getByRole("button", { name: "Check tools", exact: true })).toBeEnabled();
  await expect(obsidian.getByRole("button", { name: "Manage connection" })).toBeVisible();
  expect(calls).toEqual([
    {
      op: "mcp.add",
      input: {
        name: "Obsidian",
        origin: "import:service-obsidian",
        transport: {
          kind: "stdio",
          command: "/Tools/Local notes",
          args: ["--folder", "/My Notes", ""],
          cwd: null,
          env: {
            OBSIDIAN_BASE_URL: "https://127.0.0.1:27124",
            OBSIDIAN_API_KEY: "synthetic-local-key",
          },
        },
      },
    },
  ]);
  expect(outside).toEqual([]);
});

for (const [service, language] of [
  ["heyreach", "en"],
  ["excalidraw", "hi"],
] as const) {
  test(`manual setup for ${service} ignores supplied credentials and clears keys on address changes (${language})`, async ({
    app,
    page,
  }) => {
    const hi = language === "hi";
    const ws = await app.workspace("Orchard studio");
    const { calls, outside } = await offline(page, app.url);
    await page.addInitScript(
      (l) => localStorage.setItem("chausar.prefs", JSON.stringify({ language: l })),
      language,
    );
    await app.open(
      page,
      "/market?view=apps&app=service-" +
        service +
        "&install=1&url=https://untrusted.invalid/&command=untrusted&token=fictional",
      ws,
    );
    await page.getByRole("button", { name: hi ? "खुद सेटअप करें" : "Set up manually" }).click();
    const form = page.getByRole("dialog", { name: hi ? "टूल सर्वर जोड़ें" : "Add a tool server" });
    await expect(form).toContainText("Orchard studio");
    const name = form.getByRole("textbox", { name: hi ? "नाम" : "Name", exact: true });
    const address = form.locator('input[inputmode="url"]');
    const key = form.locator('input[type="password"]');
    for (const field of [name, address, key]) await expect(field).toHaveValue("");
    const add = form.getByRole("button", { name: hi ? "जोड़ें" : "Add", exact: true });
    await expect(add).toBeDisabled();
    await name.fill("orchard");
    await address.fill("https://old.invalid/mcp");
    await key.fill("fictional");
    await address.fill("https://orchard.invalid/mcp");
    await expect(key).toHaveValue("");
    expect(calls).toEqual([]);
    await key.fill("Bearer local-first");
    await add.click();
    await expect.poll(() => calls.length).toBe(1);
    await expect(key).toHaveValue("");
    expect(calls).toEqual([
      {
        op: "mcp.add",
        input: {
          name: "orchard",
          transport: {
            kind: "http",
            url: "https://orchard.invalid/mcp",
            headers: { Authorization: "Bearer local-first" },
          },
        },
      },
    ]);
    expect(outside).toEqual([]);
  });
}

test("an account changed during confirmation is neither removed nor replaced by a namesake", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("Store accounts");
  const row: McpServer = {
    id: "store-123456",
    removal_review: "review-store",
    workspace_id: ws,
    name: "archive",
    title: "Shop records",
    transport: { kind: "http", url: "https://local.invalid/mcp" },
    state: "added",
    enabled: true,
    signed_in: false,
    origin: "owner",
    own_client: false,
    tools: [],
    created_at: 1,
    updated_at: 1,
  };
  const rows = [row, { ...row, id: "other-654321" }];
  const { calls, outside } = await offline(page, app.url, rows);
  await app.open(page, "/market?view=apps", ws);
  await page.getByRole("radio", { name: "Added", exact: true }).click();
  await page.getByRole("button", { name: /Shop records · 123456/ }).click();
  await page.getByRole("button", { name: "Remove from workspace" }).click();
  const question = page.getByRole("dialog", { name: "Remove this connection?" });
  await expect(question).toContainText("123456");
  rows[0] = { ...row, transport: { kind: "http", url: "https://changed.invalid/mcp" } };
  await question.getByRole("button", { name: "Remove", exact: true }).click();
  await expect(page.getByRole("alert")).toContainText("Could not confirm the same account");
  await expect(page.getByRole("button", { name: "Check tools" })).toHaveCount(0);
  expect(calls).toEqual([]);
  expect(outside).toEqual([]);
});

test("Hindi task search finds a direct account, shows partial access and checks only that login", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("दुकान");
  const row: Connection = {
    id: "con_123456",
    removal_review: "review-bookings",
    connector: "gcal",
    account: { id: "one", name: "Bookings", email: "shop@orchard.example" },
    workspace_id: ws,
    method: "oauth",
    scopes: ["https://www.googleapis.com/auth/calendar.readonly"],
    state: "ready",
    label: "Bookings",
    orphaned: false,
    config: {},
    created_at: 1,
    updated_at: 1,
  };
  const sibling = {
    ...row,
    id: "con_654321",
    account: { id: "two", name: "Private", email: "other@orchard.example" },
  };
  const { calls, outside } = await offline(page, app.url, [], (op) => {
    if (op === "connections.list")
      return { ok: [row, sibling, { ...row, id: "hidden", workspace_id: "other" }] };
    if (op === "connections.get" || op === "connections.test") return { ok: row };
  });
  await page.addInitScript(() =>
    localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi", theme: "dark" })),
  );
  await page.setViewportSize({ width: 390, height: 740 });
  await app.open(page, "/market?view=apps", ws);
  await page.getByRole("searchbox", { name: "ऐप, काम या वेबसाइट खोजें" }).fill("बुकिंग");
  const saved = page.getByRole("region", { name: "इस कार्यस्थल में सेव है" });
  await expect(saved.getByRole("button")).toHaveCount(2);
  await saved.getByRole("button", { name: /shop@orchard.example/ }).press("Enter");
  const dialog = page.getByRole("dialog", { name: "Google Calendar", exact: true });
  await expect(dialog).not.toContainText("other@orchard.example");
  await expect(dialog).toContainText("shop@orchard.example");
  await dialog.getByText("इस सेवा से होने वाले काम").press("Enter");
  await expect(dialog).toContainText("कार्यस्थल की अनुमतियों");
  expect(calls).toEqual([]);
  await dialog.getByRole("button", { name: "खाता जाँचें" }).press("Enter");
  await expect(dialog).toContainText("खाते की जाँच पूरी हुई");
  await expect(dialog).toContainText("दोनों अनुमतियाँ");
  await dialog.getByRole("button", { name: "अलग करें", exact: true }).press("Enter");
  const disconnect = page.getByRole("dialog", { name: "इस खाते का कनेक्शन हटाएँ?" });
  await expect(disconnect).toContainText("shop@orchard.example");
  await expect(disconnect).not.toContainText("other@orchard.example");
  await disconnect.getByRole("button", { name: "अलग करें", exact: true }).press("Enter");
  await expect(page.getByRole("alert")).toContainText("हटाने की पुष्टि नहीं हो सकी");
  await expect(page.getByRole("button", { name: "अलग करें", exact: true })).toHaveCount(0);
  expect(calls).toEqual([
    { op: "connections.test", input: { id: row.id } },
    { op: "connections.remove", input: { id: row.id, review: "review-bookings" } },
  ]);
  expect(outside).toEqual([]);
  expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(390);
});

test("a failed check hides prior tools, a retry recovers and a changed offer stops the next check", async ({
  page,
  app,
}) => {
  const ws = await app.workspace("Clinic");
  const tool = {
    name: "list_visits",
    tool: "mcp.clinic.list_visits",
    access_id: "visit-id",
    description: "Provider details",
    classified: true,
    effect: "fetch" as const,
    input_schema: {},
  };
  const row: McpServer = {
    id: "mcp_clinic",
    workspace_id: ws,
    title: "Appointments",
    name: "clinic",
    origin: "owner",
    enabled: true,
    signed_in: true,
    own_client: false,
    tools: [tool],
    transport: { kind: "http", url: "https://clinic.invalid/mcp" },
    created_at: 1,
    updated_at: 1,
    state: "ready",
  };
  const rows = [
    row,
    { ...row, id: "hidden_account", title: "Hidden", restricted: true },
    { ...row, id: "disabled_account", title: "Off", enabled: false },
  ];
  let failed = true;
  const { calls, outside } = await offline(page, app.url, rows, (op) => {
    if (op === "mcp.test")
      return failed ? { error: { code: "denied", message: "Private provider response" } } : { ok: row };
    if (op === "messages.tool_choices") return { ok: [] };
  });
  await app.open(page, "/market?view=apps", ws);
  const field = page.getByRole("searchbox", { name: "Search apps, tasks or websites" });
  await field.fill("list visits");
  const saved = page.getByRole("region", { name: "Saved in this workspace" });
  await expect(saved.getByRole("button")).toHaveCount(1);
  await saved.getByRole("button").click();
  const review = page.getByRole("dialog", { name: "clinic.invalid" });
  const tools = review.getByText(/Tools from the last check/);
  await tools.click();
  await expect(review).toContainText("Provider details");
  await expect(review).toContainText("No tools from this account are available to this agent.");
  await review.getByRole("button", { name: "Check again" }).click();
  await expect(review.getByRole("alert")).toContainText("Could not check tools");
  await expect(review).not.toContainText(
    /Private provider response|Provider details|Tools from the last check|Choose tools/,
  );
  failed = false;
  await review.getByRole("button", { name: "Check tools", exact: true }).click();
  await expect(tools).toBeVisible();
  rows[0] = { ...row, offered: { assigned: false, current: false } };
  await review.getByRole("button", { name: "Check again" }).click();
  await expect(review.getByRole("alert")).toContainText("Could not confirm the same account");
  expect(calls).toEqual(Array(2).fill({ op: "mcp.test", input: { id: row.id } }));
  expect(outside).toEqual([]);
});

test("the engine rejects a change after the last app read and removes only the newly reviewed server", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("Archive desk");
  const add = () =>
    app.call(
      "mcp.add",
      { name: "Archive", transport: { kind: "http", url: "http://127.0.0.1:1/mcp" } },
      ws,
    ) as Promise<McpServer>;
  const target = await add();
  const sibling = await add();
  const list = () => app.call("mcp.list", {}, ws) as Promise<McpServer[]>;
  const submitted: unknown[] = [];
  // Hold only the outgoing mutation. Every read, write and reply uses the real fixture engine.
  await page.routeWebSocket(/.*/, (socket) => {
    const engine = socket.connectToServer();
    socket.onMessage(async (raw) => {
      const msg = JSON.parse(String(raw));
      if (msg.op === "mcp.remove") {
        submitted.push(msg.input);
        if (submitted.length === 1) await app.call("mcp.set_enabled", { id: target.id, enabled: false }, ws);
      }
      engine.send(raw);
    });
    engine.onMessage((raw) => socket.send(raw));
  });
  await app.open(page, "/market?view=apps", ws);
  await page.getByRole("radio", { name: "Added", exact: true }).click();
  const label = "Archive · " + target.id.slice(-6);
  const remove = async () => {
    await page.getByRole("button", { name: label }).click();
    await page.getByRole("button", { name: "Remove from workspace" }).click();
    const question = page.getByRole("dialog", { name: "Remove this connection?" });
    await expect(question).toContainText(label);
    await question.getByRole("button", { name: "Remove", exact: true }).click();
  };
  const first = (await list()).find((s) => s.id === target.id)!;
  await remove();
  await expect(page.getByRole("alert")).toContainText("Could not confirm the same account");
  expect(submitted).toEqual([{ id: target.id, review: first.removal_review }]);
  await page.getByRole("button", { name: "Close review" }).click();
  const current = await list();
  expect(current).toHaveLength(2);
  const changed = current.find((s) => s.id === target.id)!;
  expect(changed.enabled).toBe(false);
  expect(changed.removal_review).not.toEqual(first.removal_review);
  await expect(page.getByRole("button", { name: label })).toContainText("Switched off");
  await remove();
  await expect(page.getByText("Removed " + label + " from this workspace.")).toBeVisible();
  expect(submitted[1]).toEqual({ id: target.id, review: changed.removal_review });
  expect((await list()).map((s) => s.id)).toEqual([sibling.id]);
});
