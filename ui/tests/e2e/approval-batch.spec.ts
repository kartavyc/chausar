import type { Agent, Approval, Conversation } from "../../src/contracts";
import { expect, test } from "./fixtures";

for (const stale of [false, true, "mid"])
  test(
    stale === "mid"
      ? "a request answered elsewhere stops the remaining file writes"
      : stale
        ? "one changed file blocks the group before any answers"
        : "review exact text changes together without future permission",
    async ({ page, app }, info) => {
      const ws = await app.workspace("Local reports");
      const agent = ((await app.call("agents.list", {}, ws)) as Agent[]).find((a) => a.name === "Chausar")!;
      await app.call("agents.update", { id: agent.id, autonomy: "suggest" }, ws);
      await app.call("files.write", { path: "note0.txt", text: "My original" }, ws);
      const chat = (await app.call("conversations.create", { title: "Reports" }, ws)) as Conversation;
      const when = "Prepare three reports";
      app.ai.turns.push({
        when,
        steps: [
          ...Array.from({ length: 3 }, (_, index) => () => ({
            tool: {
              name: "files.write",
              input: { path: "note" + index + ".txt", text: "Local copy " + index },
            },
          })),
          () => ({ text: "End of drafts." }),
        ],
      });
      const pending = async () => (await app.call("approvals.list", { state: "pending" }, ws)) as Approval[];
      await app.call("messages.send", { conversation_id: chat.id, text: when }, ws);
      await expect.poll(async () => (await pending()).length, { timeout: 20000 }).toBe(3);
      const ids = (await pending()).map((a) => a.id);
      const decisions: unknown[] = [];
      page.on("websocket", (s) =>
        s.on("framesent", ({ payload }) => {
          const msg = JSON.parse(String(payload));
          if (msg.op === "approvals.answer") decisions.push(msg.input);
        }),
      );
      if (stale === "mid") {
        await page.routeWebSocket("**/rpc", (socket) => {
          const host = socket.connectToServer();
          let first = "";
          socket.onMessage((raw) => {
            const m = JSON.parse(String(raw));
            if (m.op === "approvals.answer" && !first) first = m.id;
            host.send(raw);
          });
          host.onMessage(async (raw) => {
            const response = JSON.parse(String(raw));
            if (first && response.id === first)
              await app.call("approvals.answer", { id: ids[1], approve: false }, ws);
            socket.send(raw);
          });
        });
      }
      await app.open(page, "/approvals", ws);
      await page.getByRole("button", { name: "Review 3 files" }).click({ timeout: 6000 });
      const dialog = page.getByRole("dialog", { name: "Review file changes" });
      await expect(dialog.getByText("My original")).toBeVisible();
      for (let i = 0; i < 3; i++)
        await expect(dialog.getByText("Local copy " + i, { exact: true })).toBeVisible();
      await page.screenshot({ path: info.outputPath("review.png") });
      if (stale === true) await app.call("files.write", { path: "note0.txt", text: "New work" }, ws);
      await dialog.getByRole("button", { name: "Approve these 3 writes once" }).click();
      if (stale === "mid") {
        await expect(dialog.getByRole("alert")).toContainText("Stopped at");
        expect(decisions).toHaveLength(1);
        expect((await pending()).map((x) => x.id)).toEqual([ids[2]]);
        await expect(dialog.getByRole("status")).toHaveText("1 of 3 writes confirmed");
      } else if (stale) {
        await expect(dialog.getByRole("alert")).toContainText("Stopped at note0.txt");
        expect(await pending()).toHaveLength(3);
        expect(decisions).toEqual([]);
        await dialog.getByRole("button", { name: "Close", exact: true }).last().click();
        await expect(page.getByRole("button", { name: "Review 3 files" })).toHaveCount(0);
        await page.getByRole("button", { name: "Review 2 files" }).click();
        await expect(dialog.getByText("Local copy 0")).toHaveCount(0);
        await dialog.getByRole("button", { name: "Cancel" }).click();
        await page.getByRole("button", { name: "Review separately" }).click();
        const panel = page.locator("[data-panel]");
        await expect(panel.getByText("note0.txt", { exact: true }).first()).toBeVisible();
        // A single answer checks the old version, refreshes it and does not write.
        await panel.getByRole("button", { name: "Yes, do it" }).click();
        await expect(panel.getByText("New work", { exact: true }).first()).toBeVisible();
        await panel.getByRole("button", { name: "Close panel" }).click();
        await page.getByRole("button", { name: "Review 3 files" }).click();
        await expect(dialog.getByText("New work", { exact: true })).toBeVisible();
        expect(await pending()).toHaveLength(3);
        expect(decisions).toHaveLength(1);
      } else {
        await expect(dialog.getByRole("status")).toHaveText("3 of 3 writes confirmed", { timeout: 18000 });
        expect(await pending()).toEqual([]);
        expect(decisions).toHaveLength(3);
        for (const id of ids)
          expect(decisions).toContainEqual({
            id,
            approve: true,
            remember: "no",
            seen: expect.stringMatching(/^[a-f0-9]{64}$/),
          });
      }
      expect(await app.call("permissions.list", {}, ws)).toEqual([]);
    },
  );
