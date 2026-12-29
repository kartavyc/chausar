import type { Locator } from "@playwright/test";
import { test, expect } from "./fixtures";
import { computers, desktopComputers, linkComputer } from "./computers";
import { caller } from "./seed";

function railComputer(rail: Locator, name: string, unread: string) {
  return rail
    .getByRole("button", { name, exact: true })
    .or(rail.getByRole("button", { name: `${name}, ${unread}`, exact: true }));
}

test("a selected member starts exactly one new chat on the chosen computer without touching local work", async ({
  app,
  fresh,
  page,
}, info) => {
  const { host, here, there, remoteAgent } = await computers(page, app, fresh, "member");
  const requests: string[] = [];
  page.on("websocket", (s) => {
    if (new URL(s.url()).host === host) requests.push("opened");
  });
  await page.goto("http://tauri.localhost/chat/new");
  const draft = page.locator("textarea").last();
  await draft.fill("Keep this local");
  const header = page.getByRole("button", { name: /All computers/ });
  await header.press("Enter");
  const dialog = page.getByRole("dialog", { name: "Agents on all computers" });
  const local = dialog.getByRole("region", { name: "This computer", exact: true });
  await expect(local.getByText("Studio", { exact: true })).toBeVisible();
  expect(requests).toEqual([]);
  const other = dialog.getByRole("region", { name: host, exact: true });
  await other.getByRole("button", { name: host, exact: true }).click();
  const start = other.getByRole("button", { name: "Start a chat with Studio" });
  await expect(start).toBeVisible();
  await expect(dialog).not.toContainText(/Other work|Private assistant|Keep this local/);
  await other.getByRole("button", { name: "Open latest chat with Studio" }).click();
  await expect(other.getByText(/No recent direct chat/)).toBeVisible();
  expect(await fresh.call("conversations.list", {}, there)).toEqual([]);
  await page.screenshot({ path: info.outputPath("computers.png") });
  await start.press("Enter");
  await expect(dialog).toHaveCount(0);
  await expect(header).toContainText(host);
  await expect(draft).toHaveValue("");
  expect(await app.call("conversations.list", {}, here)).toEqual([]);
  const chats = (await fresh.call("conversations.list", {}, there)) as { id: string; agent_ids: string[] }[];
  expect(chats).toHaveLength(1);
  expect(chats[0]?.agent_ids).toEqual([remoteAgent.id]);
  expect(new URL(page.url()).pathname).toBe("/chat/" + chats[0]!.id);
  expect(await fresh.call("messages.list", { conversation_id: chats[0]!.id }, there)).toEqual([]);
  expect(await page.evaluate(() => JSON.parse(localStorage.getItem("chausar.servers")!).current)).toBe(
    new URL(app.url).host,
  );
  await page.screenshot({ path: info.outputPath("remote.png") });
  await draft.fill("Only on that computer");
  await page.goBack();
  await expect(header).toContainText("This computer");
  await expect(draft).toHaveValue("Keep this local");
  await page.goForward();
  await expect(header).toContainText(host);
  await expect(draft).toHaveValue("Only on that computer");
  await page.goBack();
  await header.click();
  await other.getByRole("button", { name: host, exact: true }).click();
  await other.getByRole("button", { name: "Open latest chat with Studio" }).click();
  await expect(header).toContainText(host);
  await expect(draft).toHaveValue("Only on that computer");
  expect(await fresh.call("conversations.list", {}, there)).toHaveLength(1);
  await header.click();
  await other.getByRole("button", { name: "Open latest chat with Studio" }).click();
  await expect(dialog).toHaveCount(0);
  await expect(draft).toHaveValue("Only on that computer");
  expect(await fresh.call("conversations.list", {}, there)).toHaveLength(1);
  await page.reload();
  await expect(page.getByRole("alert").filter({ hasText: "Check which computer" })).toBeVisible();
  await expect(page.locator("textarea")).toHaveCount(0);
  // Recovery is the one case where the chooser lives inside the page.
  await expect(header).toHaveCount(1);
  await expect(page.getByRole("main").getByRole("button", { name: /All computers/ })).toBeVisible();
  await header.press("Enter");
  await expect(other).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(header).toBeFocused();
  await page.goto("http://tauri.localhost/chat/new");
  await expect(draft).toHaveValue("Keep this local");
});

test("a read-only computer offers no start and revoked access removes names", async ({
  app,
  fresh,
  page,
}, info) => {
  const { host, there } = await computers(page, app, fresh, "viewer");
  await page.setViewportSize({ width: 390, height: 844 });
  await page.goto("http://tauri.localhost/agents");
  await expect(page.getByRole("navigation", { name: "Computers", exact: true })).toHaveCount(0);
  await page.getByRole("button", { name: /All computers/ }).click();
  const remote = page.getByRole("region", { name: host, exact: true });
  await remote.getByRole("button", { name: host, exact: true }).click();
  await expect(remote.getByText("Studio", { exact: true })).toBeVisible();
  await expect(remote.getByRole("button", { name: /Start a chat/ })).toHaveCount(0);
  await expect(remote).not.toContainText(/Private assistant|Other work/);
  await page.screenshot({ path: info.outputPath("narrow.png") });
  const devices = (await fresh.call("devices.list", {})) as { id: string; name: string }[];
  await fresh.call("devices.revoke", { id: devices.find((d) => d.name === "Desk")!.id });
  await expect(remote.getByText("Studio", { exact: true })).toHaveCount(0);
  await expect(remote.getByRole("alert")).toBeVisible({ timeout: 17000 });
  expect(await fresh.call("conversations.list", {}, there)).toEqual([]);
});

test("number keys switch saved computers in this window, preserve drafts and leave dialogs alone", async ({
  app,
  fresh,
  page,
}, info) => {
  const { host, there, here, remoteAgent } = await computers(page, app, fresh, "member");
  await page.addInitScript(() => Object.defineProperty(navigator, "platform", { value: "MacIntel" }));
  const c = (await fresh.call("conversations.create", { agent_ids: [remoteAgent.id] }, there)) as {
    id: string;
  };
  await fresh.call(
    "messages.send",
    { conversation_id: c.id, text: "Read the fictional studio brief" },
    there,
  );
  await page.goto("http://tauri.localhost/chat/new");
  const box = page.locator("textarea[data-message]").last();
  const header = page.getByRole("button", { name: /All computers/ });
  await box.fill("Draft on the Mac");
  await header.click();
  const dialog = page.getByRole("dialog", { name: "Agents on all computers" });
  const remote = dialog.getByRole("region", { name: host, exact: true });
  await expect(remote.locator("kbd")).toContainText("2");
  await remote.getByRole("button", { name: host, exact: true }).click();
  await expect(remote.getByLabel(/\d+ unread/).first()).toBeVisible({ timeout: 15000 });
  await expect(dialog).not.toContainText(/Read the fictional|Private assistant|Draft on the Mac/);
  await remote
    .getByLabel(/\d+ unread/)
    .first()
    .scrollIntoViewIfNeeded();
  await page.screenshot({ path: info.outputPath("numbered.png") });
  await page.keyboard.press("Control+Meta+2");
  await expect(dialog).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(dialog).toHaveCount(0);
  await box.press("Meta+2");
  await expect(page).toHaveURL(/\/chat\/new$/);
  await box.press("Control+Meta+2");
  await expect(page).toHaveURL(/\/agents\?computer=/);
  await expect(header).toContainText(host);
  await expect(page.getByRole("link", { name: /Studio.*Reviews work/ })).toBeVisible();
  await expect(page.getByRole("button", { name: "New agent", exact: true })).toHaveCount(0);
  await page.goBack();
  await expect(header).toContainText("This computer");
  await expect(box).toHaveValue("Draft on the Mac");
  await page.goForward();
  await expect(header).toContainText(host);
  await page.keyboard.press("Control+Meta+1");
  await expect(header).toContainText("This computer");
  await expect(page.getByRole("button", { name: "New agent", exact: true })).toBeVisible();
  await page.goBack();
  await expect(header).toContainText(host);
  // No persistent host selection, even on a copied number-key destination.
  await page.reload();
  await expect(page.getByRole("alert").filter({ hasText: "This computer link expired" })).toBeVisible();
  await page.getByRole("button", { name: "Open current team" }).click();
  await expect(header).toContainText("This computer");
  expect(await app.call("conversations.list", {}, here)).toEqual([]);
  expect(await fresh.call("conversations.list", {}, there)).toHaveLength(1);
});

test("an old shifted number binding cannot displace fixed computer keys", async ({ app, fresh, page }) => {
  const { host } = await computers(page, app, fresh, "member");
  await page.addInitScript(() => {
    Object.defineProperty(navigator, "platform", { value: "Linux x86_64" });
    localStorage.setItem("chausar.prefs", JSON.stringify({ shortcuts: { keys: "mod+@" } }));
  });
  await page.goto("http://tauri.localhost/chat/new");
  const header = page.getByRole("button", { name: /All computers/ });
  await expect(header).toContainText("This computer");
  await header.focus();
  await page.keyboard.press("Control+/");
  const keys = page.getByRole("dialog", { name: "Keyboard shortcuts" });
  await expect(keys).toBeVisible();
  await expect(keys).toContainText("Switch computer");
  await expect(keys).toContainText(host);
  await page.keyboard.press("Escape");
  await page.keyboard.press("Control+Shift+Digit2");
  await expect(header).toContainText(host);
  await page.keyboard.press("Control+Shift+Digit1");
  await expect(header).toContainText("This computer");
});

test("the desktop rail stays in place and shows unread activity for the linked login", async ({
  app,
  fresh,
  page,
}) => {
  const { host, there, remoteAgent, link } = await computers(page, app, fresh, "member");
  const chat = (await fresh.call("conversations.create", { agent_ids: [remoteAgent.id] }, there)) as {
    id: string;
  };
  const { run_id } = (await fresh.call(
    "messages.send",
    { conversation_id: chat.id, text: "Read the fictional brief" },
    there,
  )) as { run_id: string };
  await expect
    .poll(async () => ((await fresh.call("runs.get", { id: run_id }, there)) as { state: string }).state)
    .toBe("done");
  await fresh.call("conversations.read", { id: chat.id }, there);

  // The local rail also counts unread chats in workspaces that aren't open in this window.
  const other = await app.workspace("Local archive");
  const imported = (await app.call(
    "conversations.import",
    {
      title: "Archived design brief",
      source: "codex",
      agent_ids: [],
      turns: [{ speaker: "assistant", text: "The fictional designs are ready for review." }],
    },
    other,
  )) as { id: string };
  await app.call("conversations.read", { id: imported.id, unread: true }, other);

  await page.goto("http://tauri.localhost/chat/new");
  const rail = page.getByRole("navigation", { name: "Computers", exact: true });
  const local = railComputer(rail, "This computer", "unread messages");
  const linked = railComputer(rail, host, "unread messages");
  const draft = page.locator("textarea[data-message]").last();
  await draft.fill("Keep this draft here");
  await expect(local).toHaveAccessibleName("This computer, unread messages", { timeout: 15000 });
  await expect(local).toHaveAttribute("aria-pressed", "true");
  await expect(linked).toHaveAccessibleName(`${host}, unread messages`, { timeout: 15000 });
  await expect(linked).toHaveAttribute("aria-pressed", "false");

  await linked.click();
  await expect(linked).toHaveAttribute("aria-pressed", "true");
  await expect(page.getByRole("link", { name: /Studio.*Reviews work/ })).toBeVisible();
  await page.goBack();
  await expect(local).toHaveAttribute("aria-pressed", "true");
  await expect(draft).toHaveValue("Keep this draft here");
  await page.getByRole("link", { name: "Settings", exact: true }).click();
  await expect(page).toHaveURL(/\/settings$/);
  await expect(local).toHaveAttribute("aria-pressed", "true");

  await caller(link.url, link.token)("conversations.read", { id: chat.id }, there);
  await expect(linked).toHaveAccessibleName(host, { timeout: 15000 });
  await expect(local).toHaveAccessibleName("This computer, unread messages");
  await page.goBack();
  await expect(draft).toHaveValue("Keep this draft here");
  await expect(page.getByRole("button", { name: /All computers/ })).toBeVisible();
});

test("reordering linked computers in Hindi updates the rail, chooser and keyboard help across reload", async ({
  app,
  fresh,
  second,
  page,
}) => {
  const thirdSpace = await second.workspace("Print room");
  const third = await linkComputer(second, thirdSpace, "viewer");
  const { host } = await computers(page, app, fresh, "member", [third]);
  await page.addInitScript(() => {
    Object.defineProperty(navigator, "platform", { value: "Linux x86_64" });
    localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi" }));
  });
  await page.goto("http://tauri.localhost/agents");
  const rail = page.getByRole("navigation", { name: "कंप्यूटर", exact: true });
  const first = railComputer(rail, "यह कंप्यूटर", "बिना पढ़े संदेश");
  const linked = railComputer(rail, host, "बिना पढ़े संदेश");
  const last = railComputer(rail, third.id, "बिना पढ़े संदेश");
  await expect(rail.getByRole("button")).toHaveText(["1", "2", "3"]);
  await expect(linked).toHaveAttribute("aria-keyshortcuts", "Control+Shift+2 Alt+ArrowUp Alt+ArrowDown");
  await linked.press("Alt+ArrowUp");
  await expect(first).toHaveAttribute("aria-pressed", "true");
  await expect(linked).toHaveAttribute("aria-keyshortcuts", /Control\+Shift\+2/);
  await last.press("Alt+ArrowUp");
  await expect(last).toBeFocused();
  await expect(rail.getByRole("status")).toHaveText(`${third.id} अब क्रम में 2 पर है`);
  await expect(last).toHaveAttribute("aria-keyshortcuts", /Control\+Shift\+2/);
  await expect(linked).toHaveAttribute("aria-keyshortcuts", /Control\+Shift\+3/);

  await last.dragTo(linked);
  await expect(last).toHaveAttribute("aria-keyshortcuts", /Control\+Shift\+3/);
  await expect(linked).toHaveAttribute("aria-keyshortcuts", /Control\+Shift\+2/);
  await linked.press("Alt+ArrowDown");
  await expect(last).toHaveAttribute("aria-keyshortcuts", /Control\+Shift\+2/);
  await page.reload();
  await expect(last).toHaveAttribute("aria-keyshortcuts", /Control\+Shift\+2/);

  const all = page.getByRole("button", { name: /सभी कंप्यूटर/ });
  await all.click();
  const chooser = page.getByRole("dialog", { name: "सभी कंप्यूटरों पर एजेंट" });
  await expect(chooser.getByRole("region", { name: third.id, exact: true }).locator("kbd")).toHaveText(
    "Ctrl+Shift+2",
  );
  await page.keyboard.press("Escape");
  await all.press("Control+/");
  const keys = page
    .getByRole("dialog")
    .getByRole("heading", { name: "कंप्यूटर बदलें", exact: true })
    .locator("..");
  await expect(keys.locator("dt")).toHaveText(["यह कंप्यूटर", third.id, host]);
  await page.keyboard.press("Escape");
  await page.keyboard.press("Control+Shift+Digit2");
  await expect(last).toHaveAttribute("aria-pressed", "true");
  await expect(all).toContainText(third.id);
});

test("a single computer offers setup without a desktop rail", async ({ app, page }) => {
  await desktopComputers(page, app, await app.workspace("Design room"), []);
  await page.goto("http://tauri.localhost/agents");
  await expect(page.getByRole("heading", { name: "Agents", exact: true })).toBeVisible();
  await expect(page.getByRole("navigation", { name: "Computers", exact: true })).toHaveCount(0);
  await expect(page.getByRole("button", { name: /All computers/ })).toHaveCount(0);
  const add = page.getByRole("button", { name: "Add a computer" });
  await add.press("Enter");
  const setup = page.getByRole("button", { name: "Set up a Linux server" });
  await setup.press("Enter");
  const guide = page.getByRole("dialog", { name: "Set up a Linux server" });
  await expect(guide.getByRole("heading", { name: "Before you start" })).toBeFocused();
  await guide.getByRole("button", { name: "Join by invitation" }).press("Enter");
  const join = page.getByRole("dialog", { name: "Join by invitation" });
  await expect(join.getByRole("textbox", { name: "One-time invitation link" })).toBeFocused();
  await expect(join.getByRole("button", { name: "Review invitation" })).toBeDisabled();
  await page.keyboard.press("Escape");
  await expect(add).toBeFocused();
});
