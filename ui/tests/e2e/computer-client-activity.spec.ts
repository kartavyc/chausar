import type { Agent, Conversation, MessageSent } from "../../src/contracts";
import { linkComputer } from "./computers";
import { expect, test } from "./fixtures";
import { caller } from "./seed";

test("linked work survives a disconnect, but a late report cannot bring back a revoked computer", async ({
  app,
  page,
}) => {
  test.setTimeout(60_000);
  const ws = await app.workspace("Sample order desk");
  const link = await linkComputer(app, ws, "member");
  const member = caller(app.url, link.token);
  const { device_id } = (await member("people.me", {}, ws)) as { device_id: string };
  const agent = async (name: string) => (await app.call("agents.create", { name }, ws)) as Agent;
  const orders = await agent("Rina");
  const proofs = await agent("Arun");
  const send = async (who: Agent, text: string, state: string) => {
    const chat = (await app.call("conversations.create", { agent_ids: [who.id] }, ws)) as Conversation;
    const { run_id } = (await member("messages.send", { conversation_id: chat.id, text }, ws)) as MessageSent;
    await expect.poll(() => app.call("runs.get", { id: run_id }, ws)).toMatchObject({ state });
    return run_id;
  };
  for (let n = 0; n < 5; n++) await send(orders, "Sample receipt " + n, "done");
  app.ai.turns.push(
    {
      when: "Check the paper",
      steps: [
        () => ({
          tool: { name: "messages.ask", input: { question: "Share the proof?", file_name: "proof.txt" } },
        }),
        () => ({ text: "Waiting for the sample." }),
      ],
    },
    {
      when: "Check the order",
      steps: [
        (_, signal) =>
          new Promise((resolve) => {
            signal.addEventListener("abort", () => resolve({ text: "Stopped." }), { once: true });
          }),
      ],
    },
  );
  await send(proofs, "Check the paper", "waiting");
  const run = await send(orders, "Check the order", "working");

  // Only the report reaches the real computer operations. This fixture must
  // never enumerate apps or read permissions from the developer's desktop.
  let hold = false;
  let release: (() => void) | undefined;
  const unexpected: string[] = [];
  await page.routeWebSocket("**/rpc", (socket) => {
    const server = socket.connectToServer();
    socket.onMessage((raw) => {
      const f = JSON.parse(String(raw));
      if (!String(f.op).startsWith("computer.") || f.op === "computer.client_activity")
        return server.send(raw);
      const reply = (ok: unknown) => socket.send(JSON.stringify({ id: f.id, ok }));
      if (f.op === "computer.status")
        return reply({
          state: "idle",
          revision: 1,
          last_active_at: 0,
          shared: true,
          allowed_apps: {},
          permissions: { control: false, screen: false, verified: false, platform: "macos", guidance: [] },
        });
      if (f.op === "computer.sessions")
        return reply({
          active: [],
          handoff: { available: false, can_request: false },
          view_role: "host",
          view_starts: 0,
          team_view_available: false,
          live_view_available: false,
          starts: 0,
        });
      if (f.op === "computer.apps" || f.op === "computer.history") return reply([]);
      if (f.op === "computer.activity") return reply({ items: [], more: false });
      if (f.op === "computer.machine_list")
        return reply({ configured: false, machines: [], assignments: [] });
      unexpected.push(f.op);
    });
    server.onMessage((raw) => {
      const f = JSON.parse(String(raw));
      if (hold && f.ok?.clients && f.ok.checked_at != null) {
        hold = false;
        release = () => socket.send(raw);
      } else socket.send(raw);
    });
  });

  const connection = new WebSocket(app.url.replace("http:", "ws:") + "/rpc");
  try {
    await new Promise<void>((resolve, reject) => {
      connection.onopen = () => connection.send(JSON.stringify({ token: link.token }));
      connection.onmessage = (event) =>
        JSON.parse(String(event.data)).hello ? resolve() : reject(new Error("No welcome"));
      connection.onerror = () => reject(new Error("Could not join the test server"));
    });
    await page.setViewportSize({ width: 390, height: 840 });
    await app.open(page, "/settings/computer", ws);
    const report = page.getByRole("region", { name: "Work from linked devices" });
    const active = report.getByRole("list", { name: "Open requests" });
    await expect(report).toContainText("Device " + device_id.slice(-8));
    await expect(report).toContainText("Connected to this server");
    await expect(active).toContainText(
      /Rina.*Working on the server.*Arun.*Asked for one local file.*Waiting/,
    );
    await expect(report).not.toContainText(/proof.txt|Sample receipt|Check the order|Share the proof/);
    await expect(report.getByRole("button", { name: /Stop|control/i })).toHaveCount(0);
    await report.getByRole("button", { name: "Older activity" }).click();
    await expect(report.getByRole("button", { name: "Newer activity" })).toBeVisible();
    await expect(active).toContainText("Working on the server");
    await expect(report.getByText("Ended", { exact: true })).toHaveCount(2);
    await expect(report.evaluate((el) => el.scrollWidth <= el.clientWidth)).resolves.toBe(true);
    await new Promise<void>((resolve) => {
      connection.onclose = () => resolve();
      connection.close();
    });
    await page.evaluate(() => window.dispatchEvent(new Event("focus")));
    await expect(report).toContainText("Disconnected from this server");
    await expect(report).not.toContainText("Last seen");
    await expect(active).toContainText("Working on the server");
    await app.call("runs.stop", { id: run }, ws);
    await expect(active).not.toContainText("Rina");
    await expect(active).toContainText("Arun");
    await report.getByRole("button", { name: "Newer activity" }).click();
    await expect(report.getByText("Stopped", { exact: true })).toBeVisible();

    hold = true;
    await report.getByRole("button", { name: "Refresh linked device activity" }).click();
    await expect.poll(() => Boolean(release)).toBe(true);
    await app.call("devices.revoke", { id: device_id });
    await expect(report).toContainText("No devices linked to this workspace.");
    release!();
    await page.evaluate(
      () =>
        new Promise<void>((resolve) => requestAnimationFrame(() => requestAnimationFrame(() => resolve()))),
    );
    await expect(report).not.toContainText(/Rina|Arun|Desk · Device/);
    expect(unexpected).toEqual([]);
  } finally {
    connection.close();
  }
});
