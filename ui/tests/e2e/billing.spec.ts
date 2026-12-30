import { randomUUID } from "node:crypto";
import { createServer } from "node:http";
import type { BillingConnection, Me, Pairing } from "../../src/contracts";
import { expect, KEYS, test, type Stage } from "./fixtures";
import { listenLocal } from "./loopback";
import { caller } from "./seed";

// A read-only provider. Only the engine contacts it, never a browser or payment service.
async function provider(fresh: Stage, live: boolean, commercial = false) {
  let reads = 0;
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
    reads++;
    res.writeHead(200, { "content-type": "application/json" }).end(
      JSON.stringify({
        account: "fixture-account",
        server: "workshop",
        revision: 1,
        as_of: Date.now(),
        live,
        subscription: commercial ? "none" : "active",
        plans: commercial
          ? [
              {
                id: "support",
                name: "Workshop support",
                commercial_service: true,
                price: { minor: 1800, currency: "INR" },
                interval: "month",
              },
            ]
          : [],
        transactions: [],
        usage: [],
        server_credits: 42,
        actions: commercial
          ? [{ kind: "checkout", plan: "support", path: "/review/support" }]
          : [{ kind: "manage", path: "/review/account" }],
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
      origin,
      reads: () => reads,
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

test("regular use offers a service plan once and contacts billing only after the owner follows the link", async ({
  fresh,
  page,
}) => {
  const b = await provider(fresh, false, true);
  try {
    const ws = await fresh.workspace("Service plan review");
    await fresh.open(page, "/settings/ai", ws);
    const key = "chausar.plan-notice." + b.id;
    await expect.poll(() => page.evaluate((k) => localStorage.getItem(k), key)).toMatch(/,1$/);
    await page.evaluate(
      (k) => localStorage.setItem(k, [Math.floor(Date.now() / 86400000) - 1, 13].join(",")),
      key,
    );
    await page.reload();
    const hint = page.getByRole("complementary", { name: "Optional service plans" });
    await expect(hint).toBeVisible();
    expect(b.reads()).toBe(1);
    await hint.getByRole("link", { name: "Check commercial service plans" }).click();
    await expect(page.getByText("Optional commercial service", { exact: true })).toBeVisible();
    await page.getByRole("button", { name: "Review plan", exact: true }).click();
    await expect(page.getByRole("link", { name: "Open provider · Review plan" })).toHaveAttribute(
      "href",
      /\/review\/support\?/,
    );
    await page.goto(fresh.url + "/settings/ai");
    await expect(page.getByRole("link", { name: "Plans and credits" })).toBeVisible();
    await expect(hint).toHaveCount(0);
    expect(await page.evaluate((k) => localStorage.getItem(k), key)).toBe("seen");
  } finally {
    b.close();
  }
});

for (const hi of [true, false])
  test(
    "the phone owner can review server credits and the exact subscription destination " +
      (hi ? "Hindi" : "English"),
    async ({ fresh, page }) => {
      const billing = await provider(fresh, false);
      try {
        const ws = await fresh.workspace("Workshop");
        await page.setViewportSize({ width: 360, height: 760 });
        if (hi)
          await page.addInitScript(() =>
            localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi" })),
          );
        const popups: string[] = [];
        page.on("popup", (child) => popups.push(child.url()));
        await fresh.open(page, "/settings/billing", ws);
        await expect(
          page.getByRole("heading", { name: hi ? "इस्तेमाल और क्रेडिट" : "Usage and credits" }),
        ).toBeVisible();
        await expect(page.getByText(hi ? "सर्वर के क्रेडिट" : "Server credits", { exact: true })).toBeVisible();
        await expect(page.locator("main")).toContainText("42");
        const link = page.getByRole("link", { name: hi ? /प्रदाता की साइट खोलें/ : /Open provider/ });
        await expect(link).toHaveCount(0);
        await page.getByRole("button", { name: hi ? "सदस्यता सँभालें" : "Manage subscription" }).click();
        await expect(link).toHaveAttribute(
          "href",
          billing.origin + "/review/account?account=fixture-account&server=workshop&revision=1",
        );
        await link.scrollIntoViewIfNeeded();
        await expect(link).toBeInViewport({ ratio: 0.95 });
        await expect(link).toHaveAttribute("rel", "noopener noreferrer");
        expect(popups).toEqual([]);
      } finally {
        billing.close();
      }
    },
  );
