import { createServer } from "node:http";
import { once } from "node:events";
import type { AddressInfo } from "node:net";
import { test, expect } from "./fixtures";

test("first setup checks the selected server model before trusting it with a new chat", async ({
  fresh,
  page,
}, info) => {
  const prompts: string[] = [];
  let price = 1;
  let available = false;
  const server = createServer(async (req, res) => {
    if (req.method === "GET" && req.url === "/api/v0/models") {
      res.writeHead(200, { "content-type": "application/json" }).end(
        JSON.stringify({
          data: available
            ? [
                { id: "small", type: "llm", state: "loaded", max_context_length: 8192 },
                { id: "research:cloud", type: "llm", pricing: { input: price } },
                { id: "studio-vision", type: "vlm", capabilities: ["tool_use"], max_context_length: 32768 },
              ]
            : [],
        }),
      );
      return;
    }
    if (req.method !== "POST" || req.url !== "/v1/chat/completions") {
      res.writeHead(404).end();
      return;
    }
    let body = "";
    for await (const chunk of req) body += chunk;
    const { model } = JSON.parse(body);
    prompts.push(model);
    const reply = {
      model,
      choices: [
        { index: 0, delta: { role: "assistant", content: "Studio is ready" }, finish_reason: "stop" },
      ],
    };
    res
      .writeHead(200, { "content-type": "text/event-stream" })
      .end("data: " + JSON.stringify(reply) + "\n\ndata: [DONE]\n\n");
  });
  server.listen(0, "127.0.0.1");
  await once(server, "listening");
  const address = "http://127.0.0.1:" + (server.address() as AddressInfo).port;
  try {
    const ws = await fresh.workspace("Model checks");
    await fresh.call("providers.connect", { id: "lmstudio", base_url: address }, ws);
    available = true;
    await fresh.call("providers.detect", { id: "lmstudio" }, ws);
    // Keep the setup's background discovery on the loopback fixture only.
    await page.routeWebSocket(/.*/, (socket) => {
      const host = socket.connectToServer();
      socket.onMessage((msg) => {
        const m = JSON.parse(String(msg));
        if (m.op === "providers.detect")
          return host.send(JSON.stringify({ ...m, input: { id: "lmstudio" } }));
        host.send(msg);
      });
      host.onMessage((msg) => socket.send(msg));
    });
    await fresh.open(page, "/", ws);
    await page.getByRole("button", { name: /Choose a model.*LM Studio/ }).click();
    const dialog = page.getByRole("dialog", { name: "Choose a model from LM Studio" });
    const confirm = dialog.getByRole("button", { name: "Test and use by default" });
    await expect(confirm).toBeDisabled();
    await expect(dialog.getByText(address)).toBeVisible();
    await expect(dialog.getByText(/Cloud model.*Server lists a price/)).toBeVisible();
    await dialog.getByRole("radio", { name: /research:cloud/ }).check();
    price = 2;
    await confirm.click();
    await expect(dialog.getByText(/server or usual AI changed/)).toBeVisible();
    expect(prompts).toEqual([]);
    await dialog.getByRole("button", { name: "Refresh list" }).click();
    await expect(confirm).toBeDisabled();
    await dialog.getByRole("searchbox").fill("VISION");
    await expect(dialog.getByRole("radio")).toHaveCount(1);
    await dialog.getByRole("searchbox").clear();
    await dialog.getByRole("radio", { name: /studio-vision.*Reads images.*Uses tools/ }).check();
    await page.screenshot({ path: info.outputPath("models.png"), animations: "disabled" });
    await page.setViewportSize({ width: 390, height: 780 });
    await expect(confirm).toBeVisible();
    expect(await dialog.evaluate((el) => el.scrollWidth <= el.clientWidth)).toBe(true);
    await page.screenshot({ path: info.outputPath("models-small.png"), animations: "disabled" });
    expect(prompts).toEqual([]);
    await confirm.click();
    await expect(dialog).toBeHidden();
    expect(prompts).toEqual(["studio-vision"]);
    await expect
      .poll(() => fresh.call("providers.choices", {}, ws))
      .toMatchObject({ default: { model: "studio-vision", provider_id: "lmstudio" } });
    await page.goto(fresh.url + "/chat/new");
    const box = page.getByRole("textbox", { name: /Message Chausar/ });
    await box.fill("Which studio is ready?");
    await page.getByRole("button", { name: "Send", exact: true }).click();
    await expect(page.getByRole("article", { name: "Chausar said" })).toContainText("Studio is ready");
    expect(prompts).toEqual(["studio-vision", "studio-vision"]);
  } finally {
    server.close();
    server.closeAllConnections();
  }
});
