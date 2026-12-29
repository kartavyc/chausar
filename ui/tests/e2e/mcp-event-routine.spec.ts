import { createServer } from "node:http";
import { join } from "node:path";
import { DatabaseSync } from "node:sqlite";
import type { RoutineRow } from "../../src/contracts";
import { expect, test } from "./fixtures";
import { listenLocal } from "./loopback";

for (const hi of [false, true]) {
  test(`discover and review an MCP event routine (${hi ? "Hindi" : "English"})`, async ({ app, page }) => {
    const text = (en: string, hindi: string) => (hi ? hindi : en);
    const requests: { method: string; params: Record<string, unknown> }[] = [];
    const fixture = createServer(async (req, res) => {
      const chunks: Buffer[] = [];
      for await (const chunk of req) chunks.push(chunk);
      const rpc = JSON.parse(Buffer.concat(chunks).toString());
      requests.push(rpc);
      const result = {
        "server/discover": { capabilities: { extensions: { "io.modelcontextprotocol/events": {} } } },
        "events/list": {
          resultType: "complete",
          events: [
            {
              name: "parcel.created",
              title: "Parcel created",
              delivery: ["poll"],
              inputSchema: { type: "object", properties: { depot: { type: "string" } }, required: ["depot"] },
            },
            { name: "parcel.push", delivery: ["push"], inputSchema: {} },
          ],
        },
        "events/poll": {
          resultType: "complete",
          cursor: "only-in-vault",
          hasMore: false,
          events: [
            {
              eventId: "parcel-1",
              name: "parcel.created",
              timestamp: new Date().toISOString(),
              data: { parcel: "Box 14" },
            },
          ],
        },
      }[rpc.method as string];
      res.writeHead(200, { "Content-Type": "application/json" });
      res.end(JSON.stringify({ jsonrpc: "2.0", id: rpc.id, result }));
    });
    const port = await listenLocal(fixture, 0);
    try {
      const ws = await app.workspace("Parcel dispatch");
      const connection = (await app.call(
        "mcp.add",
        { name: "Dispatch", transport: { kind: "http", url: `http://127.0.0.1:${port}/mcp` } },
        ws,
      )) as { id: string };
      const draft = (await app.call(
        "routines.save",
        { title: "Parcel check", paused: true, schedule: { every: "1m" }, do: { op: "objects.types" } },
        ws,
      )) as RoutineRow;
      const read = () => app.call("routines.get", { id: draft.id }, ws) as Promise<RoutineRow>;
      if (hi) {
        await page.setViewportSize({ width: 390, height: 844 });
        await page.addInitScript(() =>
          localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi", theme: "dark" })),
        );
      }
      await app.open(page, "/routines?open=" + draft.id, ws);
      await page.getByRole("button", { name: text("Change", "बदलें"), exact: true }).click();
      const editor = page.getByRole("dialog", { name: text("Change the routine", "नियमित काम बदलें") });
      await editor
        .getByRole("switch", {
          name: text("Look first, and only go on if there is something", "पहले देखे, और कुछ हो तभी आगे बढ़े"),
        })
        .click();
      await editor.getByRole("combobox", { name: text("Look at", "क्या देखना है") }).click();
      await page.getByRole("option", { name: text("MCP events", "MCP घटनाएँ"), exact: true }).click();
      await editor.getByRole("combobox", { name: text("MCP connection", "MCP कनेक्शन") }).click();
      await page.getByRole("option", { name: /^Dispatch/ }).click();
      await editor.getByRole("button", { name: text("Find events", "घटनाएँ खोजें") }).click();
      await editor.getByRole("combobox", { name: text("MCP event type", "MCP घटना का प्रकार") }).click();
      await expect(page.getByRole("option", { name: /parcel.push/ })).toHaveCount(0);
      await page.getByRole("option", { name: "Parcel created · parcel.created" }).click();
      const save = editor.getByRole("button", { name: text("Save paused", "बंद रखकर सहेजें") });
      await expect(save).toBeDisabled();
      await editor
        .getByRole("textbox", { name: text("Event arguments in JSON", "घटना के तर्क JSON में") })
        .fill('{"depot":"north"}');
      await save.click();
      await expect(editor).toBeHidden();
      expect(await read()).toMatchObject({
        state: "paused",
        check: {
          mcp_event: { name: "parcel.created", server_id: connection.id, arguments: { depot: "north" } },
        },
      });
      expect(requests.map((r) => r.method)).toEqual(["server/discover", "events/list"]);
      await page.getByRole("button", { name: text("Resume", "फिर शुरू करें"), exact: true }).click();
      const review = page.getByRole("dialog", {
        name: text('Switch "Parcel check" on?', '"Parcel check" को चालू करें?'),
        exact: true,
      });
      await expect(review).toContainText("parcel.created");
      await expect(review).toContainText(`127.0.0.1:${port}`);
      await expect(review).toContainText("north");
      if (hi) await expect(review).toContainText("घटना की जाँच");
      await review.getByRole("button", { name: text("Switch it on", "चालू करें") }).click();
      await expect.poll(async () => (await read()).state).toBe("active");

      // Bring the first minute forward on the disposable engine without waiting
      // a wall-clock minute. The production scheduler still claims the job.
      const db = new DatabaseSync(join(app.home, "chausar.sqlite"));
      try {
        const at = Date.now() - 500;
        db.exec("PRAGMA busy_timeout=4000; BEGIN IMMEDIATE");
        db.prepare("UPDATE routines SET anchor=?, next_at=? WHERE id=?").run(at - 60_000, at, draft.id);
        db.prepare(
          "UPDATE jobs SET run_at=?, dedupe=?, payload=json_set(payload,'$.at',CAST(? AS INTEGER)) WHERE kind='routines.tick' AND state='queued' AND json_extract(payload,'$.id')=?",
        ).run(at, `routine:${draft.id}:${at}`, at, draft.id);
        db.exec("COMMIT");
      } finally {
        db.close();
      }
      await expect.poll(() => requests.filter((request) => request.method === "events/poll").length).toBe(1);
      expect(requests.find((request) => request.method === "events/poll")?.params).toMatchObject({
        name: "parcel.created",
        arguments: { depot: "north" },
        cursor: null,
      });
      await expect.poll(async () => (await read()).last?.outcome).toBe("done");
      expect(JSON.stringify(await read())).not.toContain("only-in-vault");
    } finally {
      await new Promise<void>((resolve) => fixture.close(() => resolve()));
    }
  });
}
