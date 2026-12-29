import type { Agent, Pairing } from "../../src/contracts";
import { test, expect, KEYS } from "./fixtures";

test("owner searches access changes with original names and sees new changes while open", async ({
  fresh,
  page,
}) => {
  await fresh.call("providers.connect", { id: "openai", key: KEYS.good });
  const ws = await fresh.workspace("Sample workshop");
  await fresh.open(page, "/settings/devices", ws);
  const open = page.getByRole("button", { name: "Access history" });
  await open.click();
  const dialog = page.getByRole("dialog", { name: "Access history" });
  await expect(dialog).toContainText("No changes to access yet.");
  const { code } = (await fresh.call("devices.pair_start", {
    name: "Front desk",
    role: "viewer",
    workspaces: [ws],
  })) as Pairing;
  const res = await fetch(fresh.url + "/api/pair", {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ code }),
  });
  expect(res.ok).toBe(true);
  const {
    ok: { device_id: id, token },
  } = (await res.json()) as { ok: { device_id: string; token: string } };
  const items = dialog.getByRole("listitem");
  await expect(items).toHaveCount(1);
  await expect(items.first()).toContainText("Front desk");
  await fresh.call("devices.rename", { id, name: "Reception" });
  await fresh.call("devices.set_role", { id, role: "member" });
  await fresh.call("devices.set_workspaces", { id, every: true });
  await expect(items).toHaveCount(3);
  await expect(items.first()).toContainText("Every workspace");
  await expect(items.nth(1)).toContainText("Viewer");
  await expect(items.nth(1)).toContainText("Member");
  await expect(items.last()).toContainText("Front desk");
  const search = dialog.getByRole("searchbox", { name: "Search access history" });
  await search.fill("front DESK");
  await expect(items).toHaveCount(1);
  await search.fill("workshop");
  await expect(items).toHaveCount(3);
  await dialog.getByRole("combobox", { name: "Type of change" }).click();
  await page.getByRole("option", { name: "Role changed" }).click();
  await expect(items).toHaveCount(1);
  await expect(items.first()).toContainText("Reception");
  await expect(dialog).not.toContainText(code);
  await expect(dialog).not.toContainText(token);
  await page.keyboard.press("Escape");
  await expect(dialog).not.toBeVisible();
  const agent = (await fresh.call("agents.create", { name: "Order desk" }, ws)) as Agent;
  await fresh.call("devices.set_agents", { id, workspace_id: ws, agents: { [agent.id]: "chat" } });
  await fresh.call("devices.set_role", { id, role: "viewer" });
  await fresh.call("agents.update", { id: agent.id, name: "New desk" }, ws);
  await fresh.call("devices.revoke", { id });
  await open.click();
  await expect(items).toHaveCount(7);
  await expect(items.first()).toContainText("Access removed");
  await expect(items.first()).toContainText("Reception");
  await search.fill("ORDER desk");
  await expect(items).toHaveCount(2);
  await expect(items.first()).toContainText("Member → Viewer · Sample workshop");
  await expect(items.first()).toContainText("Order desk · Read chats (previously Read and chat)");
  await expect(items.last()).toContainText("Order desk · Read and chat (previously Manage agent)");
  await expect(dialog).not.toContainText("New desk");
  await expect(dialog).not.toContainText(agent.id);
});
