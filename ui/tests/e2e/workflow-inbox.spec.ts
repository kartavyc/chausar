import { expect, test } from "./fixtures";
import type { WorkflowRunsPage, WorkflowView } from "../../src/contracts";
import { standIn } from "../look/connect-seed";

test("a real local inbox starts the matching workflow once and the editor keeps the mailbox", async ({
  app,
  page,
}, info) => {
  const ws = await app.workspace("Appointment desk");
  const stand = await standIn();
  try {
    const saved = (await app.call(
      "workflows.save",
      {
        title: "Requests for a receipt",
        definition: {
          nodes: [
            {
              id: "start",
              title: "Screen new messages",
              kind: "trigger",
              config: {
                on: "message",
                channel: "telegram",
                sender: "5001",
                contains: "UPI",
                has_files: false,
              },
            },
            { id: "done", kind: "end", config: { result: "{{ trigger.text }}" } },
          ],
          edges: [{ from: "start", to: "done" }],
        },
      },
      ws,
    )) as { id: string };
    await app.call("workflows.publish", { id: saved.id }, ws);
    const step = (await app.call(
      "connections.start",
      {
        connector: "telegram",
        config: { base_url: stand.url, long_poll_seconds: 0, poll_seconds: 2, timeout_seconds: 2 },
      },
      ws,
    )) as { connection_id: string };
    await app.call(
      "connections.finish",
      { connection_id: step.connection_id, values: { token: "123:test" } },
      ws,
    );
    const runs = async () =>
      ((await app.call("workflows.runs", { workflow_id: saved.id }, ws)) as WorkflowRunsPage).runs;
    await expect.poll(async () => (await runs()).map((r) => r.state)).toEqual(["done"]);
    await app.open(page, "/workflows/" + saved.id, ws);
    // Both steps were created with no position. Their canvas targets must both work.
    const get = async () => (await app.call("workflows.get", { id: saved.id }, ws)) as WorkflowView;
    const positions = async () => (await get()).definition.nodes?.map((n) => n.position);
    const start = page.getByRole("group", { name: /^Screen new messages/ });
    const finish = page.getByRole("group", { name: /^Finish/ });
    await expect(start).toBeVisible();
    await expect(finish).toBeVisible();
    const initial = (await get()).version;
    await finish.click();
    await start.click();
    expect((await get()).version).toBe(initial);
    await expect(page.getByLabel("Exact sender or domain")).toHaveValue("5001");
    const select = async (name: string, value: RegExp) => {
      await page.getByRole("combobox", { name, exact: true }).click();
      await page.getByRole("option", { name: value }).click();
    };
    await select("Receiving account", /kaveri_studio_bot/);
    const current = async () =>
      ((await app.call("workflows.get", { id: saved.id }, ws)) as WorkflowView).definition.nodes?.[0]?.config;
    await expect.poll(current).toMatchObject({
      mailbox: { connection_id: step.connection_id, account_id: "42" },
      sender: "5001",
      has_files: false,
    });
    await select("Where it comes in", /Any email account/);
    await expect(page.getByRole("alert").filter({ hasText: "Reconnect it" })).toBeVisible();
    await page.getByLabel("Subject contains").fill("Payment");
    await select("Incoming files", /Only with files/);
    await expect.poll(current).toMatchObject({
      mailbox: { connection_id: step.connection_id },
      subject: "Payment",
      channel: "any_email",
      has_files: true,
    });
    await page.screenshot({ path: info.outputPath("mailbox-filter.png") });
    await select("Receiving account", /All matching accounts/);
    await expect.poll(async () => (await current())?.mailbox).toBeUndefined();
    await expect(page.getByText(/Reconnect it/)).toHaveCount(0);
    const savedPositions = await positions();
    expect(savedPositions?.[0]).not.toEqual(savedPositions?.[1]);
    await page.reload();
    await start.click();
    await expect(page.getByLabel("Subject contains")).toHaveValue("Payment");
    await finish.click();
    expect(await positions()).toEqual(savedPositions);
    expect(await runs()).toHaveLength(1);
    expect(stand.sent).toEqual([]);
  } finally {
    stand.server.close();
  }
});
