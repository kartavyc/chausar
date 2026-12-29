import { randomUUID } from "node:crypto";
import { readFile } from "node:fs/promises";
import type { Page } from "@playwright/test";
import type { DeviceTeam, Pairing } from "../../src/contracts";
import { expect, KEYS, test } from "./fixtures";

async function download(page: Page, label: string) {
  const file = page.waitForEvent("download");
  await page.getByRole("button", { name: label, exact: true }).click();
  const saved = await file;
  expect(saved.suggestedFilename()).toMatch(/^chausar-team-audit-\d{4}-\d\d-\d\d\.jsonl$/);
  const text = await readFile(await saved.path(), "utf8");
  expect(text.endsWith("\n")).toBe(true);
  const rows = text
    .trimEnd()
    .split("\n")
    .map((line) => JSON.parse(line) as Record<string, unknown>);
  for (const row of rows)
    expect(Object.keys(row).sort()).toEqual(["action", "actor", "at", "seq", "workspace_id"]);
  return rows;
}

test("an owner downloads team metadata and a confirmed member downloads only their own history in Hindi", async ({
  fresh,
  page,
  browser,
}) => {
  await fresh.call("providers.connect", { id: "openai", key: KEYS.good, base_url: fresh.ai.url });
  const independent = await fresh.workspace("Independent office");
  const team = (await fresh.call(
    "devices.team_create",
    {
      id: randomUUID(),
      shared: { name: "Shared workshop" },
      first_name: "Lee",
      first: { name: "Lee personal" },
      second_name: "Uma",
      second: { name: "Uma personal" },
    },
    independent,
  )) as DeviceTeam;
  await fresh.call("conversations.create", { title: "Private discussion" }, team.second_id);
  const invite = (await fresh.call(
    "devices.pair_start",
    {
      name: team.first_name,
      role: "member",
      team_id: team.id,
      workspaces: [team.shared_id, team.first_id],
    },
    team.shared_id,
  )) as Pairing;
  const paired = await page.request.post(fresh.url + "/api/pair", { data: { code: invite.code } });
  expect(paired.ok()).toBe(true);
  const { ok } = (await paired.json()) as { ok: { token: string } };
  const prior = await page.request.post(fresh.url + "/api/op/audit.team_export", {
    headers: { authorization: "Bearer " + ok.token, "x-chausar-workspace": team.shared_id },
    data: {},
  });
  expect(prior.ok()).toBe(true);

  await fresh.open(page, "/settings", team.shared_id);
  await page.getByRole("button", { name: "Privacy and access", exact: true }).click();
  await page.getByRole("link", { name: "Team audit log", exact: true }).click();
  const all = await download(page, "Download audit log");
  expect(all).toContainEqual(
    expect.objectContaining({ action: "conversations.created", workspace_id: team.second_id }),
  );
  expect(all).toContainEqual(
    expect.objectContaining({ action: "audit_log.exported", workspace_id: team.shared_id }),
  );
  expect(JSON.stringify(all)).not.toContain(independent);
  expect(JSON.stringify(all)).not.toContain("Private discussion");

  const context = await browser.newContext({ viewport: { width: 390, height: 844 } });
  try {
    const member = await context.newPage();
    await member.addInitScript(
      ([host, ws]) => {
        localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi" }));
        localStorage.setItem("chausar.workspace", JSON.stringify({ [host]: ws }));
        sessionStorage.setItem("chausar.window-workspace." + host, ws);
      },
      [new URL(fresh.url).host, team.shared_id] as const,
    );
    await member.goto(fresh.url + "/settings/team-audit#token=" + ok.token);
    const mine = await download(member, "ऑडिट लॉग डाउनलोड करें");
    expect(mine).toContainEqual(
      expect.objectContaining({ action: "audit_log.exported", workspace_id: team.shared_id }),
    );
    expect(new Set(mine.map((row) => row.actor)).size).toBe(1);
    expect(mine[0]?.actor).toMatch(/^person:/);
    expect(JSON.stringify(mine)).not.toContain(team.second_id);
  } finally {
    await context.close();
  }
});
