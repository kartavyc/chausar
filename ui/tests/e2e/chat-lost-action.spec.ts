import { createServer } from "node:http";
import type { Conversation, Receipt, Run } from "../../src/contracts";
import { computers } from "./computers";
import { test, expect, KEYS } from "./fixtures";
import { listenLocal } from "./loopback";

/**
 * The service acts on the first request and says nothing. The engine is killed while it waits, so only
 * the owner can find out what happened. Everything here is on this computer.
 */
for (const happened of [true, false])
  test(`an action cut off by a crash is settled by the owner in its chat (${happened ? "it happened" : "it did not"})`, async ({
    page,
    browser,
    fresh: desk,
    second: worker,
  }, info) => {
    // A killed job can still hold its 30 second lease at startup.
    test.setTimeout(120_000);
    await desk.call("providers.connect", { id: "openai", key: KEYS.good });
    const { host, here, there, remoteAgent } = await computers(page, desk, worker, "member");
    const hits: string[] = [];
    // Every request is counted, whatever its key. Only the first one is left without an answer.
    const service = createServer((req, res) => {
      hits.push(String(req.headers["idempotency-key"]));
      req.resume();
      if (hits.length === 1) return;
      res.writeHead(200, { "content-type": "application/json" });
      res.end(JSON.stringify({ reference: "second-try" }));
    });
    const url = `http://127.0.0.1:${await listenLocal(service, 0)}/log`;
    const owner = await browser.newContext();
    try {
      await worker.call("settings.set", { key: "workflows.http_private_hosts", value: ["127.0.0.1"] });
      await worker.call(
        "permissions.save",
        {
          policy: {
            title: "Register sample cards in the local log",
            rule: "allow",
            scope: {
              tools: ["workflows.http"],
              effects: ["send"],
              agent_ids: [remoteAgent.id],
              recipients: ["127.0.0.1"],
            },
            // Room for repeats, so the limit cannot hide a duplicate.
            limits: { count_per_day: 5 },
          },
        },
        there,
      );
      const register = (key: string) => ({
        tool: { name: "workflows.http", input: { method: "POST", url, body: { card: 27 }, key } },
      });
      const refused: unknown[] = [];
      const after: unknown[] = [];
      const prompt = "Register sample card 27 in the studio log.";
      worker.ai.turns.push(
        {
          when: prompt,
          steps: [
            () => register("card-27"),
            // Told no, it tries the same act under another key.
            () => register("card-27-again"),
            (out) => {
              refused.push(...out);
              return { text: "I have to wait for you." };
            },
          ],
        },
        {
          when: "It was checked, and this did",
          steps: [
            () => register("card-27"),
            ([out]) => {
              after.push(out);
              return { text: "Card 27 is settled." };
            },
          ],
        },
      );
      const chat = (await worker.call(
        "conversations.create",
        { agent_ids: [remoteAgent.id] },
        there,
      )) as Conversation;
      const runs = () => worker.call("runs.list", { conversation_id: chat.id }, there) as Promise<Run[]>;
      const receipts = () => worker.call("receipts.list", {}, there) as Promise<Receipt[]>;
      await worker.call("messages.send", { conversation_id: chat.id, text: prompt }, there);
      await expect.poll(() => hits.length).toBe(1);
      expect(await receipts()).toMatchObject([{ state: "sending", attempts: 1 }]);
      await worker.kill();
      await worker.restart();

      await expect.poll(runs, { timeout: 50_000 }).toMatchObject([{ state: "waiting" }]);
      const [run] = await runs();
      const [receipt] = await receipts();
      expect(await receipts()).toMatchObject([
        { state: "uncertain", key: "http:card-27", attempts: 1, run_id: run!.id },
      ]);
      expect(run!.waiting).toMatchObject([{ kind: "owner", key: `receipt:${receipt!.id}:1` }]);
      expect(refused).toHaveLength(2);
      for (const said of refused)
        expect(said).toMatchObject({
          error: {
            code: "uncertain",
            message: expect.stringContaining("We can't confirm whether this happened"),
            recovery: expect.stringContaining("Do not do it again or another way."),
          },
        });
      expect(hits).toEqual(["card-27"]);

      // It is still open after another crash, and asked about once.
      await worker.kill();
      await worker.restart();
      await expect.poll(runs, { timeout: 50_000 }).toMatchObject([{ id: run!.id, state: "waiting" }]);

      // A teammate's desktop shows that it waits, and leaves the answer to the owner.
      await page.goto("http://tauri.localhost/chat/new");
      const computersMenu = page.getByRole("button", { name: /All computers/ });
      await computersMenu.click();
      const remote = page.getByRole("region", { name: host, exact: true });
      await remote.getByRole("button", { name: host, exact: true }).click();
      await remote.getByRole("button", { name: "Open latest chat with Studio" }).click();
      const theirs = page.getByRole("region", { name: receipt!.summary });
      await expect(theirs.getByText("Only the owner can say.")).toBeVisible();
      await expect(theirs.getByRole("button", { name: "Yes, it happened" })).toHaveCount(0);

      const screen = await owner.newPage();
      await worker.open(screen, "/chat/" + chat.id, there);
      const card = screen.getByRole("region", { name: receipt!.summary });
      await expect(card).toHaveCount(1);
      await expect(card.getByText("Did this happen?")).toBeVisible();
      await screen.screenshot({ path: info.outputPath("asked.png") });
      expect(hits).toHaveLength(1);
      await card.getByRole("button", { name: happened ? "Yes, it happened" : "No, it did not" }).click();

      await expect(screen.getByText("Card 27 is settled.", { exact: true })).toBeVisible({ timeout: 30_000 });
      await expect(card.getByText("Did this happen?")).toHaveCount(0);
      await expect(theirs.getByText("Only the owner can say.")).toHaveCount(0);
      await screen.screenshot({ path: info.outputPath("settled.png") });
      expect(await runs()).toMatchObject([{ id: run!.id, state: "done" }]);
      const settled = await receipts();
      if (happened) {
        // The agent asks for the identical act once more, and is answered from the record.
        expect(JSON.stringify(after)).toContain("already_happened");
        expect(hits).toEqual(["card-27"]);
        expect(settled).toMatchObject([{ id: receipt!.id, state: "confirmed", attempts: 1 }]);
      } else {
        // Known not to have happened, it leaves for the first time that counts, and only once.
        expect(JSON.stringify(after)).toContain("second-try");
        expect(hits).toEqual(["card-27", "card-27"]);
        expect(settled).toMatchObject([{ id: receipt!.id, state: "confirmed", attempts: 2 }]);
      }
      expect(await desk.call("receipts.list", {}, here)).toEqual([]);
    } finally {
      await owner.close();
      await new Promise<void>((done) => {
        service.close(() => done());
        service.closeAllConnections();
      });
    }
  });
