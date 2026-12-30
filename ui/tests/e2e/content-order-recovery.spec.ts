import type { Generation, Receipt } from "../../src/contracts";
import { campaignServices } from "./campaign-services";
import { expect, test } from "./fixtures";
import { png } from "./pictures";

test("a paid order survives losing the confirmation reply and reloading the editor", async ({
  fresh: app,
  page,
}) => {
  const service = await campaignServices(Buffer.from(png(), "base64"));
  try {
    const ws = await app.workspace("Sample textile studio");
    const call = (op: string, input = {}) => app.call(op, input, ws);
    // Both connection setup and paid dispatch must point at the local fixture.
    const key = "content.provider.higgsfield.base_url";
    await app.call("settings.set", { key, value: service.base });
    expect(await app.call("settings.get", { key })).toBe(service.base);
    const { connection_id } = (await call("connections.start", {
      connector: "higgsfield",
      config: { base_url: service.base },
    })) as { connection_id: string };
    await call("connections.finish", { connection_id, values: { token: service.token } });

    let submitted = 0;
    let lost = false;
    await page.routeWebSocket("**/rpc", (socket) => {
      const server = socket.connectToServer();
      let drop: number | undefined;
      socket.onMessage((raw) => {
        const frame = JSON.parse(String(raw));
        if (frame.op === "content.generate" && ++submitted === 1) drop = frame.id;
        server.send(raw);
      });
      server.onMessage((raw) => {
        const frame = JSON.parse(String(raw));
        if (drop !== undefined && frame.id === drop && frame.ok?.generation?.id) {
          lost = true;
          return;
        }
        socket.send(raw);
      });
    });
    await app.open(page, "/content?view=generations", ws);
    const button = (name: string) => page.getByRole("button", { name, exact: true });
    const form = page.getByRole("dialog", { name: "Make with AI" });
    const prompt = "A woven cloth with three golden stripes";
    await button("Make with AI").click();
    await form.getByRole("textbox", { name: "What to make" }).fill(prompt);
    await button("See the price").click();
    await button("Agree and make it").click();
    await expect.poll(() => lost).toBe(true);
    await page.reload();
    await expect(button("Open results")).toBeVisible({ timeout: 25000 });
    await button("Reuse settings").click();
    await button("See the price").click();
    await expect(form).toContainText("You already ordered this");
    await expect(form.getByRole("button", { name: "Receipt" })).toBeVisible();
    await expect(button("Agree and make it")).toHaveCount(0);
    await button("Check this order").click();
    await button("Review a separate order").click();
    await expect(form).toContainText("can charge you again");
    await button("Cancel").click();

    const orders = (await call("content.generations")) as Generation[];
    expect(orders).toHaveLength(1);
    const receipts = (await call("receipts.list")) as Receipt[];
    expect(receipts.filter((r) => r.tool === "content.generate")).toMatchObject([
      { id: orders[0]!.receipt_id, key: "content-gen:" + orders[0]!.id, attempts: 1, state: "confirmed" },
    ]);
    expect(submitted).toBe(1);
    expect(service.orders).toHaveLength(1);
    expect(await page.evaluate(() => JSON.stringify([localStorage, sessionStorage]))).not.toContain(prompt);
  } finally {
    service.close();
  }
});
