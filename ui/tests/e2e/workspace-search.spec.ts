import type { Page } from "@playwright/test";
import type { Agent, Dashboard, File, RoutineRow, Task } from "../../src/contracts";
import { desktopComputers } from "./computers";
import { expect, type Stage, test } from "./fixtures";
import { caller } from "./seed";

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

async function searchDesk(page: Page, serverUrl: string, language: "en" | "hi") {
  await page.addInitScript(
    ({ serverUrl, language }) =>
      localStorage.setItem("chausar.prefs", JSON.stringify({ language, lookedAround: [serverUrl] })),
    { serverUrl, language },
  );
}

type Frame = { host: string; id: number; workspace?: string; op: string; input?: Record<string, unknown> };
async function watchSearches(page: Page, hold?: (frame: Frame) => boolean) {
  const calls: { host: string; workspace: string; query: string }[] = [];
  const frames: Frame[] = [];
  const releases: (() => void)[] = [];
  await page.routeWebSocket("**/rpc", (socket) => {
    const server = socket.connectToServer();
    const held = new Set<number>();
    socket.onMessage((raw) => {
      const host = new URL(socket.url()).host;
      const { id, op, workspace, input } = JSON.parse(raw.toString());
      if (op) {
        const frame: Frame = { id, op, workspace, input, host };
        frames.push(frame);
        if (hold?.(frame)) held.add(id);
        if (op === "messages.search") calls.push({ host, workspace, query: input.query });
      }
      server.send(raw);
    });
    server.onMessage((raw) => {
      if (held.delete(JSON.parse(raw.toString()).id)) releases.push(() => socket.send(raw));
      else socket.send(raw);
    });
  });
  return { calls, frames, releases };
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
  await searchDesk(page, fresh.url, "en");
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

  await dialog.getByRole("button", { name: "Search other workspaces" }).click();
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
  await searchDesk(page, fresh.url, "hi");
  const { calls, releases } = await watchSearches(
    page,
    (frame) =>
      frame.host === paired.server.id && frame.op === "messages.search" && frame.input?.query === "गेंदे",
  );
  await page.goto("http://tauri.localhost/chat/new");
  const start = page.getByRole("navigation").getByRole("button", { name: /^खोजें(?: |$)/ });
  const dialog = page.getByRole("dialog", { name: "खोजें", exact: true });
  const field = dialog.getByRole("combobox");
  const expand = dialog.getByRole("button", { name: "दूसरे कार्यक्षेत्रों में खोजें" });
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
  await field.fill("गुलाब");
  expect(calls.filter((c) => c.host === paired.server.id).map((c) => c.query)).toEqual(["गेंदे"]);
  releases.forEach((release) => release());
  await expect(dialog.getByRole("option", { name: /फूलों का ऑर्डर/ })).toHaveCount(0);
  await run.click();
  const source = "साझा संग्रह · " + paired.server.id;
  await expect(dialog.getByRole("option", { name: "गुलाब का ऑर्डर " + source, exact: true })).toBeVisible();
  await expect(
    dialog.getByRole("option", { name: "गुलाब का ऑर्डर लाल गुलाब भेजें। " + source, exact: true }),
  ).toBeVisible();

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

test("explicit workspace search opens permitted resources and keeps the original draft and command scope", async ({
  fresh,
  second,
  page,
}) => {
  const here = await fresh.workspace("Print desk");
  const local = await fresh.workspace("Design archive");
  const remote = await second.workspace("Partner studio");
  const hidden = await second.workspace("Private studio");
  const title = "Cobalt proof";
  const agent = (await second.call("agents.create", { name: title + " reviewer" }, remote)) as Agent;
  const channel = await message(second, remote, title + " handoff", "Confirm colours with the printer.");
  const file = (await second.call(
    "files.write",
    { path: "Proofs/" + title + ".txt", text: "Fictional print notes." },
    remote,
  )) as File;
  const routine = (await fresh.call(
    "routines.save",
    {
      title: title + " reminder",
      paused: true,
      schedule: { cron: "30 8 * * *" },
      do: { op: "objects.query", input: { type: "customer" } },
    },
    local,
  )) as RoutineRow;
  const board = (await second.call(
    "dashboards.save",
    {
      title: "Studio reports",
      pages: [
        { title: "Overview", widgets: [] },
        { title, widgets: [] },
      ],
    },
    remote,
  )) as Dashboard;
  const task = (await fresh.call("tasks.create", { title: title + " checklist" }, local)) as Task;
  await second.call("files.write", { path: title + " private.txt", text: "Private fixture." }, hidden);
  const paired = await pair(second, [remote]);
  const { frames } = await watchSearches(page);
  await desktopComputers(page, fresh, here, [paired.server]);
  await searchDesk(page, fresh.url, "en");
  await page.goto("http://tauri.localhost/chat/new");

  const draft = page.locator("#main textarea[data-message]");
  await draft.fill("Private draft for the print desk");
  const start = page.getByRole("navigation").getByRole("button", { name: /^Search(?: |$)/ });
  const dialog = page.getByRole("dialog", { name: "Search", exact: true });
  const field = dialog.getByRole("combobox");
  const run = dialog.getByRole("button", { name: "Search selected workspaces" });
  const expand = dialog.getByRole("button", { name: "Search other workspaces" });
  const hits = (group: string) =>
    dialog.getByRole("group", { name: group + " in other workspaces", exact: true });
  const destinations = [
    ["Agents", /Cobalt proof reviewer/, "Partner studio", `/agents/${agent.id}?computer=`],
    ["Channels", /Cobalt proof handoff/, "Partner studio", `/chat/${channel.chat}?computer=`],
    ["Files", /Cobalt proof.txt/, "Partner studio", "/files?computer="],
    ["Routines", /Cobalt proof reminder/, "Design archive", "/routines?computer="],
    ["Dashboards", /Cobalt proof.*Studio reports/, "Partner studio", `/dashboards/${board.id}?computer=`],
    ["Tasks", /Cobalt proof checklist/, "Design archive", "/work?computer="],
  ] as const;
  for (const [group, name, workspace, address] of destinations) {
    await start.click();
    await field.fill(title);
    await expand.click();
    await expect(dialog.getByRole("checkbox", { name: "Private studio" })).toHaveCount(0);
    if (group === "Agents") {
      await expect(dialog.getByRole("checkbox", { name: "Partner studio" })).toBeVisible();
      expect(frames.filter((f) => f.host === paired.server.id && f.input?.query === title)).toEqual([]);
      await field.fill("> system.backup");
      await expect(expand).toHaveCount(0);
      await expect(dialog.getByRole("option", { name: "Back up now", exact: true })).toBeVisible();
      await field.fill(title);
    }
    const scope = dialog.getByRole("checkbox", { name: workspace });
    await scope.press("Space");
    await expect(scope).toBeChecked();
    await run.press("Enter");
    await expect(field).toBeFocused();
    const hit = hits(group).getByRole("option", { name });
    await expect(hit).toContainText(workspace);
    await expect(dialog.getByRole("option", { name: /Cobalt proof private/ })).toHaveCount(0);
    if (group === "Agents") {
      await expect(hit).toHaveAttribute("aria-selected", "true");
      await field.press("Enter");
    } else {
      await hit.click();
    }
    await expect(dialog).toBeHidden();
    await expect.poll(() => page.url()).toContain(address);
    await expect(page.getByRole("button", { name: "Workspace: " + workspace })).toBeVisible();
    if (group === "Files") {
      await expect(page.getByRole("heading", { name: file.name })).toBeVisible();
      expect(new URL(page.url()).searchParams.get("file")).toBe(file.id);
    }
    if (group === "Routines") {
      await expect(page.getByRole("heading", { name: routine.title })).toBeVisible();
      expect(new URL(page.url()).searchParams.get("panel")).toBe("routine:" + routine.id);
    }
    if (group === "Dashboards") {
      expect(new URL(page.url()).searchParams.get("page")).toBe(board.pages[1]!.id);
      await expect(page.getByRole("radio", { name: title })).toBeChecked();
    }
    if (group === "Tasks") expect(new URL(page.url()).searchParams.get("panel")).toBe("task:" + task.id);
    await page.goBack();
    await expect(page).toHaveURL("http://tauri.localhost/chat/new");
    await expect(page.getByRole("button", { name: "Workspace: Print desk" })).toBeVisible();
    await expect(draft).toHaveValue("Private draft for the print desk");
    if (group === "Files") {
      await page.goForward();
      await expect(page.getByRole("heading", { name: file.name })).toBeVisible();
      await page.goBack();
      await expect(draft).toHaveValue("Private draft for the print desk");
    }
  }
  expect(frames.filter((f) => f.host === paired.server.id && f.workspace === hidden)).toEqual([]);
  expect(
    frames.some((f) => f.host === paired.server.id && f.op === "files.search" && f.workspace === remote),
  ).toBe(true);
  expect(frames.some((f) => f.input?.query === "Private draft for the print desk")).toBe(false);
});

test("a file result is checked again before opening and late resource answers are discarded", async ({
  fresh,
  second,
  page,
}) => {
  const here = await fresh.workspace("Main studio");
  const remote = await second.workspace("Proof studio");
  const stalePath = "Cedar Proof.txt";
  const removedPath = "Maple Proof.txt";
  await second.call("files.write", { path: stalePath, text: "Cedar" }, remote);
  const file = (await second.call("files.write", { path: removedPath, text: "Maple" }, remote)) as File;
  const paired = await pair(second, [remote]);
  const { frames, releases } = await watchSearches(
    page,
    (frame) =>
      frame.host === paired.server.id && frame.op === "files.search" && frame.input?.query === "Cedar",
  );
  await desktopComputers(page, fresh, here, [paired.server]);
  await searchDesk(page, fresh.url, "en");
  await page.goto("http://tauri.localhost/chat/new");

  const start = page.getByRole("navigation").getByRole("button", { name: /^Search(?: |$)/ });
  const dialog = page.getByRole("dialog", { name: "Search", exact: true });
  const field = dialog.getByRole("combobox");
  const run = dialog.getByRole("button", { name: "Search selected workspaces" });
  await start.click();
  await field.fill("Cedar");
  await dialog.getByRole("button", { name: "Search other workspaces" }).click();
  await dialog.getByRole("checkbox", { name: "Proof studio" }).check();
  await run.click();
  await expect.poll(() => releases.length).toBe(1);
  await field.fill("Maple");
  await run.click();
  const result = dialog.getByRole("option", { name: /Maple Proof.txt/ });
  await expect(result).toBeVisible();
  releases[0]!();
  await expect(dialog.getByRole("option", { name: /Cedar Proof.txt/ })).toHaveCount(0);

  await second.call("files.remove", { path: removedPath }, remote);
  await result.click();
  await expect(dialog.getByRole("alert")).toHaveText(
    "This result is unavailable. Search again to refresh the results.",
  );
  await expect(result).toHaveCount(0);
  await expect(page).toHaveURL("http://tauri.localhost/chat/new");
  expect(frames).toEqual(
    expect.arrayContaining([
      expect.objectContaining({
        host: paired.server.id,
        workspace: remote,
        op: "files.get",
        input: { id: file.id },
      }),
    ]),
  );
});

test("revoking an agent during result opening clears the old answer and keeps the original workspace", async ({
  fresh,
  second,
  page,
}) => {
  const here = await fresh.workspace("Main desk");
  const remote = await second.workspace("Review desk");
  const agent = (await second.call("agents.create", { name: "Teal artwork reviewer" }, remote)) as Agent;
  const paired = await pair(second, [remote]);
  const setAgents = (agents: Record<string, "view">) =>
    second.call("devices.set_agents", { id: paired.device, workspace_id: remote, agents }, remote);
  await setAgents({ [agent.id]: "view" });
  const { releases } = await watchSearches(
    page,
    (frame) => frame.host === paired.server.id && frame.op === "agents.get" && frame.input?.id === agent.id,
  );
  await desktopComputers(page, fresh, here, [paired.server]);
  await searchDesk(page, fresh.url, "en");
  await page.goto("http://tauri.localhost/chat/new");

  const start = page.getByRole("navigation").getByRole("button", { name: /^Search(?: |$)/ });
  const dialog = page.getByRole("dialog", { name: "Search", exact: true });
  const field = dialog.getByRole("combobox");
  const run = dialog.getByRole("button", { name: "Search selected workspaces" });
  await start.click();
  await field.fill("Teal artwork");
  await dialog.getByRole("button", { name: "Search other workspaces" }).click();
  await dialog.getByRole("checkbox", { name: "Review desk" }).check();
  await run.click();
  const hit = dialog.getByRole("option", { name: /Teal artwork reviewer/ });
  await hit.click();
  await expect.poll(() => releases.length).toBe(1);

  await setAgents({});
  await expect(
    caller(second.url, paired.server.token)("agents.get", { id: agent.id }, remote),
  ).rejects.toThrow("That is not in this workspace");
  await expect(hit).toHaveCount(0);
  await expect(page).toHaveURL("http://tauri.localhost/chat/new");
  await expect(dialog).toBeVisible();
  await expect(run).toBeEnabled();
  await run.click();
  await expect(
    dialog.getByText(/Review desk: (No matches|Some resources could not be searched)/),
  ).toBeVisible();
  await expect(hit).toHaveCount(0);

  await second.call("devices.set_workspaces", {
    id: paired.device,
    workspaces: [await second.workspace("Other desk")],
  });
  await expect(dialog.getByRole("checkbox", { name: "Review desk" })).toHaveCount(0);
  await expect(dialog.getByRole("checkbox", { name: "Other desk" })).toBeVisible();
  await expect(run).toBeDisabled();
  await expect(page).toHaveURL("http://tauri.localhost/chat/new");
});
