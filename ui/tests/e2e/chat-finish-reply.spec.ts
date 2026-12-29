import { createServer } from "node:http";
import type { Conversation, Message, Provider, Run, RunCall } from "../../src/contracts";
import { expect, KEYS, test } from "./fixtures";
import { closeLocal, listenLocal } from "./loopback";
import { caller } from "./seed";

const question = "Prepare Meera’s invitation quote for ₹11,400 before delivery. Save the price once.";
const draft = "कल की डिलीवरी अलग रखें";
const answer = "Meera’s quote is ₹11,400 before delivery.";
const path = "invitation-price.txt";
const price = "Meera · ₹11,400";

type Request = {
  model: string;
  messages: { role: string; content?: unknown }[];
  tools?: { function: { name: string } }[];
};

for (const scenario of [
  "out of credit",
  "daily limit",
  "disconnected choice",
  "queued message",
  "queued during daily limit",
  "uncertain action",
]) {
  test(`reviewing a quote after an AI limit · ${scenario}`, async ({ app, page }) => {
    const credit = scenario === "out of credit" || scenario === "queued message";
    const write = credit || scenario === "uncertain action";
    const limit = credit ? "insufficient_quota" : "quota_exceeded";
    const requests: Request[] = [];
    const service = createServer(async (req, res) => {
      if (req.url?.endsWith("/models"))
        return res
          .writeHead(200, { "content-type": "application/json" })
          .end(JSON.stringify({ data: [{ id: "print-desk" }] }));
      if (!req.url?.endsWith("/chat/completions")) return res.writeHead(404).end();
      let raw = "";
      for await (const chunk of req) raw += String(chunk);
      const body = JSON.parse(raw) as Request;
      let delta: object = { content: "Connected." };
      if (JSON.stringify(body.messages).includes(question)) {
        requests.push(body);
        if (!write || body.messages.some((m) => m.role === "tool")) {
          return res.writeHead(429, { "content-type": "application/json", "retry-after": "3600" }).end(
            JSON.stringify({
              error: { code: limit, message: credit ? "Insufficient credits" : "Rate limit per day" },
            }),
          );
        }
        const router = body.tools?.find((t) => t.function.name.endsWith("tools__call"));
        const input = { path, text: price };
        delta = {
          tool_calls: [
            {
              index: 0,
              id: "quote-price",
              type: "function",
              function: {
                name: router?.function.name ?? "files__write",
                arguments: JSON.stringify(router ? { name: "files.write", input } : input),
              },
            },
          ],
        };
      }
      const frame = {
        model: body.model,
        choices: [{ index: 0, delta, finish_reason: "tool_calls" in delta ? "tool_calls" : "stop" }],
      };
      res
        .writeHead(200, { "content-type": "text/event-stream" })
        .end(`data: ${JSON.stringify(frame)}\n\ndata: [DONE]\n\n`);
    });
    const port = await listenLocal(service, 0);
    try {
      const ws = await app.workspace("Rang prints");
      const first = (await app.call(
        "providers.add",
        {
          name: "Print desk",
          base_url: `http://127.0.0.1:${port}/v1`,
          key: KEYS.good,
          manual_model: "print-desk",
        },
        ws,
      )) as Provider;
      await app.call("providers.allow_work", { id: first.id, allowed: true }, ws);
      const chat = (await app.call(
        "conversations.create",
        { title: "Invitation quote" },
        ws,
      )) as Conversation;
      const original = { provider_id: first.id, model: "print-desk" };
      await app.call("conversations.choose_ai", { id: chat.id, choice: original }, ws);
      const target = ((await app.call("providers.list", {}, ws)) as Provider[]).find(
        (p) => p.id === "openai",
      )!;
      const choice = { provider_id: target.id, model: target.models[0]!.id };
      app.ai.asked = [];
      app.ai.turns.push({ when: question, steps: [() => ({ text: answer })] });
      const hindi = scenario === "daily limit" || scenario === "queued during daily limit";
      const plan = hindi ? "AI प्लान देखें" : "Review AI plan";
      if (hindi) {
        await page.setViewportSize({ width: 420, height: 760 });
        await page.addInitScript(() =>
          localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi", theme: "dark" })),
        );
      }
      await app.open(page, "/chat/" + chat.id, ws);
      const editor = page.locator("#main [data-chat-main] textarea[data-message]");
      await editor.fill(question);
      await page.getByRole("button", { name: hindi ? "भेजें" : "Send", exact: true }).click();
      await expect(editor).toHaveValue("");
      await editor.fill(draft);
      const review = page.getByRole("button", { name: plan, exact: true });
      const input = { conversation_id: chat.id };
      if (scenario === "uncertain action") {
        const runs = () => app.call("runs.list", input, ws) as Promise<Run[]>;
        await expect.poll(runs).toMatchObject([{ state: "failed", error: { code: "uncertain" } }]);
        const [stopped] = await runs();
        expect(await app.call("runs.get", { id: stopped!.id }, ws)).not.toHaveProperty("reply_revision");
        await expect(review).toHaveCount(0);
        expect(app.ai.asked).toHaveLength(0);
        expect(await app.call("files.read", { path }, ws)).toMatchObject({
          text: price,
          file: { version: 1 },
        });
        return;
      }
      await expect(review).toBeVisible();
      const [firstRun] = (await app.call("runs.list", input, ws)) as Run[];
      const id = firstRun!.id;
      const run = () => app.call("runs.get", { id }, ws) as Promise<Run>;
      const calls = () => app.call("runs.calls", { id }, ws) as Promise<RunCall[]>;
      const read = () => app.call("files.read", { path }, ws);
      const prior = await calls();
      expect(prior).toMatchObject(credit ? [{ name: "files.write", state: "done", input: { path } }] : []);
      if (credit) expect(await read()).toMatchObject({ text: price, file: { version: 1 } });
      const blocked = await run();
      expect(blocked.state).toBe(credit ? "failed" : "waiting");
      expect(requests).toHaveLength(credit ? 2 : 1);
      await review.click();
      const dialog = page.getByRole("dialog", { name: plan });
      await expect(dialog).toContainText("Print desk");
      await dialog.getByRole("button", { name: hindi ? "दूसरा AI लें" : "Use another AI", exact: true }).click();
      await dialog.getByRole("combobox", { name: "AI", exact: true }).click();
      await page.getByRole("option", { name: "OpenAI", exact: true }).click();
      const finish = dialog.getByRole("button", { name: hindi ? "यह जवाब पूरा करें" : "Finish this reply" });
      await expect(finish).toBeDisabled();
      await dialog.getByRole("combobox", { name: hindi ? "मॉडल" : "Model", exact: true }).click();
      await page.getByRole("option", { name: choice.model }).click();
      await expect(finish).toBeEnabled();
      expect(app.ai.asked).toHaveLength(0);
      const attempt = {
        id,
        revision: blocked.reply_revision,
        account_revision: target.backup_revision,
        choice,
      };
      if (scenario === "queued message" || scenario === "queued during daily limit") {
        await app.call("conversations.pause", { id: chat.id }, ws);
        const later = "Keep the wholesale margin on Print desk";
        const queued = (await app.call("messages.send", { ...input, text: later, mode: "queue" }, ws)) as {
          message_id: string;
        };
        await app.call("messages.queue_hold", { id: queued.message_id }, ws);
        await app.call("conversations.resume", { id: chat.id }, ws);
        await expect(finish).toHaveCount(0);
        await expect(app.call("runs.finish_reply", attempt, ws)).rejects.toThrow();
        expect(await app.call("messages.queue", input, ws)).toMatchObject([
          { id: queued.message_id, text: later },
        ]);
        expect(await app.call("conversations.get", { id: chat.id }, ws)).toMatchObject({
          choice: original,
          queued: 1,
        });
        expect(await calls()).toEqual(prior);
        expect(app.ai.asked).toHaveLength(0);
        await page.keyboard.press("Escape");
        await expect(editor).toHaveValue(draft);
        await expect(dialog).toBeHidden();
        await review.click();
        await expect(dialog).toContainText("Print desk");
        await dialog
          .getByRole("button", { name: hindi ? "दूसरा AI लें" : "Use another AI", exact: true })
          .click();
        const schedule = page.getByRole("dialog", { name: hindi ? "इस चैट का AI" : "AI for this chat" });
        await expect(schedule).toContainText(hindi ? "कतार के सभी संदेशों" : "Anything running or queued");
        await schedule.getByRole("button", { name: hindi ? "अगला AI चुनें" : "Choose next AI" }).click();
        await schedule.getByRole("combobox", { name: "AI", exact: true }).click();
        await page.getByRole("option", { name: "OpenAI", exact: true }).click();
        await schedule.getByRole("combobox", { name: hindi ? "मॉडल" : "Model", exact: true }).click();
        await page.getByRole("option", { name: choice.model }).click();
        await schedule.getByRole("button", { name: hindi ? "बदलाव तय करें" : "Schedule change" }).click();
        await expect(schedule).toBeHidden();
        expect(await app.call("conversations.get", { id: chat.id }, ws)).toMatchObject({
          choice: original,
          next_ai: { choice },
          queued: 1,
        });
        expect(await app.call("messages.queue", input, ws)).toMatchObject([
          { id: queued.message_id, text: later },
        ]);
        expect(await calls()).toEqual(prior);
        expect(app.ai.asked).toHaveLength(0);
        expect(requests).toHaveLength(credit ? 2 : 1);
        await page.keyboard.press("Escape");
        await expect(editor).toHaveValue(draft);
        return;
      }
      if (scenario === "disconnected choice") {
        const { code } = (await app.call("devices.pair_start", {
          name: "Artist",
          role: "member",
          workspaces: [ws],
        })) as { code: string };
        const paired = await fetch(app.url + "/api/pair", {
          method: "POST",
          headers: { "content-type": "application/json" },
          body: JSON.stringify({ code }),
        });
        const member = caller(app.url, (await paired.json()).ok.token);
        expect(await member("runs.get", { id }, ws)).not.toHaveProperty("reply_revision");
        await expect(member("runs.finish_reply", attempt, ws)).rejects.toThrow();
        await app.call(
          "providers.disconnect",
          { id: target.id, reviewed_connection: target.continuity?.revision },
          ws,
        );
        await expect(dialog).toContainText("This connection changed");
        await expect(finish).toHaveCount(0);
        await expect(app.call("runs.finish_reply", attempt, ws)).rejects.toThrow();
        expect((await run()).waiting).toEqual(blocked.waiting);
        expect(app.ai.asked).toHaveLength(0);
        await page.keyboard.press("Escape");
        await expect(editor).toHaveValue(draft);
        return;
      }
      await expect(
        app.call("runs.finish_reply", { ...attempt, account_revision: "stale" }, ws),
      ).rejects.toThrow();
      expect(app.ai.asked).toHaveLength(0);
      await finish.click();
      await expect(dialog).toBeHidden();
      await expect.poll(run).toMatchObject({ state: "done", choice, result: answer, tools: [] });
      await expect(app.call("runs.finish_reply", attempt, ws)).rejects.toThrow();
      await expect(editor).toHaveValue(draft);
      await expect(page.getByText(answer, { exact: true })).toHaveCount(1);
      expect(await calls()).toEqual(prior);
      if (credit) expect(await read()).toMatchObject({ text: price, file: { version: 1 } });
      expect(app.ai.asked).toHaveLength(1);
      expect(app.ai.asked[0]!.model).toBe(choice.model);
      expect(app.ai.asked[0]!.tools ?? []).toEqual([]);
      const sent = JSON.stringify(app.ai.asked[0]!.input);
      expect(sent).toContain(question);
      if (credit) {
        expect(sent).toContain(path);
        expect(sent).toContain("Already finished, do not repeat");
      }
      expect(sent).not.toContain(draft);
      expect(requests).toHaveLength(credit ? 2 : 1);
      expect(await app.call("conversations.get", { id: chat.id }, ws)).toMatchObject({
        choice: original,
        active: [],
        queued: 0,
      });
      const messages = (await app.call("messages.list", input, ws)) as Message[];
      expect(
        messages.filter((m) => m.parts.some((p) => p.type === "text" && p.text === answer)),
      ).toMatchObject([{ run_id: id, provenance: { provider: target.id, model: choice.model } }]);
    } finally {
      await closeLocal(service);
    }
  });
}
