// Only the throwaway engine and a local journal see the synthetic application.
import { createServer, type Socket } from "node:net";
import { join } from "node:path";
import { DatabaseSync } from "node:sqlite";
import { waiting } from "./careers-story";
import { KEYS, expect, test, type Stage } from "./fixtures";

const board = "orbitlabs";
const posting = `https://job-boards.greenhouse.io/${board}/jobs/4001`;
type Request = {
  operation: string;
  binding: Record<string, string>;
  payload?: { files: { cv: { base64: string } } };
};

// The workspace id is known only after first launch. Scope the setting to this worker's
// isolated engine startup and restore the worker environment even on a failed restart.
async function restart(app: Stage, workspace: string, missingKey?: string) {
  await app.kill();
  if (missingKey) {
    // Simulate a copy that still has the submitting application but lost the receipt.
    // The engine is stopped. The adapter keeps its original, independent journal.
    const db = new DatabaseSync(join(app.home, "chausar.sqlite"));
    try {
      const removed = db
        .prepare(
          "DELETE FROM receipts WHERE workspace_id=? AND tool='careers.application_submit' AND key=? AND state='sending'",
        )
        .run(workspace, missingKey);
      expect(removed.changes).toBe(1);
    } finally {
      db.close();
    }
  }
  const old = process.env.CHAUSAR_APPLICATION_BRIDGE;
  try {
    process.env.CHAUSAR_APPLICATION_BRIDGE = JSON.stringify({ workspace, board });
    await app.restart();
  } finally {
    if (old === undefined) delete process.env.CHAUSAR_APPLICATION_BRIDGE;
    else process.env.CHAUSAR_APPLICATION_BRIDGE = old;
  }
}

for (const [scenario, title] of [
  ["success", "send the reviewed application once and keep the employer receipt"],
  ["interrupted", "check an interrupted application without sending it again"],
  ["restored", "recover a missing receipt from the original journal after an interruption"],
] as const) {
  const interrupt = scenario !== "success";
  test(title, async ({ fresh: app, page }) => {
    test.skip(process.platform === "win32", "The local application adapter requires Unix sockets.");
    const ws = await app.workspace("Fictional employer");
    await restart(app, ws);
    await app.call("providers.connect", { id: "openai", key: KEYS.good, base_url: app.ai.url });
    const call = (op: string, input: unknown = {}) => app.call(op, input, ws);
    expect(
      await call("careers.site_allow", { url: posting, allowed: true, note: "Local test adapter" }),
    ).toMatchObject({ supported: true });
    const {
      person,
      role,
      app: a,
    } = await waiting(
      (op, input) => call(op, op === "careers.role_add" ? { ...(input as object), url: posting } : input),
      ws,
      "ready",
      { name: "Mira Example", phone: "+447700900081" },
    );
    const requests: Request[] = [];
    const sockets = new Set<Socket>();
    const journal = createServer({ allowHalfOpen: true }, (socket) => {
      sockets.add(socket);
      socket.on("close", () => sockets.delete(socket));
      let body = "";
      socket.setEncoding("utf8").on("data", (part) => (body += part));
      socket.on("end", () => {
        const req = JSON.parse(body) as Request;
        requests.push(req);
        // Keep the engine waiting for a reply until it is stopped. Status always returns
        // the binding saved on submission, never one supplied by the status request.
        if (interrupt && req.operation === "submit") return;
        socket.end(
          JSON.stringify({ status: "accepted", reference: "ORBIT-41", binding: requests[0]!.binding }),
        );
      });
    });
    try {
      await new Promise<void>((done, fail) => {
        journal.once("error", fail);
        journal.listen(join(app.home, "applications.sock"), done);
      });
      const path = `/careers?panel=job-application:${a.id}`;
      await app.open(page, path, ws);
      const panel = page.getByRole("complementary");
      const send = panel.getByRole("button", { name: "Send it", exact: true });
      const check = panel.getByRole("button", { name: "Check application status" });
      await expect(panel.getByText(`Where it goes: ${posting}`)).toBeVisible();
      await expect(send).toHaveCount(0);
      await panel.getByLabel("Their words").fill("Yes");
      await panel.getByRole("button", { name: "Record their yes" }).click();
      await expect(send).toBeVisible();
      expect(requests).toHaveLength(0);
      await send.click();
      await expect.poll(() => requests.length).toBe(1);
      const first = requests[0]!;
      expect(first.operation).toBe("submit");
      expect(first.binding).toMatchObject({
        key: `verified:application:${a.id}:${a.fingerprint}`,
        workspace: ws,
        application: a.id,
        candidate: person,
        opportunity: role,
        posting,
        fingerprint: a.fingerprint,
      });
      expect(first.payload?.files.cv.base64).toBeTruthy();
      expect(JSON.stringify(first)).not.toContain("Notice period");
      if (interrupt) {
        await restart(app, ws, scenario === "restored" ? first.binding.key : undefined);
        const pending = await call("careers.application", { id: a.id });
        expect(pending).toMatchObject({
          state: "uncertain",
          receipt_id: scenario === "restored" ? null : expect.any(String),
        });
        await page.goto(app.url + "/careers");
        const today = page.locator("main").first();
        const recover = today.getByRole("button", { name: "Check application status" });
        await expect(recover).toBeVisible();
        const needs = today.getByRole("region", { name: "Needs you" });
        await expect(needs.getByRole("listitem")).toHaveCount(1);
        await expect(needs.getByText("1", { exact: true })).toBeVisible();
        await expect(today.getByText(/cannot tell whether the application/)).toHaveCount(1);
        await expect(today.getByText(/Send the approved application|said yes to an application/)).toHaveCount(
          0,
        );
        await expect(today.getByRole("button", { name: "Decide", exact: true })).toHaveCount(0);
        await recover.click();
        await expect(page).toHaveURL(new RegExp("job-application(%3A|:)" + a.id));
        await expect(check).toBeVisible();
        await expect(send).toHaveCount(0);
        expect(requests).toHaveLength(1);
        expect(await call("careers.numbers")).toMatchObject({ applications_confirmed: 0 });
        await check.click();
      }
      const confirmed = panel.getByText("Employer reference: ORBIT-41");
      await expect(confirmed).toBeVisible();
      await page.reload();
      await expect(confirmed).toBeVisible();
      await expect(send.or(check)).toHaveCount(0);
      expect(requests.slice(1)).toEqual(interrupt ? [{ operation: "status", binding: first.binding }] : []);
      const saved = (await call("careers.application", { id: a.id })) as { receipt_id: string };
      expect(await call("receipts.get", { id: saved.receipt_id })).toMatchObject({
        state: "confirmed",
        attempts: scenario === "restored" ? 0 : 1,
        response: { binding: first.binding, reference: "ORBIT-41" },
      });
      expect(await call("careers.numbers")).toMatchObject({ applications_confirmed: 1 });
      await page.goto(app.url + "/careers");
      await expect(page.getByText("1 person in the service")).toBeVisible();
      await expect(
        page.getByText(/Send the approved application|cannot tell whether the application/),
      ).toHaveCount(0);
      await expect(page.getByRole("button", { name: "Check application status" })).toHaveCount(0);
    } finally {
      for (const socket of sockets) socket.destroy();
      journal.close();
    }
  });
}
