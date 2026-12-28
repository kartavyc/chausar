import type { Agent, Pairing } from "../../src/contracts";
import { expect, KEYS, test } from "./fixtures";
import { caller } from "./seed";

const path = "/settings/servers?show=agent-limit";

test("the desktop owner can lower and reset the cross-workspace limit", async ({ fresh, page }) => {
  await fresh.call("providers.connect", { id: "openai", key: KEYS.good, base_url: fresh.ai.url });
  const ws = await fresh.workspace("Book shop");
  const other = await fresh.workspace("Garden shop");
  await fresh.call("agents.create", { name: "Garden helper" }, other);
  const initial = (await fresh.call("agents.server_limit")) as { agent_count: number };
  await fresh.open(page, path, ws);
  const editor = page.getByRole("region", { name: "Agents on this server" });
  const maximum = editor.getByRole("spinbutton", { name: "Maximum agents" });
  const save = editor.getByRole("button", { name: "Save limit" });
  await expect(editor).toContainText(`${initial.agent_count} of 100 agent places in use`);
  await maximum.fill("501");
  await expect(save).toBeDisabled();
  await maximum.fill("1");
  await save.click();
  await expect(editor).toContainText(`${initial.agent_count} of 1 agent places in use`);
  const gardeners = (await fresh.call("agents.list", {}, other)) as Agent[];
  expect(gardeners.map((agent) => agent.name)).toContain("Garden helper");

  await page.getByRole("link", { name: "Agents", exact: true }).click();
  await page.getByRole("button", { name: "New agent", exact: true }).click();
  await page.getByRole("dialog").getByText("Researcher", { exact: true }).click();
  const review = page.getByRole("dialog", { name: "Check and add" });
  await review.getByRole("button", { name: "Add Researcher" }).click();
  await expect(review).toContainText("This server has reached its agent limit.");

  await fresh.kill();
  await fresh.restart();
  await fresh.open(page, path, ws);
  await expect(maximum).toHaveValue("1");
  await editor.getByRole("button", { name: "Reset to default (100)" }).click();
  await expect(maximum).toHaveValue("100");
  await fresh.call("agents.create", { name: "More help" }, other);
  await expect(editor).toContainText(`${initial.agent_count + 1} of 100 agent places in use`);
});

test("Hindi server settings show the limit only to the owner", async ({ fresh, page, browser }) => {
  await fresh.call("providers.connect", { id: "openai", key: KEYS.good, base_url: fresh.ai.url });
  const ws = await fresh.workspace("पुस्तक की दुकान");
  await page.addInitScript(() => localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi" })));
  await fresh.open(page, path, ws);
  const editor = page.getByRole("region", { name: "इस सर्वर पर एजेंट" });
  await expect(editor.getByRole("spinbutton", { name: "एजेंटों की अधिकतम संख्या" })).toHaveValue("100");

  const { code } = (await fresh.call("devices.pair_start", {
    name: "Helper",
    role: "member",
    workspaces: [ws],
  })) as Pairing;
  const response = await fetch(fresh.url + "/api/pair", {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ code }),
  });
  const { ok } = (await response.json()) as { ok: { token: string } };
  const memberCall = caller(fresh.url, ok.token);
  await expect(memberCall("agents.server_limit", {}, ws)).rejects.toThrow();
  await expect(memberCall("agents.set_server_limit", { limit: 500 }, ws)).rejects.toThrow();
  const member = await browser.newContext();
  try {
    const screen = await member.newPage();
    await screen.goto(fresh.url + path + "#token=" + ok.token);
    await expect(screen.getByRole("alert")).toContainText("unavailable here");
    await expect(screen.getByRole("heading", { name: "Agents on this server" })).toHaveCount(0);
  } finally {
    await member.close();
  }
});
