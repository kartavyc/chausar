import { DatabaseSync } from "node:sqlite";
import { join } from "node:path";
import type { Agent, DeviceCustomRoles, Pairing, Role } from "../../src/contracts";
import { test, expect, KEYS, type Stage } from "./fixtures";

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
  await expect(items.nth(1)).toContainText(
    "Sample workshop · Chausar · Manage agent (previously Read chats)",
  );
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

async function paired(app: Stage, ws: string, name: string, role: Role = "member") {
  const { code } = (await app.call(
    "devices.pair_start",
    {
      role,
      name,
      workspaces: role === "owner" ? [] : [ws],
    },
    ws,
  )) as Pairing;
  const response = await fetch(app.url + "/api/pair", {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ code }),
  });
  expect(response.ok).toBe(true);
  const { ok } = (await response.json()) as { ok: { device_id: string; token: string } };
  return ok;
}

test("inspect one namesake, find the renamed pairing, and keep its role history after removal and restart", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("Pine shop");
  const { device_id: id } = await paired(app, ws, "Counter");
  await paired(app, ws, "Counter");
  const { id: agent } = (await app.call("agents.create", { name: "Returns" }, ws)) as Agent;
  const agents = { [agent]: "chat" };
  await app.call("devices.save_custom_role", { workspace_id: ws, name: "Afternoon shift", agents }, ws);
  const roles = async () =>
    ((await app.call("devices.custom_roles", { workspace_id: ws }, ws)) as DeviceCustomRoles).roles;
  await app.call(
    "devices.apply_custom_roles",
    { workspace_id: ws, device_id: id, roles: await roles(), reviewed_agents: agents },
    ws,
  );
  await app.call(
    "devices.save_custom_role",
    { workspace_id: ws, name: "Weekend shift", agents, review: (await roles())[0] },
    ws,
  );
  await app.call("devices.rename", { id, name: "Back counter" });
  await app.open(page, "/settings/devices", ws);
  const open = page.getByRole("button", { name: "Access history" });
  const dialog = page.getByRole("dialog", { name: "Access history" });
  const items = dialog.getByRole("listitem");
  await open.click();
  await expect(items).toHaveCount(4);
  await expect(items.first()).toContainText("Afternoon shift → Weekend shift");
  await expect(items.first()).toContainText("Access to existing agents stayed the same.");
  await dialog.getByRole("combobox").click();
  await page.getByRole("option", { name: "Custom roles changed" }).click();
  await expect(items).toHaveCount(2);
  await expect(items.last()).toContainText("Returns · Read and chat (previously Manage agent)");
  await items.last().getByText("Device details").click();
  await items.last().getByRole("button", { name: "Only this device" }).click();
  await expect(items).toHaveCount(3);
  await expect(items.last()).toContainText("Device joined");
  await items.last().getByText("Device details").click();
  await expect(items.last()).toContainText("Now · Back counter · Member");
  await items.last().getByRole("button", { name: "Find this device" }).click();
  await expect(page.getByRole("button", { name: "Change Back counter", exact: true })).toBeFocused();
  await app.call("devices.revoke", { id });
  await app.kill();
  await app.restart();
  await page.reload();
  await open.click();
  await expect(items).toHaveCount(5);
  await items.first().getByText("Device details").click();
  await expect(items.first()).toContainText("This device is no longer paired.");
  await expect(items.first().getByRole("button", { name: "Find this device" })).toHaveCount(0);
  await items.first().getByRole("button", { name: "Only this device" }).click();
  await expect(items).toHaveCount(4);
  await expect(items.nth(1)).toContainText("Afternoon shift → Weekend shift");
  await dialog.getByRole("button", { name: "Show all devices" }).click();
  await expect(items).toHaveCount(5);
});

test("the Hindi view explains old entries without guessing an identity or room, newest 500 first", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("दुकान");
  await page.addInitScript(() => localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi" })));
  await app.open(page, "/settings/devices", ws);
  const open = page.getByRole("button", { name: "ऐक्सेस का इतिहास" });
  await open.click();
  const dialog = page.getByRole("dialog", { name: "ऐक्सेस का इतिहास" });
  await expect(dialog).toContainText("ऐक्सेस में अभी तक कोई बदलाव नहीं हुआ।");
  await page.keyboard.press("Escape");
  const db = new DatabaseSync(join(app.home, "chausar.sqlite"));
  try {
    db.exec(`PRAGMA busy_timeout=4000;
      WITH RECURSIVE old(n) AS (VALUES(1) UNION ALL SELECT n+1 FROM old WHERE n<501)
      INSERT INTO device_access_history(at,kind,device,granted)
      SELECT 1700000000000,'agents','पुराना ' || n,'{"role":"viewer","rooms":["Uncertain room"]}' FROM old;`);
  } finally {
    db.close();
  }
  await paired(app, ws, "काउंटर");
  await open.click();
  const rows = dialog.getByRole("listitem");
  await expect(rows).toHaveCount(25);
  await expect(dialog).toContainText("कुल 500 में से बदलाव 1 से 25 तक");
  await expect(rows.first()).toContainText("डिवाइस जुड़ा");
  await expect(rows.nth(1)).toContainText("पुराना 501");
  await expect(rows.last()).toContainText("पुराना 478");
  const older = dialog.getByRole("button", { name: "पुराने बदलाव" });
  await older.press("Enter");
  await expect(older).toBeFocused();
  await expect(rows.first()).toContainText("पुराना 477");
  await expect(rows.last()).toContainText("पुराना 453");
  await dialog.getByRole("button", { name: "नए बदलाव" }).press("Space");
  await expect(rows.nth(1)).toContainText("पुराना 501");
  await dialog.getByRole("searchbox").fill("पुराना 3");
  await expect(dialog).toContainText("कुल 111 में से बदलाव 1 से 25 तक");
  for (let i = 0; i < 4; i++) await older.press("Enter");
  await expect(rows.last()).toContainText("पुराना 3");
  await dialog.getByRole("searchbox").fill("");
  await older.press("Enter");
  await paired(app, ws, "नई मेज़");
  await expect(dialog).toContainText("कुल 500 में से बदलाव 27 से 51 तक");
  await expect(rows.first()).toContainText("पुराना 477");
  await expect(rows.last()).toContainText("पुराना 453");
  await dialog.getByRole("combobox", { name: "बदलाव का प्रकार" }).click();
  await page.getByRole("option", { name: "एजेंट का ऐक्सेस बदला" }).click();
  await dialog.getByRole("searchbox").fill("पुराना 501");
  await expect(rows).toHaveCount(1);
  await expect(rows).toContainText("दर्ज नहीं हुई थी");
  await expect(rows).not.toContainText("Uncertain room");
  await expect(rows.getByText("डिवाइस की जानकारी")).toHaveCount(0);
  await dialog.getByRole("searchbox").fill("काउंटर");
  await expect(dialog).toContainText("इस खोज से कोई बदलाव मेल नहीं खाता।");
});

test("late owner replies cannot reopen a closed view or replace a newer access change", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("Quiet workshop");
  const { device_id: id } = await paired(app, ws, "Counter");
  let hold = true;
  const late: (() => void)[] = [];
  await page.routeWebSocket("**/rpc", (socket) => {
    const server = socket.connectToServer();
    const reads = new Set<number>();
    socket.onMessage((message) => {
      const frame = JSON.parse(String(message));
      if (frame.op === "devices.history" && hold) reads.add(frame.id);
      server.send(message);
    });
    server.onMessage((message) => {
      if (reads.delete(JSON.parse(String(message)).id)) late.push(() => socket.send(message));
      else socket.send(message);
    });
  });
  await app.open(page, "/settings/devices", ws);
  const open = page.getByRole("button", { name: "Access history" });
  const dialog = page.getByRole("dialog", { name: "Access history" });
  await open.click();
  await expect.poll(() => late.length).toBe(1);
  await page.keyboard.press("Escape");
  late[0]!();
  await expect(dialog).toHaveCount(0);
  await open.click();
  await expect.poll(() => late.length).toBe(2);
  hold = false;
  await app.call("devices.set_role", { id, role: "viewer" });
  await expect(dialog).toContainText("Role changed");
  late[1]!();
  await dialog.getByRole("searchbox").fill("role changed");
  await expect(dialog.getByRole("listitem")).toHaveCount(1);
  await expect(dialog).toContainText("Viewer");
});

test("an open paired owner view disappears after downgrade and stays gone on reload", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("Shared room");
  await paired(app, await app.workspace("Other shop"), "Other private device");
  const { device_id: id, token } = await paired(app, ws, "Owner tablet", "owner");
  await page.goto(app.url + "/#token=" + token);
  await expect(page.getByRole("navigation", { name: "Main" })).toBeVisible();
  await page.goto(app.url + "/settings/devices");
  const open = page.getByRole("button", { name: "Access history" });
  await open.click();
  const dialog = page.getByRole("dialog", { name: "Access history" });
  await expect(dialog).toContainText("Other private device");
  await app.call("devices.set_role", { id, role: "viewer", workspaces: [ws] });
  await expect(dialog).toHaveCount(0);
  await expect(open).toHaveCount(0);
  await page.reload();
  await expect(page.getByRole("navigation", { name: "Main" })).toBeVisible();
  await expect(open).toHaveCount(0);
  await expect(page.locator("body")).not.toContainText("Other private device");
  const read = () =>
    page.request.post(app.url + "/api/op/devices.history", {
      headers: { authorization: "Bearer " + token, "x-chausar-workspace": ws },
      data: {},
    });
  expect((await read()).status()).toBe(403);

  await app.call("devices.set_role", { id, role: "member" });
  const { id: agent } = (await app.call("agents.create", { name: "Checking stock" }, ws)) as Agent;
  const agents = { [agent]: "manage" };
  await app.call("devices.save_custom_role", { workspace_id: ws, name: "Server admin", agents }, ws);
  const { roles } = (await app.call("devices.custom_roles", { workspace_id: ws }, ws)) as DeviceCustomRoles;
  await app.call(
    "devices.apply_custom_roles",
    { workspace_id: ws, device_id: id, roles, reviewed_agents: agents },
    ws,
  );
  await page.goto(app.url + "/settings/devices");
  await expect(page.getByRole("navigation", { name: "Main" })).toBeVisible();
  await expect(open).toHaveCount(0);
  await expect(page.locator("body")).not.toContainText("Other private device");
  expect((await read()).status()).toBe(403);
});
