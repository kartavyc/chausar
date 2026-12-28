import { expect, KEYS, test } from "./fixtures";

test("the owner can set a server default and independent agent overrides", async ({ fresh, page }) => {
  await fresh.call("providers.connect", { id: "openai", key: KEYS.good, base_url: fresh.ai.url });
  const ws = await fresh.workspace("Fictional bookshop");
  const other = await fresh.workspace("Fictional workshop");
  const { id: agent } = (await fresh.call("agents.create", { name: "Mira" }, ws)) as { id: string };
  const { id: peer } = (await fresh.call("agents.create", { name: "Kiran" }, other)) as { id: string };
  const read = (id?: string, workspace = ws) =>
    fresh.call("agents.agent_started_chats", id ? { agent_id: id } : {}, workspace);
  const region = page.getByRole("region", { name: "Agent-started chats" });
  const defaults = region.getByRole("radiogroup", { name: "Fresh chats by default on this server" });
  const choices = region.getByRole("radiogroup", { name: "Fresh chats for this agent" });

  await fresh.open(page, "/settings/servers", ws);
  await expect(defaults.getByRole("radio", { name: "Off", exact: true })).toBeChecked();
  expect(await read()).toMatchObject({ agent_id: null, default_on: false, choice: "off" });
  await defaults.getByRole("radio", { name: "On", exact: true }).click();
  await expect.poll(() => read()).toMatchObject({ agent_id: null, default_on: true, choice: "on" });
  expect(await read(peer, other)).toMatchObject({ agent_id: peer, default_on: true, choice: "default" });
  await page.reload();
  await expect(defaults.getByRole("radio", { name: "On", exact: true })).toBeChecked();

  await fresh.open(page, `/agents/${agent}?tab=preferences`, ws);
  await expect(choices.getByRole("radio", { name: "Server default · On" })).toBeChecked();
  await choices.getByRole("radio", { name: "Off", exact: true }).click();
  await expect.poll(() => read(agent)).toMatchObject({ agent_id: agent, default_on: true, choice: "off" });
  await page.reload();
  await expect(choices.getByRole("radio", { name: "Off", exact: true })).toBeChecked();

  await fresh.open(page, "/settings/servers", ws);
  await defaults.getByRole("radio", { name: "Off", exact: true }).click();
  await expect.poll(() => read()).toMatchObject({ default_on: false, choice: "off" });
  expect(await read(agent)).toMatchObject({ agent_id: agent, default_on: false, choice: "off" });
  expect(await read(peer, other)).toMatchObject({ agent_id: peer, default_on: false, choice: "default" });
  await fresh.open(page, `/agents/${agent}?tab=preferences`, ws);
  await expect(choices.getByRole("radio", { name: "Off", exact: true })).toBeChecked();
  await choices.getByRole("radio", { name: "On", exact: true }).click();
  await expect.poll(() => read(agent)).toMatchObject({ agent_id: agent, default_on: false, choice: "on" });
  await page.reload();
  await expect(choices.getByRole("radio", { name: "On", exact: true })).toBeChecked();
  await choices.getByRole("radio", { name: "Server default · Off" }).click();
  await expect
    .poll(() => read(agent))
    .toMatchObject({ agent_id: agent, default_on: false, choice: "default" });
  await page.reload();
  await expect(choices.getByRole("radio", { name: "Server default · Off" })).toBeChecked();

  await fresh.open(page, "/settings/servers", ws);
  await defaults.getByRole("radio", { name: "On", exact: true }).click();
  await expect
    .poll(() => read(agent))
    .toMatchObject({ agent_id: agent, default_on: true, choice: "default" });
  await fresh.open(page, `/agents/${agent}?tab=preferences`, ws);
  await expect(choices.getByRole("radio", { name: "Server default · On" })).toBeChecked();
});

test("Hindi choices persist and show the inherited server setting", async ({ fresh, page }) => {
  await fresh.call("providers.connect", { id: "openai", key: KEYS.good, base_url: fresh.ai.url });
  const ws = await fresh.workspace("काल्पनिक दुकान");
  const { id } = (await fresh.call("agents.create", { name: "आशा" }, ws)) as { id: string };
  await page.addInitScript(() => localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi" })));
  await fresh.open(page, "/settings/servers", ws);
  const region = page.getByRole("region", { name: "एजेंट की शुरू की हुई चैट" });
  const defaults = region.getByRole("radiogroup", { name: "इस सर्वर पर नई चैट की डिफ़ॉल्ट सेटिंग" });
  await expect(defaults.getByRole("radio", { name: "बंद", exact: true })).toBeChecked();
  await defaults.getByRole("radio", { name: "चालू", exact: true }).click();
  await expect
    .poll(() => fresh.call("agents.agent_started_chats", {}, ws))
    .toMatchObject({
      agent_id: null,
      default_on: true,
      choice: "on",
    });
  await page.reload();
  await expect(defaults.getByRole("radio", { name: "चालू", exact: true })).toBeChecked();
  await fresh.open(page, `/agents/${id}?tab=preferences`, ws);
  const choices = region.getByRole("radiogroup", { name: "इस एजेंट के लिए नई चैट" });
  await expect(choices.getByRole("radio", { name: "सर्वर की डिफ़ॉल्ट सेटिंग · चालू" })).toBeChecked();
  await choices.getByRole("radio", { name: "बंद", exact: true }).click();
  await expect
    .poll(() => fresh.call("agents.agent_started_chats", { agent_id: id }, ws))
    .toMatchObject({
      agent_id: id,
      default_on: true,
      choice: "off",
    });
  await page.reload();
  await expect(choices.getByRole("radio", { name: "बंद", exact: true })).toBeChecked();
});
