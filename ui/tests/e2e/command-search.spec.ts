import type { Conversation, Dashboard, Pairing, RoutineRow, File } from "../../src/contracts";
import { expect, test } from "./fixtures";
import { desktopComputers } from "./computers";

test("desktop command search opens agents, channels, files, routines, pages and actions", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("Production desk");
  const other = await app.workspace("Another desk");
  const agent = (await app.call("agents.create", { name: "Artwork reviewer" }, ws)) as { id: string };
  const channel = (await app.call(
    "conversations.create",
    { kind: "group", title: "Delivery coordination" },
    ws,
  )) as Conversation;
  await app.call("conversations.create", { kind: "group", title: "Private delivery coordination" }, other);
  const file = (await app.call(
    "files.write",
    { path: "Print brief.txt", text: "Fictional brief" },
    ws,
  )) as File;
  const routine = (await app.call(
    "routines.save",
    {
      title: "Check mock proofs",
      paused: true,
      schedule: { cron: "30 8 * * *" },
      do: { op: "objects.query", input: { type: "customer" } },
    },
    ws,
  )) as RoutineRow;
  const board = (await app.call(
    "dashboards.save",
    { title: "Studio overview", pages: [{ title: "Proof handoff", widgets: [] }] },
    ws,
  )) as Dashboard;

  await page.addInitScript(
    ({ url, token }) => {
      Object.defineProperty(navigator, "platform", { value: "Linux x86_64" });
      window.__CHAUSAR__ = { url, token, platform: "desktop" };
    },
    { url: app.url, token: app.token },
  );
  let release: (() => void) | undefined;
  await page.routeWebSocket("**/rpc", (socket) => {
    const server = socket.connectToServer();
    let slow: string | undefined;
    socket.onMessage((raw) => {
      const { id, op, input } = JSON.parse(raw.toString());
      if (!release && op === "files.search" && input.query === "Print brief") slow = id;
      server.send(raw);
    });
    server.onMessage((raw) => {
      if (slow !== undefined && JSON.parse(raw.toString()).id === slow) release = () => socket.send(raw);
      else socket.send(raw);
    });
  });
  await app.open(page, "/chat/new", ws);

  const dialog = page.getByRole("dialog", { name: "Search", exact: true });
  const field = dialog.getByRole("combobox");
  const search = async (text: string) => {
    await page.locator("#main").press("Control+k");
    await expect(field).toBeFocused();
    await field.fill(text);
  };
  await search("Print brief");
  await expect.poll(() => !!release).toBe(true);
  await field.fill("Artwork");
  await expect(dialog.getByRole("option", { name: /Artwork reviewer/ })).toBeVisible();
  release?.();
  await expect(dialog.getByRole("option", { name: /Print brief.txt/ })).toHaveCount(0);
  await field.press("Escape");
  await expect(dialog).toBeHidden();

  for (const [query, group, name, to] of [
    ["Artwork", "Agents", "Artwork reviewer", "/agents/" + agent.id],
    ["Delivery co", "Channels", "Delivery coordination", "/chat/" + channel.id],
    ["Print brief", "Files", /Print brief.txt/, "/files?path=&file=" + file.id],
    ["mock proofs", "Routines", /Check mock proofs/, "/routines?open=" + routine.id],
    [
      "Proof handoff",
      "Dashboards",
      /Proof handoff.*Studio overview/,
      `/dashboards/${board.id}?page=${board.pages[0]!.id}`,
    ],
  ] as const) {
    await search(query);
    const hit = dialog.getByRole("group", { name: group, exact: true }).getByRole("option", { name });
    await expect(hit).toBeVisible();
    await expect(dialog.getByText("Private delivery coordination")).toHaveCount(0);
    await expect(hit).toHaveAttribute("aria-selected", "true");
    await field.press("Enter");
    await expect(page).toHaveURL(app.url + to);
    await expect(dialog).toBeHidden();
  }
  await search("> system.backup");
  const backup = dialog.getByRole("option", { name: "Back up now", exact: true });
  await expect(backup).toBeVisible();
  await field.press("Enter");
  const review = page.getByRole("dialog", { name: "Back up now" });
  await expect(review.getByRole("button", { name: "Run", exact: true })).toBeVisible();
  await expect(dialog).toHaveCount(0);
  await expect(review.locator(":focus")).toHaveCount(1);
  await page.keyboard.press("Escape");
  await expect(review).toBeHidden();
  await page.getByRole("button", { name: "Workspace: Production desk" }).click();
  await page.getByRole("menuitemcheckbox", { name: "Another desk", exact: true }).click();
  await expect(page.getByRole("button", { name: "Workspace: Another desk" })).toBeVisible();
  await search("Delivery co");
  await expect(dialog.getByRole("option", { name: "Private delivery coordination" })).toBeVisible();
  await expect(dialog.getByRole("option", { name: "Delivery coordination", exact: true })).toHaveCount(0);
  expect(await app.call("runs.list", {}, ws)).toEqual([]);
});

test("a live desktop account switch closes the palette and drops the previous workspace and actions", async ({
  app,
  second,
  page,
}) => {
  const privateWs = await app.workspace("Private desk");
  // A saved login cannot replace the native host token. Switch to a separately paired server.
  const sharedWs = await second.workspace("Shared desk");
  await app.call("agents.create", { name: "Private layout reviewer" }, privateWs);
  await second.call("agents.create", { name: "Shared layout reviewer" }, sharedWs);
  const { code } = (await second.call("devices.pair_start", {
    role: "viewer",
    workspaces: [sharedWs],
  })) as Pairing;
  const result = await fetch(second.url + "/api/pair", {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ code, name: "Review station" }),
  });
  const { ok } = (await result.json()) as { ok: { token: string } };

  expect(result.ok).toBe(true);
  await desktopComputers(page, app, privateWs, []);
  await page.addInitScript(() => Object.defineProperty(navigator, "platform", { value: "MacIntel" }));
  await page.goto("http://tauri.localhost/chat/new");
  const dialog = page.getByRole("dialog", { name: "Search", exact: true });
  const field = dialog.getByRole("combobox");
  await page.locator("#main").press("Meta+k");
  await field.fill("layout reviewer");
  await expect(dialog.getByRole("option", { name: /Private layout reviewer/ })).toBeVisible();
  await expect(dialog.getByRole("option", { name: /Shared layout reviewer/ })).toHaveCount(0);
  // A desktop window learns from storage when another window replaces its login.
  await page.evaluate(
    ({ token, url }) => {
      const id = new URL(url).host;
      const key = "chausar.servers";
      localStorage.setItem(
        key,
        JSON.stringify({ current: id, servers: [{ id, url, token, name: "Review station" }] }),
      );
      window.dispatchEvent(new StorageEvent("storage", { key }));
    },
    { token: ok.token, url: second.url },
  );
  await expect(dialog).toBeHidden();
  await expect(page.getByRole("button", { name: "Workspace: Shared desk" })).toBeVisible();
  await page.locator("#main").press("Meta+k");
  await expect(field).toHaveValue("");
  await field.fill("layout reviewer");
  await expect(dialog.getByRole("option", { name: /Shared layout reviewer/ })).toBeVisible();
  await expect(dialog.getByRole("option", { name: /Private layout reviewer/ })).toHaveCount(0);
  await field.fill("> system.backup");
  await expect(dialog.getByRole("option", { name: "Back up now" })).toHaveCount(0);
  await field.fill("> agents.create");
  await expect(dialog.getByRole("option", { name: /New agent|Create an agent/ })).toHaveCount(0);
  await field.fill("> messages.search");
  await expect(dialog.getByRole("option", { name: "Search conversations" })).toBeVisible();
});

test("keyboard search previews an agent description and opens a page beyond the first six", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("Workshop search");
  await app.call("agents.create", { name: "Ira", description: "Checks terracotta orders" }, ws);
  const board = (await app.call(
    "dashboards.save",
    {
      title: "Kiln timetable",
      pages: Array.from({ length: 8 }, (_, n) => ({
        id: "sheet" + n,
        title: "Ceramic batch " + n,
        widgets: [
          { id: "notice" + n, kind: "text", title: "Readout", options: { text: "Sample tray " + n } },
        ],
      })),
    },
    ws,
  )) as Dashboard;
  await app.open(page, "/agents", ws);
  const menu = page.getByRole("dialog");
  const box = menu.getByRole("combobox");
  await expect(async () => {
    await page.keyboard.press("ControlOrMeta+k");
    await expect(box).toBeVisible({ timeout: 1000 });
  }).toPass();
  await box.fill("terracotta");
  await expect(menu.getByRole("option", { name: /Ira/ })).toContainText("Checks terracotta orders");
  await box.fill("Ceramic batch");
  const results = menu.getByRole("option", { name: /Ceramic batch [0-7]/ });
  await expect(results).toHaveCount(6);
  const more = menu.getByRole("button", { name: "Show more", exact: true });
  await more.focus();
  await more.press("Enter");
  await expect(results).toHaveCount(8);
  await expect(box).toBeFocused();
  const last = results.last();
  await expect(last).toContainText("Kiln timetable");
  for (let n = 0; n < 20 && (await last.getAttribute("aria-selected")) !== "true"; n++)
    await box.press("ArrowDown");
  await expect(last).toHaveAttribute("aria-selected", "true");
  const label = await last.innerText();
  const index = label.match(/Ceramic batch (\d)/)![1]!;
  await box.press("Enter");
  await expect(page).toHaveURL(new RegExp("/dashboards/" + board.id + "[?]page=sheet" + index));
  await expect(page.getByText("Sample tray " + index, { exact: true })).toBeVisible();
});
