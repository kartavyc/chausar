import type { Pairing } from "../../src/contracts";
import { expect, KEYS, test } from "./fixtures";

test("the owner opts into browsing memory on one server and can turn it off in Hindi", async ({
  fresh,
  second,
  page,
}) => {
  const workspace = await fresh.workspace("Paper studio");
  await fresh.call("providers.connect", { id: "openai", key: KEYS.good });
  const key = "browser.memory";
  const read = () => fresh.call("settings.get", { key });
  await fresh.open(page, "/settings/browser", workspace);
  const memory = page.getByRole("switch", { name: /^Browsing memory/ });
  await expect(memory).toBeVisible();
  await expect(memory).not.toBeChecked();
  expect(await read()).toBeNull();
  await memory.press("Space");
  await expect(memory).toBeChecked();
  expect(await read()).toBe(true);
  expect(await second.call("settings.get", { key })).toBeNull();

  await page.addInitScript(() => localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi" })));
  await page.reload();
  const hindi = page.getByRole("switch", { name: /^खोली गई साइटें याद रखें/ });
  await expect(hindi).toBeChecked();
  await hindi.click();
  await expect(hindi).not.toBeChecked();
  expect(await read()).toBe(false);

  // A second owner session can change the setting while this panel stays open.
  await fresh.call("settings.set", { key, value: true });
  await expect(hindi).toBeChecked();
  await fresh.call("settings.set", { key, value: false });
  await expect(hindi).not.toBeChecked();
});

test("a paired member cannot enable browsing memory from settings or a direct call", async ({
  app,
  page,
}) => {
  const workspace = await app.workspace("Paper team");
  const { code } = (await app.call("devices.pair_start", {
    name: "Team tablet",
    role: "member",
    workspaces: [workspace],
  })) as Pairing;
  const paired = await page.request.post(app.url + "/api/pair", { data: { code } });
  const { ok } = (await paired.json()) as { ok: { token: string } };
  await page.goto(app.url + "/settings/browser?show=browser-language#token=" + ok.token);
  await expect(page.getByRole("alert")).toContainText("unavailable here");
  await expect(page.getByRole("switch", { name: /^Browsing memory/ })).toHaveCount(0);
  const denied = await page.request.post(app.url + "/api/op/settings.set", {
    headers: { authorization: "Bearer " + ok.token, "x-chausar-workspace": workspace },
    data: { key: "browser.memory", value: true },
  });
  expect(denied.status()).toBe(403);
  expect(await app.call("settings.get", { key: "browser.memory" })).toBeNull();
});
