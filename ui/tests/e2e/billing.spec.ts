import { randomUUID } from "node:crypto";
import { createServer } from "node:http";
import type { BillingConnection, Pairing } from "../../src/contracts";
import { expect, KEYS, test, type Stage } from "./fixtures";
import { listenLocal } from "./loopback";
import { caller } from "./seed";

// A read-only provider. Only the engine contacts it, never a browser or payment service.
async function provider(fresh: Stage, live: boolean) {
  const token = randomUUID();
  let hold = false;
  const waiting = Promise.withResolvers<void>();
  const release = Promise.withResolvers<void>();
  const server = createServer(async (req, res) => {
    if (
      req.method !== "GET" ||
      req.headers.authorization !== "Bearer " + token ||
      !["/v1/billing/snapshot", "/v1/billing/snapshot?after=1&wait=15"].includes(req.url ?? "")
    ) {
      res.writeHead(403).end();
      return;
    }
    if (hold) {
      waiting.resolve();
      await release.promise;
    }
    res.writeHead(200, { "content-type": "application/json" }).end(
      JSON.stringify({
        account: "fixture-account",
        server: "workshop",
        revision: 1,
        as_of: Date.now(),
        live,
        subscription: "active",
        plans: [],
        transactions: [],
        usage: [],
        server_credits: 42,
        actions: [{ kind: "manage", path: "/review/account" }],
      }),
    );
  });
  const origin = "http://127.0.0.1:" + (await listenLocal(server, 0));
  try {
    await fresh.call("providers.connect", { id: "openai", key: KEYS.good });
    await fresh.call("billing.connect", { origin, token, account: "fixture-account", server: "workshop" });
    const { id } = (await fresh.call("billing.connection")) as BillingConnection;
    return {
      id,
      hold() {
        hold = true;
      },
      waiting: waiting.promise,
      release: release.resolve,
      close() {
        release.resolve();
        server.close();
        server.closeAllConnections();
      },
    };
  } catch (error) {
    server.close();
    throw error;
  }
}

test("a delayed report cannot restore expired figures and a delayed review cannot survive disconnect", async ({
  fresh,
  page,
}) => {
  const billing = await provider(fresh, true);
  try {
    const ws = await fresh.workspace("Workshop");
    const delayed = new Map<string, () => void>();
    await page.clock.install();
    await page.routeWebSocket("**/rpc", (socket) => {
      const host = socket.connectToServer();
      const pending = new Map<number, string>();
      socket.onMessage((message) => {
        const { id, op, input } = JSON.parse(String(message));
        if (op === "billing.review" || (op === "billing.snapshot" && input.after === 1)) pending.set(id, op);
        host.send(message);
      });
      host.onMessage((message) => {
        const { id, ok } = JSON.parse(String(message));
        const op = pending.get(id);
        if (op && ok) delayed.set(op, () => socket.send(message));
        else socket.send(message);
      });
    });
    await fresh.open(page, "/settings/billing", ws);
    const figures = page.getByRole("heading", { name: "Usage and credits" });
    const link = page.getByRole("link", { name: /Open provider/ });
    await expect(figures).toBeVisible();
    await expect.poll(() => delayed.has("billing.snapshot")).toBe(true);
    await page.clock.fastForward(61_000);
    await expect(page.getByText("Refresh to check the billing account.")).toBeVisible();
    delayed.get("billing.snapshot")!();
    await expect(figures).toHaveCount(0);
    await page.getByRole("button", { name: "Refresh", exact: true }).click();
    await page.getByRole("button", { name: "Manage subscription" }).click();
    await expect.poll(() => delayed.has("billing.review")).toBe(true);
    await page.getByRole("button", { name: "Disconnect", exact: true }).click();
    await page.getByRole("dialog").getByRole("button", { name: "Disconnect" }).click();
    await expect(page.getByRole("button", { name: "Verify and connect" })).toBeVisible();
    delayed.get("billing.review")!();
    expect(await fresh.call("billing.connection")).toBeNull();
    await expect(link).toHaveCount(0);
    await expect(figures).toHaveCount(0);
    await expect(page.locator("main")).not.toContainText("fixture-account");
  } finally {
    billing.close();
  }
});

for (const change of ["revocation", "demotion and promotion"]) {
  test(`${change} clears the open billing screen and invalidates an earlier HTTP read`, async ({
    fresh,
    page,
  }) => {
    const billing = await provider(fresh, false);
    try {
      const ws = await fresh.workspace("Workshop");
      const { code } = (await fresh.call("devices.pair_start", { role: "owner", every: true })) as Pairing;
      const response = await fetch(fresh.url + "/api/pair", {
        method: "POST",
        headers: { "content-type": "application/json" },
        body: JSON.stringify({ code, name: "Workshop desktop" }),
      });
      const {
        ok: { device_id: id, token },
      } = (await response.json()) as { ok: { device_id: string; token: string } };
      const device = caller(fresh.url, token);
      await page.goto(fresh.url + "/settings/billing#token=" + token);
      const figures = page.getByRole("heading", { name: "Usage and credits" });
      await expect(figures).toBeVisible();
      billing.hold();
      // An HTTP call can still be in flight when the server drops the screen's socket.
      const pending = device("billing.snapshot", { connection: billing.id });
      await billing.waiting;
      if (change === "revocation") await fresh.call("devices.revoke", { id });
      else await fresh.call("devices.set_role", { id, role: "viewer", workspaces: [ws] });
      await expect(figures).toHaveCount(0);
      await expect(page.locator("body")).not.toContainText("fixture-account");
      await expect(page.getByRole("link", { name: "Plans and credits" })).toHaveCount(0);
      if (change !== "revocation") await fresh.call("devices.set_role", { id, role: "owner" });
      billing.release();
      await expect(pending).rejects.toThrow("Only the owner can use billing.");
      if (change === "revocation") await expect(device("billing.connection")).rejects.toThrow();
      else
        await expect(device("billing.snapshot", { connection: billing.id })).resolves.toMatchObject({
          server_credits: 42,
        });
    } finally {
      billing.close();
    }
  });
}
