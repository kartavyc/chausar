import { expect, test } from "./fixtures";
import { standIn } from "../look/connect-seed";
import type { ThreadRow } from "../../src/contracts";

test("a reply reminder stays on Home, a scheduled send can be cancelled, and drafts stay with their recipients", async ({
  page,
  app,
}, info) => {
  const ws = await app.workspace("Replies desk");
  const fake = await standIn();
  try {
    const call = (op: string, input: unknown = {}) => app.call(op, input, ws);
    const step = (await call("connections.start", {
      connector: "telegram",
      label: "Workshop bookings",
      config: { base_url: fake.url, long_poll_seconds: 0, poll_seconds: 2, timeout_seconds: 2 },
    })) as { connection_id: string };
    await call("connections.finish", { connection_id: step.connection_id, values: { token: "123:t" } });
    const conversations = () => call("inbox.threads") as Promise<ThreadRow[]>;
    await expect.poll(async () => (await conversations()).length).toBe(3);
    const meera = (await conversations()).find((t) => t.person_name === "Meera Iyer")!;
    await app.open(page, "/inbox", ws);
    const search = page.getByRole("searchbox", { name: "Search conversations" });
    const button = (name: string) => page.getByRole("button", { name, exact: true });
    await search.fill("UPI");
    await expect(page.getByText("Meera Iyer", { exact: true })).toBeVisible();
    await expect(page.getByText("रोहन शर्मा", { exact: true })).toHaveCount(0);
    await search.fill("");
    await button("Newest first").click();
    await expect(button("Oldest first")).toBeVisible();
    const reply = page.getByRole("textbox", { name: "Reply", exact: true });
    await page.getByText("Meera Iyer", { exact: true }).first().click();
    await reply.fill("Only for Meera");
    await page.getByText("रोहन शर्मा", { exact: true }).first().click();
    await expect(reply).toHaveValue("");
    await reply.fill("Only for Rohan");
    await page.getByText("Meera Iyer", { exact: true }).first().click();
    await expect(reply).toHaveValue("Only for Meera");
    await button("Send").click();
    await button("Remind us").click();
    const dialog = page.getByRole("dialog");
    await expect(dialog).toContainText("sends nothing");
    await dialog.locator("input[type=datetime-local]").fill("2020-01-01T10:00");
    await expect(button("Set reminder")).toHaveAttribute("aria-disabled", "true");
    await button("Cancel").click();
    await button("Remind us").click();
    await button("Set reminder").click();
    await expect(button("Remove reminder")).toBeVisible();
    await page.reload();
    await button("Schedule follow-up").click();
    await expect(dialog).toContainText("Workshop bookings");
    await dialog.getByRole("textbox", { name: "Message to send" }).fill("Is Friday at ten still convenient?");
    await page.screenshot({ path: info.outputPath("schedule.png"), animations: "disabled" });
    await button("Schedule message").click();
    await expect(button("Cancel follow-up")).toBeVisible();
    await button("Cancel follow-up").click();
    await expect(button("Schedule follow-up")).toBeVisible();
    await page.setViewportSize({ width: 390, height: 844 });
    await button("Change reminder").click();
    await expect(dialog).toBeVisible();
    expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBeTruthy();
    await page.screenshot({ path: info.outputPath("reminder.png"), animations: "disabled" });
    await button("Cancel").click();
    const due = (await conversations()).find((t) => t.id === meera.id)!.remind_at!;
    await page.clock.setFixedTime(new Date(due + 60_000));
    await page.setViewportSize({ width: 1360, height: 900 });
    await app.open(page, "/", ws);
    const home = page.getByRole("region", { name: "Still waiting for a reply" });
    await expect(home).toContainText("Meera Iyer");
    await home.scrollIntoViewIfNeeded();
    await page.screenshot({ path: info.outputPath("reply-watch.png"), animations: "disabled" });
    await home.getByText("Meera Iyer").click();
    await button("Remove reminder").click();
    await expect(button("Remind us")).toBeVisible();
    expect(fake.sent).toHaveLength(1);
  } finally {
    fake.server.close();
  }
});
