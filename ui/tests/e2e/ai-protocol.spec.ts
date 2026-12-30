import { createServer } from "node:http";
import type { Provider, ServerProtocol } from "../../src/contracts";
import { expect, test } from "./fixtures";
import { closeLocal, listenLocal } from "./loopback";

test.use({ trace: "off", screenshot: "off", video: "off" });

const initialKey = "synthetic-protocol-first";
const newKey = "synthetic-protocol-replacement";
const abandonedKey = "synthetic-protocol-abandoned";
const root = "/gateway/team/v42";
const model = "studio/protocol-test";
const answer = "The studio server answered.";

const formats = {
  chat_completions: { label: "OpenAI Chat Completions", path: "/chat/completions" },
  responses: { label: "OpenAI Responses", path: "/responses" },
  messages: { label: "Anthropic Messages", path: "/messages" },
} satisfies Record<ServerProtocol, { label: string; path: string }>;

const data = (...events: object[]) => events.map((event) => `data: ${JSON.stringify(event)}\n\n`).join("");
const replies: Record<ServerProtocol, string> = {
  chat_completions:
    data({ model, choices: [{ index: 0, delta: { content: answer }, finish_reason: "stop" }] }) +
    "data: [DONE]\n\n",
  responses: data(
    { type: "response.output_text.delta", output_index: 0, delta: answer },
    { type: "response.completed", response: { model, status: "completed" } },
  ),
  messages: data(
    { type: "message_start", message: { model, usage: { input_tokens: 1 } } },
    { type: "content_block_start", index: 0, content_block: { type: "text", text: "" } },
    { type: "content_block_delta", index: 0, delta: { type: "text_delta", text: answer } },
    { type: "content_block_stop", index: 0 },
    { type: "message_delta", delta: { stop_reason: "end_turn" }, usage: { output_tokens: 1 } },
    { type: "message_stop" },
  ),
};

async function gateway(protocol: ServerProtocol) {
  const calls: { route: string; credential: string }[] = [];
  const server = createServer(async (request, out) => {
    const { authorization, "x-api-key": apiKey, "anthropic-version": version } = request.headers;
    const accepts = (key: string) =>
      protocol === "messages"
        ? apiKey === key && authorization === undefined && !!version
        : authorization === `Bearer ${key}` && apiKey === undefined && version === undefined;
    const credential = accepts(initialKey) ? "first" : accepts(newKey) ? "replacement" : "unexpected";
    calls.push({ route: `${request.method} ${request.url}`, credential });
    if (credential === "unexpected") {
      out.writeHead(401).end();
      return;
    }
    if (request.method === "GET" && request.url === root + "/models") {
      out
        .writeHead(200, { "content-type": "application/json" })
        .end(JSON.stringify({ data: [{ id: model }] }));
      return;
    }
    if (request.method !== "POST" || request.url !== root + formats[protocol].path) {
      out
        .writeHead(404, { "content-type": "application/json" })
        .end(JSON.stringify({ error: { message: `Unknown route for ${initialKey}` } }));
      return;
    }
    let raw = "";
    for await (const part of request) raw += part;
    const body = JSON.parse(raw);
    if (
      body.model !== model ||
      !body.stream ||
      !Array.isArray(body[protocol === "responses" ? "input" : "messages"])
    ) {
      out.writeHead(400).end();
      return;
    }
    out.writeHead(200, { "content-type": "text/event-stream" }).end(replies[protocol]);
  });
  const port = await listenLocal(server, 0);
  return { address: `http://127.0.0.1:${port}${root}`, calls, close: () => closeLocal(server) };
}

for (const protocol of ["chat_completions", "responses", "messages"] as const) {
  const { label, path } = formats[protocol];
  test(`${label} discovers and tests with the saved protocol`, async ({ app, page }) => {
    const server = await gateway(protocol);
    const name = `Studio ${label}`;
    try {
      const ws = await app.workspace(name);
      await app.open(page, "/settings/ai", ws);
      await page.getByRole("button", { name: "Add your own", exact: true }).click();
      const add = page.getByRole("dialog", { name: "Add your own AI" });
      await add.getByLabel("Name", { exact: true }).fill(name);
      await add.getByLabel("Address").fill(server.address);
      const select = add.getByRole("combobox", { name: "Server protocol" });
      const key = add.getByLabel("Key");
      await expect(select).toContainText("OpenAI Chat Completions");
      if (protocol !== "chat_completions") {
        await key.fill(abandonedKey);
        await select.press("Space");
        await page.getByRole("option", { name: label, exact: true }).click();
        await expect(key).toHaveValue("");
      }
      await expect(add).toContainText(path);
      expect(server.calls).toEqual([]);
      await key.fill(initialKey);
      await expect(key).toHaveAttribute("type", "password");
      await add.getByRole("button", { name: "Add and test" }).click();
      await expect(add).toBeHidden();

      const list = async () => (await app.call("providers.list", {}, ws)) as Provider[];
      const saved = (await list()).find((p) => p.name === name);
      expect(saved?.connected).toBe(true);
      expect(saved?.models.map((m) => m.id)).toEqual([model]);
      expect(saved?.protocol ?? "chat_completions").toBe(protocol);
      expect(server.calls).toContainEqual({ route: `GET ${root}/models`, credential: "first" });

      await page.reload();
      const more = page.getByRole("button", { name: `More for ${name}`, exact: true });
      const row = page
        .getByRole("region", { name: "Saved connections", exact: true })
        .getByRole("listitem")
        .filter({ has: more });
      await expect(row.getByText(`Server protocol · ${label}`, { exact: true })).toBeVisible();
      await row.getByRole("button", { name: /^Test it/ }).click();
      await expect(row.getByText("Ready", { exact: true }).filter({ visible: true })).toBeVisible();
      const testRoute = `POST ${root}${path}`;
      expect(server.calls.filter((call) => call.route.startsWith("POST"))).toEqual([
        { route: testRoute, credential: "first" },
      ]);

      if (protocol === "messages") {
        await more.click();
        await page.getByRole("menuitem", { name: "Edit server", exact: true }).click();
        const reconnect = page.getByRole("dialog", { name: `Connect ${name}` });
        await expect(reconnect).toContainText(`Server protocol · ${label}`);
        await expect(reconnect).toContainText("Add another connection to use a different protocol.");
        await expect(reconnect).toContainText("x-api-key");
        await expect(reconnect.getByRole("combobox", { name: "Server protocol" })).toHaveCount(0);
        const replacement = reconnect.getByLabel("Key");
        await expect(replacement).toHaveValue("");
        await replacement.fill(abandonedKey);
        const address = reconnect.getByLabel("Address");
        await address.fill(server.address + "/unused");
        await expect(replacement).toHaveValue("");
        await address.fill(server.address);
        await reconnect.getByLabel("Model ID").fill(model);
        await replacement.fill(newKey);
        await reconnect.getByRole("button", { name: "Connect", exact: true }).click();
        await expect(reconnect).toBeHidden();
        expect(server.calls).toContainEqual({ route: testRoute, credential: "replacement" });
        expect((await list()).find((p) => p.id === saved?.id)?.protocol).toBe(protocol);
      }

      expect(
        server.calls.every((call) => call.route === `GET ${root}/models` || call.route === testRoute),
      ).toBe(true);
      expect(server.calls.every((call) => call.credential !== "unexpected")).toBe(true);
      await expect(page.locator("main")).not.toContainText(/synthetic-protocol-/);
      expect(JSON.stringify(await list())).not.toContain("synthetic-protocol-");
    } finally {
      await server.close();
    }
  });
}

test("a rejected Responses request stays on that protocol and keeps the key private in Hindi", async ({
  app,
  page,
}) => {
  const server = await gateway("chat_completions");
  const name = "स्टूडियो गेटवे";
  try {
    await page.addInitScript(() => localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi" })));
    await page.setViewportSize({ width: 390, height: 780 });
    const ws = await app.workspace("स्टूडियो");
    await app.open(page, "/settings/ai", ws);
    await page.getByRole("button", { name: "अपना जोड़ें", exact: true }).click();
    const add = page.getByRole("dialog", { name: "अपना AI जोड़ें" });
    await add.getByLabel("नाम", { exact: true }).fill(name);
    const address = add.getByLabel("पता", { exact: true });
    await address.fill(server.address);
    const select = add.getByRole("combobox", { name: "सर्वर प्रोटोकॉल" });
    await select.click();
    await page.getByRole("option", { name: "OpenAI रिस्पॉन्सेज़", exact: true }).click();
    await expect(select).toContainText("OpenAI रिस्पॉन्सेज़");
    await add.getByLabel("मॉडल आईडी").fill(model);
    const key = add.getByLabel("कुंजी");
    await key.fill(initialKey);
    await add.getByRole("button", { name: "जोड़ें और परखें" }).click();
    await expect(address).toHaveAttribute("aria-invalid", "true");
    await expect(key).toHaveValue("");
    await expect(select).toContainText("OpenAI रिस्पॉन्सेज़");
    await expect(add).not.toContainText(initialKey);
    expect(server.calls).toEqual([{ route: `POST ${root}/responses`, credential: "first" }]);
    const providers = (await app.call("providers.list", {}, ws)) as Provider[];
    expect(providers.some((p) => p.name === name)).toBe(false);
  } finally {
    await server.close();
  }
});
