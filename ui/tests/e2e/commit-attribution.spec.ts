import { expect, KEYS, test } from "./fixtures";

test("Git credit defaults off, can be overridden per agent, and follows the server again", async ({
  fresh,
  page,
}) => {
  await fresh.call("providers.connect", { id: "openai", key: KEYS.good });
  const ws = await fresh.workspace("Fictional bookshop");
  const other = await fresh.workspace("Fictional workshop");
  const { id: agent } = (await fresh.call("agents.create", { name: "Mira" }, ws)) as { id: string };
  const { id: peer } = (await fresh.call("agents.create", { name: "Kiran" }, other)) as { id: string };
  const read = (id?: string, workspace = ws) =>
    fresh.call("agents.commit_attribution", id ? { agent_id: id } : {}, workspace);
  const server = { agent_id: null, default_on: false, choice: "off" };
  const inherited = { agent_id: agent, default_on: false, choice: "default" };
  expect(await read()).toEqual(server);
  expect(await read(agent)).toEqual(inherited);

  await fresh.open(page, "/settings/servers", ws);
  const credit = page.getByRole("region", { name: "Credit Chausar in Git commits" });
  const settings = credit.getByRole("radiogroup", { name: "Default credit on this server" });
  await expect(settings.getByRole("radio", { name: "Off", exact: true })).toBeChecked();
  await settings.getByRole("radio", { name: "On", exact: true }).click();
  await expect.poll(() => read()).toEqual({ ...server, default_on: true, choice: "on" });
  expect(await read(agent)).toEqual({ ...inherited, default_on: true });
  expect(await read(peer, other)).toEqual({ agent_id: peer, default_on: true, choice: "default" });
  await page.reload();
  await expect(settings.getByRole("radio", { name: "On", exact: true })).toBeChecked();

  await fresh.open(page, `/agents/${agent}?tab=preferences`, ws);
  const choices = credit.getByRole("radiogroup", { name: "Credit for this agent" });
  await expect(choices.getByRole("radio", { name: "Server default · On" })).toBeChecked();
  await choices.getByRole("radio", { name: "Off", exact: true }).click();
  await expect.poll(() => read(agent)).toEqual({ agent_id: agent, default_on: true, choice: "off" });
  expect(await read(peer, other)).toEqual({ agent_id: peer, default_on: true, choice: "default" });
  await page.reload();
  await expect(choices.getByRole("radio", { name: "Off", exact: true })).toBeChecked();

  await fresh.open(page, "/settings/servers", ws);
  await settings.getByRole("radio", { name: "Off", exact: true }).click();
  await expect.poll(() => read()).toEqual(server);
  expect(await read(agent)).toEqual({ agent_id: agent, default_on: false, choice: "off" });
  await fresh.open(page, `/agents/${agent}?tab=preferences`, ws);
  await expect(choices.getByRole("radio", { name: "Off", exact: true })).toBeChecked();
  await choices.getByRole("radio", { name: "Server default · Off" }).click();
  await expect.poll(() => read(agent)).toEqual(inherited);
  await page.reload();
  await expect(choices.getByRole("radio", { name: "Server default · Off" })).toBeChecked();

  await fresh.open(page, "/settings/servers", ws);
  await settings.getByRole("radio", { name: "On", exact: true }).click();
  await expect.poll(() => read(agent)).toEqual({ ...inherited, default_on: true });
  await fresh.open(page, `/agents/${agent}?tab=preferences`, ws);
  await expect(choices.getByRole("radio", { name: "Server default · On" })).toBeChecked();
});

test("Git credit choices are available in Hindi and survive reload", async ({ fresh, page }) => {
  await fresh.call("providers.connect", { id: "openai", key: KEYS.good });
  const ws = await fresh.workspace("काल्पनिक दुकान");
  const { id } = (await fresh.call("agents.create", { name: "आशा" }, ws)) as { id: string };
  await page.addInitScript(() => localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi" })));
  await fresh.open(page, "/settings/servers", ws);
  const credit = page.getByRole("region", { name: "Git कमिट में चौसर को श्रेय दें" });
  const settings = credit.getByRole("radiogroup", { name: "इस सर्वर पर श्रेय की डिफ़ॉल्ट सेटिंग" });
  await expect(settings.getByRole("radio", { name: "बंद", exact: true })).toBeChecked();
  await settings.getByRole("radio", { name: "चालू", exact: true }).click();
  await expect
    .poll(() => fresh.call("agents.commit_attribution", {}, ws))
    .toEqual({ agent_id: null, default_on: true, choice: "on" });
  await fresh.open(page, `/agents/${id}?tab=preferences`, ws);
  const choices = credit.getByRole("radiogroup", { name: "इस एजेंट के कमिट में श्रेय" });
  await expect(choices.getByRole("radio", { name: "सर्वर की डिफ़ॉल्ट सेटिंग · चालू" })).toBeChecked();
  await choices.getByRole("radio", { name: "बंद", exact: true }).click();
  await expect
    .poll(() => fresh.call("agents.commit_attribution", { agent_id: id }, ws))
    .toEqual({ agent_id: id, default_on: true, choice: "off" });
  await page.reload();
  await expect(choices.getByRole("radio", { name: "बंद", exact: true })).toBeChecked();
});
