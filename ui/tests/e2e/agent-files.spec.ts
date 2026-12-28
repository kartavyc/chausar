import { mkdtempSync, realpathSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import type { Agent, Conversation, LinkedFolder, Terminal } from "../../src/contracts";
import { expect, test, type Stage } from "./fixtures";

async function setup(app: Stage) {
  const ws = await app.workspace("Kite desk");
  const first = (await app.call("agents.create", { name: "Ira" }, ws)) as Agent;
  const other = (await app.call("agents.create", { name: "Ira Patel" }, ws)) as Agent;
  await app.call("agents.update", { id: first.id, name: "Rina" }, ws);
  const chat = (await app.call(
    "conversations.create",
    { agent_ids: [first.id], title: "Kite colours" },
    ws,
  )) as Conversation;
  return { ws, first, other, chat };
}

test("browse only this agent’s own files and explicitly shared folders, then lose access live", async ({
  page,
  app,
}) => {
  const { ws, first, other } = await setup(app);
  const home = realpathSync(mkdtempSync(join(tmpdir(), "kite-shared-")));
  const separate = realpathSync(mkdtempSync(join(tmpdir(), "kite-shared-other-")));
  const button = (name: string) => page.getByRole("button", { name, exact: true });
  const grant = (a: Agent, dirs: string[]) => app.call("agents.update", { id: a.id, extra_dirs: dirs }, ws);
  const link = (name: string, disk_path: string) => app.call("files.link_folder", { name, disk_path }, ws);
  try {
    writeFileSync(join(home, "brief.txt"), "Team brief for the kites");
    writeFileSync(join(separate, "separate.txt"), "Only for another agent");
    await link("Kite team", home);
    await link("Other work", separate);
    await grant(first, [home]);
    await grant(other, [home]);
    await app.call("files.write", { path: first.dir + "/Designs/blue.txt", text: "Sky blue paper" }, ws);
    await app.call("files.write", { path: other.dir + "/private.txt", text: "Other work" }, ws);
    const elsewhere = await app.workspace("Paper desk");
    const similar = (await app.call("agents.create", { name: "Ira" }, elsewhere)) as Agent;
    expect(similar.dir).toBe(first.dir);
    await app.call(
      "files.write",
      { path: similar.dir + "/wrong-desk.txt", text: "Other workspace" },
      elsewhere,
    );
    await app.open(page, "/agents/" + first.id, ws);
    await page.getByRole("radio", { name: "Files", exact: true }).click();
    await expect(button("Designs")).toBeVisible();
    await expect(button("wrong-desk.txt")).toHaveCount(0);
    await button("Designs").click();
    await button("blue.txt").click();
    await expect(page.getByText("Sky blue paper")).toBeVisible();
    await button("Back to folder").click();
    await button("Back to folder").click();
    await expect(button("Designs")).toBeVisible();
    await expect(button("Back to folder")).toHaveCount(0);
    await expect(button("Other work")).toHaveCount(0);
    await expect(button("private.txt")).toHaveCount(0);
    await button("Kite team").click();
    await button("brief.txt").click();
    await expect(page.getByText("Team brief for the kites")).toBeVisible();
    await grant(first, []);
    await expect(page.getByText(/shared folder is no longer available/)).toBeVisible();
    await expect(page.getByText("Team brief for the kites")).toHaveCount(0);
    await expect(button("Kite team")).toHaveCount(0);
    await button("Own folder").click();
    await expect(button("Designs")).toBeVisible();
    await page.goto(app.url + "/agents/" + other.id + "?tab=files&path=" + first.dir);
    await expect(button("private.txt")).toBeVisible();
    await expect(button("Designs")).toHaveCount(0);
    await button("Kite team").click();
    await expect(button("brief.txt")).toBeVisible();
    await app.call("files.unlink_folder", { name: "Kite team" }, ws);
    await link("Kite team", separate);
    await expect(page.getByText(/shared folder is no longer available/)).toBeVisible();
    await expect(button("brief.txt")).toHaveCount(0);
    await expect(button("separate.txt")).toHaveCount(0);
    await app.call("agents.update", { id: other.id, hidden: true }, ws);
    await expect(page.getByText("Agent files are unavailable here.")).toBeVisible();
    await expect(page.getByRole("radio", { name: "Files", exact: true })).toHaveCount(0);
  } finally {
    // The engine is shared with other tests. Remove its links before deleting their targets.
    const links = (await app.call("files.linked", {}, ws)) as LinkedFolder[];
    for (const { name } of links) await app.call("files.unlink_folder", { name }, ws);
    rmSync(home, { recursive: true, force: true });
    rmSync(separate, { recursive: true, force: true });
  }
});

test("direct chat opens an owner shell only on request, reattaches and closes without typing or changing the draft", async ({
  page,
  app,
}) => {
  const { ws, first, other, chat } = await setup(app);
  const calls: string[] = [];
  page.on("websocket", (socket) =>
    socket.on("framesent", ({ payload }) => {
      const { op } = JSON.parse(String(payload));
      if (op?.startsWith("terminals.")) calls.push(op);
    }),
  );
  const button = (name: string) => page.getByRole("button", { name, exact: true });
  const panel = page.getByRole("region", { name: "Agent terminal", exact: true });
  const editor = page.locator("textarea[data-message]");
  const sessions = () => app.call("terminals.list", {}, ws) as Promise<Terminal[]>;
  const show = async () => {
    await button("More for this conversation").click();
    await page.getByRole("menuitem", { name: "Agent terminal" }).click();
    await expect(panel).toContainText(first.dir!);
  };
  await app.open(page, "/chat/" + chat.id, ws);
  await editor.fill("Keep this draft for Rina");
  await show();
  await expect(panel).toContainText("No terminal sessions yet.");
  expect(await sessions()).toEqual([]);
  const launch = button("Open a terminal in " + first.dir);
  try {
    await launch.click();
    await button("Create " + first.dir).click();
    await expect(button("Create " + first.dir)).toHaveCount(0);
    expect(await sessions()).toEqual([]);
    await launch.click();
    await expect(panel.locator(".xterm-helper-textarea")).toBeEditable();
    const active = await sessions();
    expect(active).toMatchObject([{ cwd: first.dir, kind: "shell", by: "owner" }]);
    await button("Close panel").click();
    await expect(editor).toHaveValue("Keep this draft for Rina");
    // Another direct chat on this workspace must not inherit the live shell.
    const second = (await app.call("conversations.create", { agent_ids: [other.id] }, ws)) as Conversation;
    const beside = await page.context().newPage();
    await beside.goto(
      app.url + "/chat/" + second.id + "?panel=agent-terminal:" + other.id + "&terminal=" + active[0]!.id,
    );
    const otherPanel = beside.getByRole("region", { name: "Agent terminal" });
    await expect(otherPanel).toContainText("No terminal sessions yet.");
    await expect(otherPanel.locator(".xterm-helper-textarea")).toHaveCount(0);
    await expect(otherPanel.getByRole("combobox", { name: "Session" })).toHaveCount(0);
    await beside.close();
    await show();
    await expect(panel.locator(".xterm-helper-textarea")).toHaveCount(0);
    await panel.getByRole("combobox", { name: "Session" }).click();
    await page.getByRole("option").click();
    await expect(panel.locator(".xterm-helper-textarea")).toBeEditable();
    expect((await sessions()).map((s) => s.id)).toEqual([active[0]!.id]);
    await button("Close terminal").click();
    await button("Stop").click();
    await expect.poll(sessions).toEqual([]);
    await expect(editor).toHaveValue("Keep this draft for Rina");
    await app.call("agents.update", { id: first.id, hidden: true }, ws);
    await expect(page.getByText("This terminal is unavailable here.")).toBeVisible();
    await expect(panel).toHaveCount(0);
    await page.goto(app.url + "/chat/" + chat.id + "?panel=agent-terminal:" + other.id);
    await expect(page.getByText("This terminal is unavailable here.")).toBeVisible();
    await expect(panel).toHaveCount(0);
    expect(calls.filter((op) => op === "terminals.open")).toHaveLength(2);
    expect(calls).not.toContain("terminals.input");
    expect(calls).not.toContain("terminals.run");
  } finally {
    for (const s of await sessions()) await app.call("terminals.close", { id: s.id }, ws);
  }
});

test("a viewer cannot use a copied terminal or agent files address", async ({ app, page }) => {
  const { ws, first, chat } = await setup(app);
  const { code } = (await app.call("devices.pair_start", { role: "viewer", workspaces: [ws] })) as {
    code: string;
  };
  const response = await fetch(app.url + "/api/pair", {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ code }),
  });
  const { ok } = (await response.json()) as { ok: { token: string } };
  await page.goto(app.url + "/#token=" + ok.token);
  await expect(page.locator("main").first()).toBeVisible();
  await page.goto(app.url + "/chat/" + chat.id + "?panel=agent-terminal:" + first.id);
  await expect(page.getByText("This terminal is unavailable here.")).toBeVisible();
  await expect(page.getByRole("region", { name: "Agent terminal" })).toHaveCount(0);
  await page.goto(app.url + "/agents/" + first.id + "?tab=files");
  await expect(page.getByText("Agent files are unavailable here.")).toBeVisible();
  await expect(page.getByRole("radio", { name: "Files", exact: true })).toHaveCount(0);
  expect(await app.call("terminals.list", {}, ws)).toEqual([]);
});
