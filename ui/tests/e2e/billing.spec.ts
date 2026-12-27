import { randomUUID } from "node:crypto";
import { createServer } from "node:http";
import type { BillingConnection, Me, Pairing } from "../../src/contracts";
import { expect, KEYS, test, type Stage } from "./fixtures";
import { listenLocal } from "./loopback";
import { caller } from "./seed";

// A read-only provider. Only the engine contacts it, never a browser or payment service.
async function provider(fresh: Stage, live: boolean) {
  const token = randomUUID();
  const snapshot = "/v1/billing/snapshot";
  const longPoll = snapshot + "?after=1&wait=15";
  let hold = false;
  const waiting = Promise.withResolvers<void>();
  const release = Promise.withResolvers<void>();
  const server = createServer(async (req, res) => {
    if (
      req.method !== "GET" ||
      req.headers.authorization !== "Bearer " + token ||
      ![snapshot, longPoll].includes(req.url ?? "")
    ) {
      res.writeHead(403).end();
      return;
    }
    if (hold && req.url === longPoll) {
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
    await fresh.call("providers.connect", { id: "openai", base_url: fresh.ai.url, key: KEYS.good });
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
    request,
  }) => {
    const billing = await provider(fresh, false);
    const releaseViewerRole = Promise.withResolvers<void>();
    try {
      const ws = await fresh.workspace("Workshop");
      const { code } = (await fresh.call("devices.pair_start", { role: "owner", every: true })) as Pairing;
      const response = await fetch(fresh.url + "/api/pair", {
        method: "POST",
        headers: { "content-type": "application/json" },
        body: JSON.stringify({ code, name: "Workshop desktop" }),
      });
      expect(response.ok).toBe(true);
      const {
        ok: { device_id: id, token },
      } = (await response.json()) as { ok: { device_id: string; token: string } };
      const device = caller(fresh.url, token);
      let holdViewerRole = false;
      let viewerRoleHeld = false;
      if (change !== "revocation") {
        // Let the browser reconnect, but hold the new role until we check for stale owner access.
        await page.routeWebSocket("**/rpc", (socket) => {
          const host = socket.connectToServer();
          if (!holdViewerRole) return;
          const roleReads = new Set<number>();
          socket.onMessage((message) => {
            const { id, op } = JSON.parse(String(message)) as { id: number; op?: string };
            if (op === "people.me") roleReads.add(id);
            host.send(message);
          });
          host.onMessage(async (message) => {
            const { id, ok } = JSON.parse(String(message)) as { id: number; ok?: Me };
            if (roleReads.delete(id) && ok?.role === "viewer") {
              viewerRoleHeld = true;
              await releaseViewerRole.promise;
            }
            socket.send(message);
          });
        });
      }
      await page.goto(fresh.url + "/settings/billing#token=" + token);
      const figures = page.getByRole("heading", { name: "Usage and credits" });
      const billingLink = page.getByRole("link", { name: "Plans and credits" });
      await expect(figures).toBeVisible();
      await expect(billingLink).toBeVisible();
      await expect(page.locator("body")).toContainText("fixture-account");
      billing.hold();
      // An HTTP call can still be in flight when the server drops the screen's socket.
      const readBilling = () =>
        request.post(fresh.url + "/api/op/billing.snapshot", {
          headers: { authorization: `Bearer ${token}` },
          data: { connection: billing.id, after: 1 },
          timeout: 7_000,
        });
      const pending = readBilling();
      await Promise.race([
        billing.waiting,
        pending.then((reply) => {
          throw new Error(`Billing read returned HTTP ${reply.status()} before reaching the provider`);
        }),
      ]);
      if (change === "revocation") await fresh.call("devices.revoke", { id });
      else {
        holdViewerRole = true;
        await fresh.call("devices.set_role", { id, role: "viewer", workspaces: [ws] });
      }

      // The transport cancels the registered read even while the provider is holding its reply.
      const cancelled = await pending;
      expect(cancelled.status()).toBe(401);
      expect(await cancelled.json()).toEqual({
        error: { code: "auth_required", message: "This device was disconnected by the owner." },
      });
      if (change !== "revocation") await expect.poll(() => viewerRoleHeld).toBe(true);
      await expect(figures).toHaveCount(0);
      await expect(page.locator("body")).not.toContainText("fixture-account");
      await expect(billingLink).toHaveCount(0);
      if (change === "revocation") {
        await expect(page.getByRole("heading", { name: /does not know this device/ })).toBeVisible();
        await expect(device("billing.connection")).rejects.toThrow(
          "This device is not connected to Chausar.",
        );
      } else {
        await expect(device("people.me")).resolves.toMatchObject({ role: "viewer" });
        const refused = await readBilling();
        expect(refused.status()).toBe(403);
        expect(await refused.json()).toMatchObject({ error: { code: "denied" } });
        holdViewerRole = false;
        releaseViewerRole.resolve();
        await fresh.call("devices.set_role", { id, role: "owner" });
        billing.release();
        await expect(device("billing.snapshot", { connection: billing.id })).resolves.toMatchObject({
          server_credits: 42,
        });
        await expect(billingLink).toBeVisible();
        await expect(figures).toBeVisible();
      }
    } finally {
      releaseViewerRole.resolve();
      billing.close();
    }
  });
}
