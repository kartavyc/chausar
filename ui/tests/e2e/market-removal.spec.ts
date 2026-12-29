import type { MarketDetail, MarketInstalled } from "../../src/contracts";
import { expect, test } from "./fixtures";

test("a dependency added after the final read stops a Hindi removal before the skill is deleted", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("Workshop");
  async function install(kind: string, id: string) {
    const detail = (await app.call("market.get", { kind, id }, ws)) as MarketDetail;
    return (await app.call("market.install", { kind, id, content: detail.content }, ws)) as MarketInstalled;
  }
  const skill = await install("skill", "payment-reminder");
  const requests: unknown[] = [];
  let release: (() => void) | undefined;
  // Delay only the submitted request, after the UI's recheck. Every reply comes from the engine.
  await page.routeWebSocket("**/rpc", (client) => {
    const host = client.connectToServer();
    client.onMessage((raw) => {
      const frame = JSON.parse(String(raw));
      if (frame.op === "market.remove") {
        requests.push(frame.input);
        release = () => host.send(raw);
      } else host.send(raw);
    });
    host.onMessage((raw) => {
      if (!JSON.parse(String(raw)).event) client.send(raw);
    });
  });
  await page.setViewportSize({ width: 390, height: 780 });
  await page.addInitScript(() => {
    localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi" }));
  });
  await app.open(page, "/market?view=installed", ws);
  await page.getByRole("button", { name: "भुगतान की याद", exact: true }).click();
  const panel = page.getByRole("dialog", { name: "विवरण" });
  await panel.getByRole("button", { name: "हटाएँ", exact: true }).click();
  const review = page.getByRole("dialog", { name: "भुगतान की याद हटाएँ?" });
  const remove = review.getByRole("button", { name: "हटाएँ", exact: true });
  await remove.click();
  await expect.poll(() => requests.length).toBe(1);
  expect(skill.removal?.revision).toBeTruthy();
  expect(requests[0]).toEqual({
    installation: skill.installation,
    expected_revision: skill.removal?.revision,
  });
  const bookkeeper = await install("agent", "bookkeeper");
  release!();
  await expect(review.getByRole("alert")).toContainText("यह इंस्टॉलेशन बदल गया है");
  await expect(remove).toHaveCount(0);
  expect(await app.call("skills.get", { id: skill.items[0]!.id }, ws)).toMatchObject({ state: "active" });
  expect(await app.call("agents.get", { id: bookkeeper.items[0]!.id }, ws)).toMatchObject({
    skills: [skill.items[0]!.id],
  });
  expect(requests).toHaveLength(1);
});
