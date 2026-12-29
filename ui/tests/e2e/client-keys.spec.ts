import type { Page } from "@playwright/test";
import type { Agent, Ops, Pairing, Role } from "../../src/contracts";
import { expect, KEYS, test, type Stage } from "./fixtures";

// A failing run must never capture the one-time dialog or authorization frames.
test.use({ trace: "off", screenshot: "off", video: "off" });

const path = "/settings/client-keys";
const section = "MCP and model API keys";
const memberName = "Fictional client member device";
const foreignMember = "Other workshop member device";

async function desktop(app: Stage, page: Page, workspace: string, target = path) {
  await page.addInitScript(
    ({ url, token }) => Object.assign(window, { __CHAUSAR__: { url, token, platform: "desktop" } }),
    { url: app.url, token: app.token },
  );
  await app.open(page, target, workspace);
}

async function pair(app: Stage, workspace: string, name: string, role: Role) {
  const { code } = (await app.call(
    "devices.pair_start",
    { name, role, workspaces: [workspace] },
    workspace,
  )) as Pairing;
  const response = await fetch(app.url + "/api/pair", {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ code }),
  });
  expect(response.ok).toBe(true);
  const { ok } = (await response.json()) as { ok: { token: string; device_id: string } };
  return ok;
}

async function seed(app: Stage) {
  await app.call("providers.connect", { id: "openai", key: KEYS.good, base_url: app.ai.url });
  const here = await app.workspace("Fictional print workshop");
  const elsewhere = await app.workspace("Fictional editing workshop");
  const agent = (name: string, ws: string) => app.call("agents.create", { name }, ws) as Promise<Agent>;
  const allowed = await agent("Print reviewer", here);
  const viewOnly = await agent("Print archivist", here);
  const other = await agent("Editing reviewer", elsewhere);
  const reader = await pair(app, here, memberName, "member");
  await pair(app, elsewhere, foreignMember, "member");
  await app.call(
    "devices.set_agents",
    {
      id: reader.device_id,
      workspace_id: here,
      agents: { [allowed.id]: "chat", [viewOnly.id]: "view" },
    },
    here,
  );
  return { here, elsewhere, allowed, viewOnly, other, reader };
}

async function issue(page: Page, labels: { create: string; created: string; name: string; prefix: string }) {
  await page.getByRole("button", { name: labels.create, exact: true }).click();
  const form = page.getByRole("dialog", { name: labels.create });
  const submit = form.getByRole("button", { name: "Create key", exact: true });
  await expect(submit).toBeDisabled();
  await form.getByRole("textbox", { name: "Key name" }).fill(labels.name);
  await form.getByRole("combobox", { name: "Member device" }).click();
  await expect(page.getByRole("option", { name: foreignMember })).toHaveCount(0);
  await page.getByRole("option", { name: memberName, exact: true }).click();
  await expect(form.getByRole("checkbox", { name: "Print archivist" })).toHaveCount(0);
  await expect(form.getByRole("checkbox", { name: "Editing reviewer" })).toHaveCount(0);
  await expect(submit).toBeDisabled();
  await form.getByRole("checkbox", { name: "Print reviewer" }).check();
  await submit.click();

  const reveal = page.getByRole("dialog", { name: labels.created });
  await expect(reveal.getByText(/only time it is shown/)).toBeVisible();
  const field = reveal.getByRole("textbox", { name: "Client key", exact: true });
  const { secret, persisted } = await field.evaluate((element: HTMLInputElement) => ({
    secret: element.value,
    persisted: [location.href, JSON.stringify(localStorage), JSON.stringify(sessionStorage)].some((data) =>
      data.includes(element.value),
    ),
  }));
  expect(secret.startsWith(labels.prefix)).toBe(true);
  expect(persisted).toBe(false);
  await reveal.getByRole("button", { name: "Copy client key" }).click();
  await expect(reveal.getByRole("button", { name: "Copied" })).toBeVisible();
  await reveal.getByRole("button", { name: "Done" }).click();
  await expect(field).toHaveCount(0);
  return secret;
}

const mcp = (app: Stage, key: string) =>
  fetch(app.url + "/mcp/client", {
    method: "POST",
    headers: { authorization: "Bearer " + key, "content-type": "application/json" },
    body: JSON.stringify({
      jsonrpc: "2.0",
      id: 1,
      method: "tools/call",
      params: { name: "list_agents", arguments: {} },
    }),
  });

const models = (app: Stage, key: string) =>
  fetch(app.url + "/v1/models", {
    headers: { authorization: "Bearer " + key },
  });

test("desktop issues and revokes separately scoped keys without showing a secret again", async ({
  clientApiApp: app,
  page,
  browser,
}) => {
  test.setTimeout(60_000);
  const { here, elsewhere, allowed, reader } = await seed(app);
  // Use only an in-page clipboard substitute. Compare the copied value to the visible field.
  await page.addInitScript(() =>
    Object.defineProperty(navigator, "clipboard", {
      value: {
        async writeText(value: string) {
          const field = document.querySelector<HTMLInputElement>('[role="dialog"] input[readonly]');
          if (field?.value !== value) throw new Error("The clipboard did not receive the visible key.");
        },
      },
    }),
  );
  await desktop(app, page, here, "/settings");
  await page.getByRole("button", { name: "Advanced", exact: true }).click();
  await page.getByRole("link", { name: section, exact: true }).click();
  const limit = page.getByRole("combobox", { name: "Requests an hour per agent" });
  await expect(limit).toHaveText("30");
  await limit.click();
  await page.getByRole("option", { name: "60", exact: true }).click();
  await page.getByRole("button", { name: "Save hourly limit" }).click();
  await expect
    .poll(
      async () =>
        (
          (await app.call(
            "devices.client_key_settings",
            {},
            here,
          )) as Ops["devices.client_key_settings"]["output"]
        ).requests_per_hour,
    )
    .toBe(60);
  await page.reload();
  await expect(limit).toHaveText("60");
  const mcpRegion = page.getByRole("region", { name: "MCP client keys", exact: true });
  const modelRegion = page.getByRole("region", { name: "Model API keys", exact: true });
  await expect(mcpRegion.getByText("Endpoint on for this computer")).toBeVisible();
  await expect(modelRegion.getByText("Endpoint on for this computer")).toBeVisible();
  await expect(mcpRegion.getByText(app.url + "/mcp/client", { exact: true })).toBeVisible();
  await expect(modelRegion.getByText(app.url + "/v1", { exact: true })).toBeVisible();

  const mcpName = "Fictional MCP inspector";
  const modelName = "Fictional model client";
  const mcpKey = await issue(page, {
    create: "Create MCP key",
    created: "MCP client key created",
    name: mcpName,
    prefix: "cmcp_",
  });
  const modelKey = await issue(page, {
    create: "Create model API key",
    created: "Model API key created",
    name: modelName,
    prefix: "cmk_",
  });
  const listed = (await app.call(
    "devices.client_key_settings",
    {},
    here,
  )) as Ops["devices.client_key_settings"]["output"];
  const metadata = JSON.stringify(listed);
  expect([mcpKey, modelKey].some((value) => metadata.includes(value))).toBe(false);
  const [mcpEntry] = listed.mcp.keys;
  expect(mcpEntry).toMatchObject({
    name: mcpName,
    device_id: reader.device_id,
    workspace_id: here,
    bot_ids: [allowed.id],
  });
  expect(listed.model.keys).toEqual([expect.objectContaining({ name: modelName, bot_ids: [allowed.id] })]);
  expect(
    [...listed.mcp.keys, ...listed.model.keys].every(
      (key) => !("key" in key || "token_hash" in key || "reader_grant" in key),
    ),
  ).toBe(true);
  const mcpReply = await mcp(app, mcpKey);
  expect(mcpReply.status).toBe(200);
  expect((await mcpReply.json()).result.structuredContent.agents).toEqual([
    { id: allowed.id, name: allowed.name },
  ]);
  const modelReply = await models(app, modelKey);
  expect(modelReply.status).toBe(200);
  expect((await modelReply.json()).data.map(({ id }: { id: string }) => id)).toEqual([allowed.id]);
  expect((await mcp(app, modelKey)).status).toBe(401);
  expect((await models(app, mcpKey)).status).toBe(401);

  // The workspace is enforced on the read and on scoped revocation, even with a known ID.
  await expect(
    app.call("devices.mcp_key_revoke", { id: mcpEntry!.id, workspace_id: elsewhere }, here),
  ).rejects.toThrow(/not in this workspace/);
  await app.call("devices.mcp_key_revoke", { id: mcpEntry!.id, workspace_id: elsewhere }, elsewhere);
  expect((await mcp(app, mcpKey)).status).toBe(200);
  const other = await browser.newPage();
  try {
    await desktop(app, other, elsewhere);
    const otherMcp = other.getByRole("region", { name: "MCP client keys" });
    await expect(otherMcp.getByText("No keys in this workspace.")).toBeVisible();
    await expect(other.getByText(mcpName, { exact: true })).toHaveCount(0);
  } finally {
    await other.close();
  }

  await page.reload();
  for (const [region, name] of [
    [mcpRegion, mcpName],
    [modelRegion, modelName],
  ] as const) {
    const row = region.getByRole("listitem").filter({ hasText: name });
    await expect(row).toContainText(memberName);
    await expect(row).toContainText(allowed.name);
    await expect(row).toContainText("Key issued");
  }
  await expect(page.getByRole("textbox", { name: "Client key", exact: true })).toHaveCount(0);
  await mcpRegion.getByRole("button", { name: "Revoke key" }).click();
  await page
    .getByRole("dialog", { name: `Revoke ${mcpName}?` })
    .getByRole("button", { name: "Revoke key" })
    .click();
  await expect(mcpRegion.getByText("Key revoked", { exact: false })).toBeVisible();
  expect((await mcp(app, mcpKey)).status).toBe(401);
  expect((await models(app, modelKey)).status).toBe(200);

  await modelRegion.getByRole("button", { name: "Revoke key" }).click();
  await page
    .getByRole("dialog", { name: `Revoke ${modelName}?` })
    .getByRole("button", { name: "Revoke key" })
    .click();
  await expect(modelRegion.getByText("Key revoked", { exact: false })).toBeVisible();
  expect((await models(app, modelKey)).status).toBe(401);
  const member = await fetch(app.url + "/api/op/people.me", {
    method: "POST",
    headers: {
      authorization: "Bearer " + reader.token,
      "x-chausar-workspace": here,
      "content-type": "application/json",
    },
    body: "{}",
  });
  expect(member.status).toBe(200);
});

test("desktop explains disabled endpoints in Hindi and only the host owner can manage keys", async ({
  fresh,
  page,
  browser,
}) => {
  test.setTimeout(60_000);
  const { here, reader } = await seed(fresh);
  const ownerDevice = await pair(fresh, here, "Fictional paired owner device", "owner");
  await page.addInitScript(() => localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi" })));
  await desktop(fresh, page, here, "/settings");
  await page.getByRole("button", { name: "उन्नत", exact: true }).click();
  await page.getByRole("link", { name: "MCP और मॉडल API की कुंजियाँ", exact: true }).click();
  await expect(page.getByRole("combobox", { name: "हर एजेंट के लिए प्रति घंटे अनुरोध" })).toHaveText("30");
  const mcpRegion = page.getByRole("region", { name: "MCP क्लाइंट की कुंजियाँ", exact: true });
  const modelRegion = page.getByRole("region", { name: "मॉडल API की कुंजियाँ", exact: true });
  await expect(mcpRegion.getByText("कनेक्शन बंद है", { exact: true })).toBeVisible();
  await expect(modelRegion.getByText("कनेक्शन बंद है", { exact: true })).toBeVisible();
  await expect(mcpRegion.getByText(/CHAUSAR_MCP_CLIENT=true/)).toBeVisible();
  await expect(modelRegion.getByText(/CHAUSAR_OPENAI_COMPAT=true/)).toBeVisible();
  await modelRegion.getByRole("button", { name: "मॉडल API कुंजी बनाएँ" }).click();
  const form = page.getByRole("dialog", { name: "मॉडल API कुंजी बनाएँ" });
  await form.getByRole("textbox", { name: "कुंजी का नाम" }).fill("नमूना मॉडल क्लाइंट");
  await form.getByRole("combobox", { name: "सदस्य का डिवाइस" }).click();
  await page.getByRole("option", { name: memberName, exact: true }).click();
  await form.getByRole("checkbox", { name: "Print reviewer" }).check();
  await form.getByRole("button", { name: "कुंजी बनाएँ", exact: true }).click();
  const created = page.getByRole("dialog", { name: "मॉडल API कुंजी बन गई" });
  await expect(created.getByText(/सिर्फ़ एक बार दिखाई जाती है/)).toBeVisible();
  await created.getByRole("button", { name: "हो गया" }).click();
  await expect(modelRegion.getByText("नमूना मॉडल क्लाइंट", { exact: true })).toBeVisible();

  for (const token of [reader.token, ownerDevice.token, fresh.token]) {
    const other = await browser.newPage();
    try {
      await other.goto(fresh.url + path + "#token=" + token);
      const search = other.getByRole("searchbox", { name: "Search settings" });
      await expect(other.getByRole("link", { name: "Workspace", exact: true })).toBeVisible();
      await search.fill(section);
      await expect(other.getByText("No matching settings")).toBeVisible();
      await expect(other.getByRole("link", { name: section, exact: true })).toHaveCount(0);
      await expect(other.getByRole("region", { name: "MCP client keys" })).toHaveCount(0);
    } finally {
      await other.close();
    }
    const reply = await fetch(fresh.url + "/api/op/devices.client_key_settings", {
      method: "POST",
      headers: {
        authorization: "Bearer " + token,
        "x-chausar-workspace": here,
        "content-type": "application/json",
        // A request from this test machine cannot stand in for a genuine remote peer.
        ...(token === fresh.token ? { "x-forwarded-for": "192.0.2.11" } : {}),
      },
      body: "{}",
    });
    expect(reply.status).toBe(403);
  }
});

test("desktop reviews and clears a callback address while the MCP endpoint is off", async ({
  fresh,
  page,
}) => {
  const { here, allowed, reader } = await seed(fresh);
  const name = "Fictional callback client";
  const input = { name, device_id: reader.device_id, workspace_id: here, bot_ids: [allowed.id] };
  await fresh.call("devices.mcp_key_issue", input, here);
  await fresh.call("devices.model_key_issue", { ...input, name: "Fictional model client" }, here);
  const readKeys = async () =>
    (await fresh.call(
      "devices.client_key_settings",
      {},
      here,
    )) as Ops["devices.client_key_settings"]["output"];
  await desktop(fresh, page, here);
  const mcp = page.getByRole("region", { name: "MCP client keys", exact: true });
  const model = page.getByRole("region", { name: "Model API keys", exact: true });
  const row = mcp.getByRole("listitem").filter({ hasText: name });
  await expect(mcp.getByText("Endpoint off", { exact: true })).toBeVisible();
  await expect(model.getByText("Fictional model client", { exact: true })).toBeVisible();
  await expect(model.getByRole("button", { name: "Set up callbacks" })).toHaveCount(0);
  await expect(row.getByText("Task callbacks off", { exact: true })).toBeVisible();

  await row.getByRole("button", { name: "Set up callbacks" }).click();
  const dialog = page.getByRole("dialog", { name: `Task callbacks for ${name}` });
  const address = dialog.getByRole("textbox", { name: "Callback address", exact: true });
  const review = dialog.getByRole("button", { name: "Review callback address" });
  const confirm = dialog.getByRole("button", { name: "Enable callbacks" });
  await expect(dialog.getByText(/opts in for each task.*callback_url/)).toBeVisible();
  await expect(dialog.getByText(/recent output, questions, answer options and errors/)).toBeVisible();
  await expect(review).toBeDisabled();
  await address.fill("http://receiver.example.test/updates");
  await expect(review).toBeDisabled();

  // This is rejected in the engine's address parser, before any lookup or task delivery.
  await address.fill("https://127.0.0.1/updates");
  await review.click();
  await confirm.click();
  await expect(dialog.getByRole("alert")).toContainText("Use a public HTTPS address on port 443");
  await expect((await readKeys()).mcp.keys).toEqual([expect.objectContaining({ callback_enabled: false })]);

  await dialog.getByRole("button", { name: "Edit callback address" }).click();
  const receiver = "https://receiver.example.test/updates";
  await address.fill("https://RECEIVER.example.test:443/updates");
  await expect(confirm).toHaveCount(0);
  await review.click();
  await expect(dialog.getByText(receiver, { exact: true })).toBeFocused();
  await expect((await readKeys()).mcp.keys).toEqual([expect.objectContaining({ callback_enabled: false })]);

  // Enrollment only stores the reviewed address. The endpoint is off and no task is started.
  await confirm.click();
  await expect(dialog).toHaveCount(0);
  await expect(row.getByText("Task callbacks on", { exact: true })).toBeVisible();
  await page.reload();
  await expect(row.getByText("Task callbacks on", { exact: true })).toBeVisible();
  await expect(page.getByText(receiver, { exact: true })).toHaveCount(0);

  await row.getByRole("button", { name: "Turn off callbacks" }).click();
  const turnOff = page.getByRole("dialog", { name: `Turn off callbacks for ${name}?` });
  await expect(turnOff.getByText(/client key can still run tasks/)).toBeVisible();
  await expect((await readKeys()).mcp.keys).toEqual([expect.objectContaining({ callback_enabled: true })]);
  await turnOff.getByRole("button", { name: "Turn off callbacks" }).click();
  await expect(row.getByText("Task callbacks off", { exact: true })).toBeVisible();
  await expect((await readKeys()).mcp.keys).toEqual([expect.objectContaining({ callback_enabled: false })]);
});
