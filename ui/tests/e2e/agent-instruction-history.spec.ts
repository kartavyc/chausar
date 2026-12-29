import type { Locator } from "@playwright/test";
import type { Agent, Input, Output } from "@/engine";
import { expect, test } from "./fixtures";
import { pairMember } from "./pair-member";

type History = Output<"agents.instruction_history">;
type Restore = Input<"agents.restore_instructions">;

async function chooseVersion(dialog: Locator, name: RegExp) {
  const picker = dialog.getByRole("combobox", { name: "Earlier version" });
  await expect(picker).toBeEnabled();
  await picker.press("Enter");
  await dialog.page().getByRole("option", { name }).press("Enter");
}

test("agent settings review exact earlier instructions by keyboard and restore a blank version", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("Print studio");
  const { id } = (await app.call("agents.create", { name: "Maya", instructions: "" }, ws)) as Agent;
  const read = () => app.call("agents.instruction_history", { id }, ws) as Promise<History>;
  const writes: Restore[] = [];
  page.on("websocket", (socket) => {
    socket.on("framesent", ({ payload }) => {
      const request = JSON.parse(String(payload));
      if (request.op === "agents.restore_instructions") writes.push(request.input);
    });
  });
  await app.open(page, `/agents?panel=agent-settings:${id}`, ws);
  const trigger = page.getByRole("button", { name: "Instruction history", exact: true });
  const dialog = page.getByRole("dialog", { name: "Instruction history", exact: true });
  const restore = dialog.getByRole("button", { name: "Restore instructions", exact: true });
  const field = page.getByRole("textbox", { name: "How it should work", exact: true });
  await trigger.press("Enter");
  await expect(dialog.getByText("No earlier instructions yet.")).toBeVisible();
  await expect(restore).toBeDisabled();
  await page.keyboard.press("Escape");
  await expect(trigger).toBeFocused();

  const first = "Check the proof.\nLog the count.";
  const second = "Log the <b>final</b> count.";
  for (const instructions of [first, second]) await app.call("agents.update", { id, instructions }, ws);
  await expect(field).toHaveValue(second);
  await field.fill(first);
  await field.blur();
  await expect.poll(read).toMatchObject({ current: first });
  await expect(trigger).toBeEnabled();

  await trigger.press("Enter");
  await chooseVersion(dialog, /^Version 2,/);
  await expect(dialog.getByRole("textbox", { name: "Current instructions" })).toHaveValue(first);
  await expect(dialog.getByRole("textbox", { name: "Earlier instructions" })).toHaveValue(first);
  await expect(restore).toBeDisabled();
  await expect(dialog.getByRole("status")).toContainText("These instructions are already saved.");
  await chooseVersion(dialog, /^Version 3,/);
  await expect(dialog.getByRole("textbox", { name: "Earlier instructions" })).toHaveValue(second);
  await chooseVersion(dialog, /^Version 1,/);
  await expect(dialog.getByRole("textbox", { name: "Earlier instructions" })).toHaveValue("");
  await expect(dialog.getByText("Empty field")).toBeVisible();
  const before = await read();
  expect(writes).toEqual([]);
  await restore.press("Enter");
  await expect(dialog).toBeHidden();
  await expect(trigger).toBeFocused();
  await expect(field).toHaveValue("");
  expect(writes).toEqual([{ id, version_id: before.versions[2]!.id, revision: before.revision }]);
  await expect.poll(read).toMatchObject({
    current: "",
    versions: [{ instructions: first, restored: true }, ...before.versions],
  });
  await trigger.press("Enter");
  await chooseVersion(dialog, /^Version 4, replaced by a restore/);
  await expect(dialog.getByRole("textbox", { name: "Earlier instructions" })).toHaveValue(first);
});

test("unsaved instructions block restore and a stale revision requires a new review", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("Proof studio");
  const { id } = (await app.call("agents.create", { name: "Tara", instructions: "First" }, ws)) as Agent;
  const update = (instructions: string) => app.call("agents.update", { id, instructions }, ws);
  const read = () => app.call("agents.instruction_history", { id }, ws) as Promise<History>;
  await update("Second");

  const attempts: Restore[] = [];
  await page.routeWebSocket("**/rpc", (socket) => {
    const engine = socket.connectToServer();
    socket.onMessage(async (raw) => {
      const request = JSON.parse(String(raw));
      if (request.op === "agents.restore_instructions") {
        attempts.push(request.input);
        if (attempts.length === 1) await update("Edited during restore");
      }
      engine.send(raw);
    });
  });
  await app.open(page, `/agents/${id}`, ws);
  const field = page.getByRole("textbox", { name: "How it should work" });
  const trigger = page.getByRole("button", { name: "Instruction history" });
  const dialog = page.getByRole("dialog", { name: "Instruction history" });
  const restore = dialog.getByRole("button", { name: "Restore instructions" });
  await expect(trigger).toBeEnabled();
  await field.fill("My unfinished draft");
  await expect(trigger).toBeDisabled();
  await update("Saved elsewhere");
  await field.blur();
  await expect(page.getByText("This field changed elsewhere. Your edit is still above.")).toBeVisible();
  await expect(field).toHaveValue("My unfinished draft");
  await expect(trigger).toBeDisabled();
  expect(attempts).toEqual([]);
  await page.getByRole("button", { name: "Use saved text", exact: true }).click();

  const before = await read();
  await trigger.click();
  await chooseVersion(dialog, /^Version 1,/);
  await expect(dialog.getByRole("textbox", { name: "Current instructions" })).toHaveValue("Saved elsewhere");
  await restore.click();
  await expect(dialog.getByRole("alert")).toContainText("Instructions changed elsewhere.");
  await expect(restore).toBeDisabled();
  await expect(dialog.getByRole("textbox", { name: "Earlier instructions" })).toHaveValue("First");
  expect(attempts).toEqual([{ id, version_id: before.versions[1]!.id, revision: before.revision }]);
  const latest = await read();
  expect(latest.current).toBe("Edited during restore");

  // The conflict response and the edit event each refresh the menu. A refresh can
  // disable the picker between focus and Enter. Reopen only if it stayed closed.
  const picker = dialog.getByRole("combobox", { name: "Earlier version" });
  const version = page.getByRole("option", { name: /^Version 1,/ });
  await expect(async () => {
    if (!(await version.isVisible())) await picker.press("Enter", { timeout: 1000 });
    await expect(version).toBeVisible({ timeout: 500 });
  }).toPass({ timeout: 7000 });
  await version.press("Enter");
  await expect(dialog.getByRole("textbox", { name: "Current instructions" })).toHaveValue(latest.current);
  await restore.click();
  await expect(dialog).toBeHidden();
  await expect(field).toHaveValue("First");
  expect(attempts[1]?.revision).toBe(latest.revision);
});

test("paused agents have no instruction history control", async ({ app, page }) => {
  const ws = await app.workspace("Typesetting studio");
  const { id } = (await app.call(
    "agents.create",
    { name: "Ravi", instructions: "Count proofs" },
    ws,
  )) as Agent;
  await app.open(page, `/agents/${id}`, ws);
  const trigger = page.getByRole("button", { name: "Instruction history" });
  await expect(trigger).toBeVisible();
  await app.call("agents.pause", { id }, ws);
  await expect(trigger).toHaveCount(0);
});

test("a workspace member can read the agent profile without requesting its instruction history", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("Print shop");
  const { id } = (await app.call("agents.create", { name: "Ravi", instructions: "Current" }, ws)) as Agent;
  await app.call("agents.update", { id, instructions: "Revised" }, ws);
  const member = await pairMember(app, ws);
  const requests: string[] = [];
  page.on("websocket", (socket) => {
    socket.on("framesent", ({ payload }) => requests.push(String(payload)));
  });
  await page.addInitScript(
    ([host, workspace]) => {
      localStorage.setItem("chausar.workspace", JSON.stringify({ [host]: workspace }));
      sessionStorage.setItem("chausar.window-workspace." + host, workspace);
    },
    [new URL(app.url).host, ws] as const,
  );
  await page.goto(`${app.url}/#token=${member.token}`);
  await expect(page.locator("main").first()).toBeVisible();
  await page.goto(`${app.url}/agents/${id}`);
  await expect(page.getByText("Only the owner can change this.")).toBeVisible();
  await expect(page.getByRole("button", { name: "Instruction history" })).toHaveCount(0);
  expect(requests.join("\n")).not.toContain("agents.instruction_history");
});
