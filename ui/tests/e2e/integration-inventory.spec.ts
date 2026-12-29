import { randomUUID } from "node:crypto";
import { join } from "node:path";
import { DatabaseSync } from "node:sqlite";
import type { DeviceTeam, Pairing } from "../../src/contracts";
import { expect, KEYS, test, type Stage } from "./fixtures";

const path = "/settings/integration-inventory";

async function seedTeam(app: Stage) {
  await app.call("providers.connect", { id: "openai", key: KEYS.good, base_url: app.ai.url });
  const workspace = await app.workspace("Independent workshop");
  const team = (await app.call(
    "devices.team_create",
    {
      id: randomUUID(),
      shared: { name: "Workshop shared" },
      first_name: "Fictional member one",
      first: { name: "Workshop personal one" },
      second_name: "Fictional member two",
      second: { name: "Workshop personal two" },
    },
    workspace,
  )) as DeviceTeam;
  const db = new DatabaseSync(join(app.home, "chausar.sqlite"));
  try {
    db.exec("PRAGMA busy_timeout = 4000");
    const insert = db.prepare(
      `INSERT INTO connections(id,workspace_id,connector,label,method,state,scopes,config,created_at,updated_at)
       VALUES(?,?,?,'Synthetic private account','api_key','ready','[]','{}',0,0)`,
    );
    for (const [ws, connector] of [
      [team.shared_id, "gmail"],
      [team.first_id, "gmail"],
      [team.first_id, "gmail"],
      [team.second_id, "gmail"],
      [team.second_id, "unknown-private-app"],
      [workspace, "slack"],
    ] as const) {
      insert.run(randomUUID(), ws, connector);
    }
  } finally {
    db.close();
  }
  return { team, workspace };
}

test("the owner can open the team inventory in English and Hindi", async ({ fresh, page, browser }) => {
  const { team, workspace } = await seedTeam(fresh);
  await fresh.open(page, "/settings", team.shared_id);
  await page.getByRole("button", { name: "Work and apps", exact: true }).click();
  await page.getByRole("link", { name: "Integration inventory", exact: true }).click();
  const inventory = page.getByRole("region", { name: "Integration inventory", exact: true });
  const table = inventory.getByRole("table", { name: "Integrations by provider" });
  const gmail = table.getByRole("row", { name: /Gmail/ });
  await expect(gmail.getByRole("cell")).toHaveText(["2", "1"]);
  await expect(table.getByRole("row", { name: /Other apps/ }).getByRole("cell")).toHaveText(["1", "0"]);
  await expect(inventory).not.toContainText(
    /Fictional member|Workshop personal|Synthetic private account|unknown-private-app|Slack/,
  );

  const hindi = await browser.newContext({ viewport: { width: 390, height: 844 } });
  try {
    const personal = await hindi.newPage();
    await personal.addInitScript(() =>
      localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi" })),
    );
    await fresh.open(personal, "/settings", team.first_id);
    await personal.getByRole("button", { name: "काम और ऐप", exact: true }).click();
    await personal.getByRole("link", { name: "इंटीग्रेशन का ब्योरा", exact: true }).click();
    const table = personal.getByRole("table", { name: "सेवा के हिसाब से इंटीग्रेशन" });
    await expect(table.getByRole("columnheader", { name: "इंटीग्रेशन वाले सदस्य" })).toBeVisible();
    await expect(table.getByRole("row", { name: /Gmail/ }).getByRole("cell")).toHaveText(["2", "1"]);
    await expect(table.getByRole("row", { name: /अन्य ऐप/ })).toBeVisible();
  } finally {
    await hindi.close();
  }

  const independent = await browser.newContext();
  try {
    const standalone = await independent.newPage();
    await fresh.open(standalone, path, workspace);
    await expect(
      standalone.getByText("Open a workspace in a saved team to see its integration counts."),
    ).toBeVisible();
    await expect(standalone.getByRole("table", { name: "Integrations by provider" })).toHaveCount(0);
  } finally {
    await independent.close();
  }
});

test("a paired member cannot open the inventory through Settings or its operation", async ({
  fresh,
  page,
}) => {
  const { team } = await seedTeam(fresh);
  const { code } = (await fresh.call("devices.pair_start", {
    name: "Fictional team device",
    role: "member",
    workspaces: [team.shared_id],
  })) as Pairing;
  const paired = await page.request.post(fresh.url + "/api/pair", { data: { code } });
  expect(paired.ok()).toBe(true);
  const { ok } = (await paired.json()) as { ok: { token: string } };
  await page.goto(fresh.url + path + "#token=" + ok.token);
  const search = page.getByRole("searchbox", { name: "Search settings" });
  await expect(search).toBeVisible();
  await expect(page.getByRole("link", { name: "Integration inventory" })).toHaveCount(0);
  await search.fill("Integration inventory");
  await expect(page.getByText("No matching settings")).toBeVisible();
  await expect(page.getByRole("region", { name: "Integration inventory" })).toHaveCount(0);

  const reply = await page.request.post(fresh.url + "/api/op/connections.inventory", {
    headers: { authorization: "Bearer " + ok.token, "x-chausar-workspace": team.shared_id },
    data: {},
  });
  expect(reply.ok()).toBe(false);
  expect(await reply.json()).toMatchObject({ error: { code: "denied" } });
});
