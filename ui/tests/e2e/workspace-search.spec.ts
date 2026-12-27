import type { Page } from "@playwright/test";
import { desktopComputers } from "./computers";
import { expect, type Stage, test } from "./fixtures";

async function message(app: Stage, workspace: string, title: string, text: string, agent?: string) {
  const chat = (await app.call(
    "conversations.create",
    { title, kind: "group", agent_ids: agent ? [agent] : [] },
    workspace,
  )) as {
    id: string;
  };
  const send = (text: string) =>
    app.call("messages.send", { conversation_id: chat.id, text }, workspace) as Promise<{
      message_id: string;
    }>;
  const { message_id: id } = await send(text);
  return { chat: chat.id, id, send };
}

async function pair(app: Stage, workspaces: string[]) {
  const { code } = (await app.call("devices.pair_start", { role: "viewer", workspaces })) as { code: string };
  const response = await fetch(app.url + "/api/pair", {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ code, name: "Search station" }),
  });
  expect(response.ok).toBe(true);
  const { ok } = (await response.json()) as { ok: { token: string; device_id: string } };
  return {
    server: { id: new URL(app.url).host, url: app.url, name: "Search station", token: ok.token },
    device: ok.device_id,
  };
}

async function searchDesk(page: Page, workspace: string, language: "en" | "hi") {
  await page.addInitScript(
    ({ workspace, language }) =>
      localStorage.setItem("chausar.prefs", JSON.stringify({ language, lookedAround: [workspace] })),
    { workspace, language },
  );
}

async function watchSearches(page: Page, hold?: { host: string; query: string }) {
  const calls: { host: string; workspace: string; query: string }[] = [];
  const releases: (() => void)[] = [];
  await page.routeWebSocket("**/rpc", (socket) => {
    const server = socket.connectToServer();
    const held = new Set<number>();
    socket.onMessage((raw) => {
      const { id, op, workspace, input } = JSON.parse(raw.toString());
      if (op === "messages.search") {
        const host = new URL(socket.url()).host;
        calls.push({ host, workspace, query: input.query });
        if (hold?.host === host && input.query === hold.query) held.add(id);
      }
      server.send(raw);
    });
    server.onMessage((raw) => {
      if (held.delete(JSON.parse(raw.toString()).id)) releases.push(() => socket.send(raw));
      else socket.send(raw);
    });
  });
  return { calls, releases };
}

test("desktop search sends an explicit query only to selected authorized workspaces and opens an old message", async ({
  fresh,
  second,
  page,
}) => {
  const here = await fresh.workspace("Main desk");
  const local = await fresh.workspace("Local archive");
  const remote = await second.workspace("Partner archive");
  const unselected = await second.workspace("Unselected archive");
  const hidden = await second.workspace("Private archive");
  const query = "copper lantern";
  await message(fresh, here, "Local notes", "Approve the copper lantern mockup.");
  await message(fresh, local, "Local inventory", "The copper lantern is in the cabinet.");
  const visible = (await second.call("agents.create", { name: "Inventory reviewer" }, remote)) as {
    id: string;
  };
  const old = await message(
    second,
    remote,
    "Partner inventory",
    "Order the copper lantern before Monday.",
    visible.id,
  );
  for (let i = 0; i < 35; i++) await old.send("Inventory update " + i);
  await message(second, unselected, "Unselected notes", "One copper lantern.");
  await message(second, hidden, "Private workspace notes", "Another copper lantern.");
  const stranger = (await second.call("agents.create", { name: "Private reviewer" }, remote)) as {
    id: string;
  };
  await message(second, remote, "Hidden chat notes", "Hide this copper lantern.", stranger.id);
  const paired = await pair(second, [remote, unselected]);
  await second.call(
    "devices.set_agents",
    { id: paired.device, workspace_id: remote, agents: { [visible.id]: "view" } },
    remote,
  );
  const { calls } = await watchSearches(page);
  await desktopComputers(page, fresh, here, [paired.server]);
  await searchDesk(page, here, "en");
  await page.goto("http://tauri.localhost/chat/new");

  const start = page.getByRole("navigation").getByRole("button", { name: /^Search(?: |$)/ });
  const dialog = page.getByRole("dialog", { name: "Search", exact: true });
  const field = dialog.getByRole("combobox");
  const options = dialog.getByRole("option");
  await start.click();
  await expect(field).toBeFocused();
  await field.fill(query);
  await expect(options.filter({ hasText: "Local notes" })).toBeVisible();
  const localHost = new URL(fresh.url).host;
  expect(calls).toEqual([{ host: localHost, workspace: here, query }]);
  await expect(options.filter({ hasText: "Partner inventory" })).toHaveCount(0);

  await dialog.getByRole("button", { name: "Search messages in other workspaces" }).click();
  const partner = dialog.getByRole("checkbox", { name: "Partner archive" });
  const doSearch = dialog.getByRole("button", { name: "Search selected workspaces" });
  await expect(partner).not.toBeChecked();
  await expect(dialog.getByRole("checkbox", { name: "Unselected archive" })).toBeVisible();
  await expect(dialog.getByRole("checkbox", { name: "Private archive" })).toHaveCount(0);
  await expect(doSearch).toBeDisabled();
  await partner.check();
  await dialog.getByRole("checkbox", { name: "Local archive" }).check();
  expect(calls).toHaveLength(1);
  await doSearch.click();

  const result = options.filter({ hasText: "Partner inventory" });
  await expect(result).toContainText("Partner archive · " + paired.server.id);
  await expect(options.filter({ hasText: "Local inventory" })).toContainText("Local archive · This computer");
  await expect(
    options.filter({ hasText: /Hidden chat notes|Private workspace notes|Unselected notes/ }),
  ).toHaveCount(0);
  await expect(dialog).not.toContainText(/Hide this copper lantern|Another copper lantern/);
  expect(calls.slice(1)).toEqual(
    expect.arrayContaining([
      { host: localHost, workspace: local, query },
      { host: paired.server.id, workspace: remote, query },
    ]),
  );
  expect(calls).toHaveLength(3);

  await result.click();
  await expect(dialog).toBeHidden();
  await expect(page).toHaveURL(new RegExp("/chat/" + old.chat + "\\?computer=[^&]+&message=" + old.id + "$"));
  await expect(page.getByRole("button", { name: "Workspace: Partner archive" })).toBeVisible();
  await expect(page.getByRole("log").locator("#" + old.id)).toBeInViewport();
  await page.goBack();
  await expect(page).toHaveURL("http://tauri.localhost/chat/new");
  await expect(page.getByRole("button", { name: "Workspace: Main desk" })).toBeVisible();
  await page.goForward();
  await expect(page.getByRole("log").locator("#" + old.id)).toBeInViewport();
});

test("Hindi desktop search keeps available results, discards late answers and closes with Escape", async ({
  fresh,
  second,
  page,
}) => {
  const here = await fresh.workspace("मुख्य दुकान");
  const local = await fresh.workspace("दुकान का संग्रह");
  const remote = await second.workspace("साझा संग्रह");
  await message(fresh, local, "फूलों का हिसाब", "गेंदे की माला बनी।");
  await message(second, remote, "फूलों का ऑर्डर", "गेंदे की पचास मालाएँ चाहिए।");
  await message(second, remote, "गुलाब का ऑर्डर", "लाल गुलाब भेजें।");
  const paired = await pair(second, [remote]);
  await desktopComputers(page, fresh, here, [paired.server]);
  await searchDesk(page, here, "hi");
  const { calls, releases } = await watchSearches(page, { host: paired.server.id, query: "गेंदे" });
  await page.goto("http://tauri.localhost/chat/new");
  const start = page.getByRole("navigation").getByRole("button", { name: /^खोजें(?: |$)/ });
  const dialog = page.getByRole("dialog", { name: "खोजें", exact: true });
  const field = dialog.getByRole("combobox");
  const expand = dialog.getByRole("button", { name: "दूसरे कार्यक्षेत्रों में संदेश खोजें" });
  const run = dialog.getByRole("button", { name: "चुने हुए कार्यक्षेत्रों में खोजें" });
  const localBox = dialog.getByRole("checkbox", { name: "दुकान का संग्रह" });
  const remoteBox = dialog.getByRole("checkbox", { name: "साझा संग्रह" });
  await start.click();
  await field.fill("गेंदे");
  await expand.click();
  await localBox.check();
  await remoteBox.check();
  await run.click();
  await expect.poll(() => releases.length).toBe(1);
  await expect(dialog.getByRole("option", { name: /फूलों का हिसाब/ })).toBeVisible();
  await expect(dialog.getByText("संदेश खोज उपलब्ध नहीं है")).toBeVisible();
  await field.fill("गुलाब");
  expect(calls.filter((c) => c.host === paired.server.id).map((c) => c.query)).toEqual(["गेंदे"]);
  releases.forEach((release) => release());
  await expect(dialog.getByRole("option", { name: /फूलों का ऑर्डर/ })).toHaveCount(0);
  await run.click();
  await expect(dialog.getByRole("option", { name: /गुलाब का ऑर्डर/ })).toContainText(
    "साझा संग्रह · " + paired.server.id,
  );

  await second.kill();
  await expect(dialog.getByText("कार्यक्षेत्र उपलब्ध नहीं हैं")).toBeVisible();
  await expect(dialog.getByRole("option", { name: /गुलाब का ऑर्डर/ })).toHaveCount(0);
  await field.press("Escape");
  await expect(dialog).toBeHidden();
  await expect(start).toBeFocused();
  await start.press("Enter");
  await expect(field).toHaveValue("");
  await expect(expand).toHaveAttribute("aria-expanded", "false");
});
