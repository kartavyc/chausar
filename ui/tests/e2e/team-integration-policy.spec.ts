import { randomUUID } from "node:crypto";
import type { DeviceTeam, McpServer, Pairing } from "../../src/contracts";
import { expect, KEYS, test } from "./fixtures";

const path = "/settings/team-integration-policy";

test("saved-team owners can pause and restore personal integrations in English and Hindi", async ({
  fresh,
  page,
  browser,
}) => {
  await fresh.call("providers.connect", { id: "openai", key: KEYS.good, base_url: fresh.ai.url });
  const local = await fresh.workspace("Independent studio");
  const team = (await fresh.call(
    "devices.team_create",
    {
      id: randomUUID(),
      shared: { name: "Workshop shared" },
      first_name: "Fictional person one",
      first: { name: "Workshop personal one" },
      second_name: "Fictional person two",
      second: { name: "Workshop personal two" },
    },
    local,
  )) as DeviceTeam;
  const serverInput = {
    name: "Fictional tool server",
    transport: { kind: "http", url: "https://tools.example.test/mcp" },
  };
  const server = (await fresh.call("mcp.add", serverInput, team.first_id)) as McpServer;

  await fresh.open(page, "/settings", team.shared_id);
  await page.getByRole("button", { name: "Privacy and access", exact: true }).click();
  await page.getByRole("link", { name: "Team integration settings", exact: true }).click();
  const control = page.getByRole("switch", { name: "Allow personal integrations" });
  await expect(control).toBeChecked();
  await control.click();
  await expect(control).not.toBeChecked();
  await expect(
    fresh.call("mcp.set_enabled", { id: server.id, enabled: true }, team.first_id),
  ).rejects.toThrow(/Personal integrations are switched off/);
  await expect(fresh.call("mcp.add", serverInput, team.second_id)).rejects.toThrow(
    /Personal integrations are switched off/,
  );
  await expect(fresh.call("mcp.add", serverInput, local)).resolves.toMatchObject({
    title: server.title,
  });

  const hindi = await browser.newContext({ viewport: { width: 390, height: 844 } });
  try {
    const translated = await hindi.newPage();
    await translated.addInitScript(() =>
      localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi" })),
    );
    await fresh.open(translated, path, team.second_id);
    const allow = translated.getByRole("switch", { name: "निजी इंटीग्रेशन की अनुमति दें" });
    await expect(
      translated.getByRole("region", { name: "टीम के इंटीग्रेशन की सेटिंग", exact: true }),
    ).toBeVisible();
    await expect(allow).not.toBeChecked();
    await allow.click();
    await expect(allow).toBeChecked();
  } finally {
    await hindi.close();
  }
  await expect(fresh.call("mcp.list", {}, team.first_id)).resolves.toMatchObject([
    { id: server.id, enabled: server.enabled, transport: server.transport, restricted: false },
  ]);

  const { code } = (await fresh.call(
    "devices.pair_start",
    { name: "Workshop member", role: "member", workspaces: [team.shared_id] },
    team.shared_id,
  )) as Pairing;
  const paired = await page.request.post(fresh.url + "/api/pair", { data: { code } });
  expect(paired.ok()).toBe(true);
  const { ok } = (await paired.json()) as { ok: { token: string } };
  const member = await browser.newContext();
  try {
    const memberPage = await member.newPage();
    await memberPage.goto(fresh.url + path + "#token=" + ok.token);
    await expect(memberPage.getByRole("searchbox", { name: "Search settings" })).toBeVisible();
    await expect(memberPage.getByRole("switch", { name: "Allow personal integrations" })).toHaveCount(0);
    const headers = { authorization: "Bearer " + ok.token, "x-chausar-workspace": team.shared_id };
    const op = "devices.set_team_integration_policy";
    const input = { team_id: team.id, allow_personal_integrations: false };
    for (const [name, data] of [
      [op, input],
      ["tools.call", { name: op, input }],
    ] as const) {
      const reply = await memberPage.request.post(fresh.url + "/api/op/" + name, { headers, data });
      expect(await reply.json()).toMatchObject({ error: { code: "denied" } });
    }
  } finally {
    await member.close();
  }
});
