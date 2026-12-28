import type { Locator, Page } from "@playwright/test";
import type { Conversation, Pairing } from "../../src/contracts";
import { test, expect, type Stage } from "./fixtures";
import { caller } from "./seed";

const text = (dialog: Locator) => dialog.getByRole("textbox", { name: "Note text", exact: true });
const save = (dialog: Locator) => dialog.getByRole("button", { name: "Save notes", exact: true });

async function openNotes(root: Page | Locator, page: Page, name: string) {
  await root.getByRole("button", { name, exact: true }).click();
  return page.getByRole("dialog", { name, exact: true });
}

async function team(page: Page) {
  await page.getByRole("button", { name: "Team and tasks", exact: true }).click();
  return page.getByRole("dialog", { name: "Team and tasks", exact: true });
}

async function pair(app: Stage, page: Page, ws: string, path: string, role: "owner" | "member") {
  const { code } = (await app.call(
    "devices.pair_start",
    role === "owner" ? { role, every: true } : { role, workspaces: [ws] },
  )) as Pairing;
  const response = await fetch(app.url + "/api/pair", {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ code, name: `Notes test ${role}` }),
  });
  const { ok } = (await response.json()) as { ok: { token: string; device_id: string } };
  await page.addInitScript(
    ([host, workspace]) => sessionStorage.setItem(`chausar.window-workspace.${host}`, workspace),
    [new URL(app.url).host, ws] as const,
  );
  await page.goto(app.url + "/#token=" + ok.token);
  await expect(page.locator("main").first()).toBeVisible();
  await page.goto(app.url + path);
  return { id: ok.device_id, call: caller(app.url, ok.token) };
}

test("teammates share workspace notes and review conflicting edits before saving again", async ({
  app,
  browser,
  page,
}) => {
  const ws = await app.workspace("Sample workshop");
  const other = await app.workspace("Separate workshop");
  const { id } = (await app.call(
    "conversations.create",
    { title: "Assembly table", kind: "group" },
    ws,
  )) as Conversation;
  const path = "/chat/" + id;
  const member = await browser.newPage();
  try {
    const peer = await pair(app, member, ws, path, "member");
    await app.open(page, path, ws);
    const ownerTeam = await team(page);
    const ownerTrigger = ownerTeam.getByRole("button", { name: "Shared notes", exact: true });
    const ownerNotes = await openNotes(ownerTeam, page, "Shared notes");
    await expect(ownerNotes).toContainText("Workspace exports include these notes.");
    await text(ownerNotes).fill("Check the sample schedule.");
    const peerNotes = await openNotes(await team(member), member, "Shared notes");
    const latest = "Second shift is confirmed.";
    await text(peerNotes).fill(latest);
    await save(peerNotes).click();
    await expect(peerNotes.getByRole("status")).toHaveText("Notes saved");

    await save(ownerNotes).click();
    await expect(ownerNotes.getByRole("alert")).toContainText("These notes changed elsewhere");
    await expect(text(ownerNotes)).toHaveValue("Check the sample schedule.");
    await expect(ownerNotes.getByText(latest, { exact: true })).toBeVisible();
    await expect(save(ownerNotes)).toBeDisabled();
    await ownerNotes.getByRole("button", { name: "Keep my edits" }).click();
    await expect(text(ownerNotes)).toBeFocused();
    const combined = latest + "\nCheck the sample schedule.";
    await text(ownerNotes).fill(combined);
    await save(ownerNotes).click();
    await expect(ownerNotes.getByRole("status")).toHaveText("Notes saved");
    expect(await app.call("tasks.scratchpad", { scope: "shared" }, ws)).toMatchObject({ text: combined });
    expect(await app.call("tasks.scratchpad", { scope: "shared" }, other)).toMatchObject({ text: "" });
    await page.keyboard.press("Escape");
    await expect(ownerNotes).toBeHidden();
    await expect(ownerTrigger).toBeFocused();

    await app.call("devices.set_role", { id: peer.id, role: "viewer" });
    await expect(peerNotes).toBeHidden();
    await member.reload();
    const readerNotes = await openNotes(await team(member), member, "Shared notes");
    await expect(text(readerNotes)).toHaveValue(combined);
    await expect(text(readerNotes)).not.toBeEditable();
    await expect(save(readerNotes)).toHaveCount(0);
    await app.call("devices.set_workspaces", { id: peer.id, workspaces: [other] });
    await expect(readerNotes).toBeHidden();
    await expect(text(readerNotes)).toHaveCount(0);
    await expect(peer.call("tasks.scratchpad", { scope: "shared" }, ws)).rejects.toThrow();
  } finally {
    await member.close();
  }
});

test("device-only notes stay local and personal notes follow the authorized login", async ({
  app,
  browser,
  page,
}) => {
  const ws = await app.workspace("Sample desk");
  const pairedOwner = await browser.newPage();
  const member = await browser.newPage();
  const path = "/work/notes";
  const localTitle = "Device-only sketch";
  const localText = "Three options for sample labels.";
  const outgoing: string[] = [];
  page.on("websocket", (socket) => socket.on("framesent", ({ payload }) => outgoing.push(String(payload))));
  page.on("request", (request) => outgoing.push(request.postData() ?? ""));
  try {
    await app.open(page, path, ws);
    await page.getByRole("button", { name: "New note", exact: true }).click();
    const draft = page.getByRole("dialog", { name: "New note", exact: true });
    await draft.getByLabel("Note title").fill(localTitle);
    await draft.getByLabel("Note details").fill(localText);
    await draft.getByRole("button", { name: "Save note", exact: true }).click();
    await expect(page.getByRole("article")).toContainText(localText);

    const empty = await openNotes(page, page, "Personal notes");
    await expect(empty).toContainText("Other owner devices can read these notes.");
    await expect(empty).toContainText("Workspace exports leave these notes out.");
    await expect(text(empty)).toHaveValue("");
    await empty.getByRole("button", { name: "Done", exact: true }).click();
    await page.context().grantPermissions(["clipboard-read", "clipboard-write"], { origin: app.url });
    await page.getByRole("button", { name: "Copy note text", exact: true }).click();
    const copied = await page.evaluate(() => navigator.clipboard.readText());
    expect(copied).toBe(`${localTitle}\n\n${localText}`);
    expect(outgoing.join(" ")).not.toMatch(/Device-only sketch|sample labels/);

    const personal = await openNotes(page, page, "Personal notes");
    await text(personal).fill(copied);
    await save(personal).click();
    await expect(personal.getByRole("status")).toHaveText("Notes saved");
    expect(await app.call("tasks.scratchpad", { scope: "shared" }, ws)).toMatchObject({ text: "" });

    await pair(app, pairedOwner, ws, path, "owner");
    const ownerNotes = await openNotes(pairedOwner, pairedOwner, "Personal notes");
    await expect(text(ownerNotes)).toHaveValue(copied);
    await ownerNotes.getByRole("button", { name: "Done", exact: true }).click();
    await expect(pairedOwner.getByText("No notes in this list.")).toBeVisible();

    await pair(app, member, ws, path, "member");
    const memberNotes = await openNotes(member, member, "Personal notes");
    await expect(memberNotes).toContainText("Your linked devices can read these notes.");
    await expect(text(memberNotes)).toHaveValue("");

    await text(personal).fill("");
    await save(personal).click();
    await expect(personal.getByRole("status")).toHaveText("Notes saved");
    expect(await app.call("tasks.scratchpad", { scope: "private" }, ws)).toMatchObject({ text: "" });
    await personal.getByRole("button", { name: "Done", exact: true }).click();
    await expect(page.getByRole("article")).toContainText(localText);
  } finally {
    await pairedOwner.close();
    await member.close();
  }
});

test("Hindi notes stay open while a real save is waiting for its reply", async ({ app, page }) => {
  const ws = await app.workspace("नमूना कार्यस्थल");
  await page.setViewportSize({ width: 360, height: 740 });
  await page.addInitScript(() => localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi" })));
  const held = Promise.withResolvers<void>();
  let writes = 0;
  await page.routeWebSocket("**/rpc", (socket) => {
    const server = socket.connectToServer();
    const saves = new Set<number>();
    socket.onMessage((message) => {
      const frame = JSON.parse(String(message));
      if (frame.op === "tasks.save_scratchpad") {
        saves.add(frame.id);
        writes++;
      }
      server.send(message);
    });
    server.onMessage(async (message) => {
      if (saves.delete(JSON.parse(String(message)).id)) await held.promise;
      socket.send(message);
    });
  });
  try {
    await app.open(page, "/work/notes", ws);
    const notes = await openNotes(page, page, "निजी नोट");
    const field = notes.getByRole("textbox", { name: "नोट में क्या लिखें", exact: true });
    const submit = notes.getByRole("button", { name: "नोट सहेजें", exact: true });
    const value = "नमूने की जाँच करें।";
    await field.fill(value);
    await submit.click();
    await expect(submit).toHaveAttribute("aria-busy", "true");
    await expect(field).not.toBeEditable();
    await page.keyboard.press("Escape");
    await expect(notes).toBeVisible();
    await expect
      .poll(() => app.call("tasks.scratchpad", { scope: "private" }, ws))
      .toMatchObject({ text: value });
    expect(writes).toBe(1);
    held.resolve();
    await expect(notes.getByRole("status")).toHaveText("नोट सहेजे गए");
    await expect(field).toHaveValue(value);
    expect(await notes.evaluate((el) => el.scrollWidth <= el.clientWidth)).toBe(true);
  } finally {
    held.resolve();
  }
});
