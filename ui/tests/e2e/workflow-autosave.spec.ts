/** Editing on a desktop window: nothing typed is lost, two writers are never merged unasked. */
import type { Page } from "@playwright/test";
import type { WorkflowView } from "../../src/contracts";
import { expect, KEYS, test, type Stage } from "./fixtures";

const steps = (title: string) => ({
  nodes: [
    {
      id: "start",
      title: "Sample arrives",
      kind: "trigger",
      config: { on: "manual" },
      position: { x: 0, y: 0 },
    },
    { id: "proof", title, kind: "end", config: { result: "Ready" }, position: { x: 360, y: 0 } },
  ],
  edges: [{ from: "start", to: "proof" }],
});

async function setup(app: Stage, name = "Proof desk") {
  const ws = await app.workspace(name);
  const w = (await app.call(
    "workflows.save",
    { title: "Check a print proof", definition: steps("Show proof") },
    ws,
  )) as WorkflowView;
  const get = (version?: number) =>
    app.call("workflows.get", { id: w.id, version }, ws) as Promise<WorkflowView>;
  const title = async (version?: number) =>
    (await get(version)).definition.nodes!.find((n) => n.id === "proof")!.title;
  /** Every version's name for the last step, oldest first. */
  const history = async () => {
    const list = (await app.call("workflows.versions", { id: w.id }, ws)) as { version: number }[];
    return Promise.all(list.map((v) => title(v.version)).reverse());
  };
  /** Another writer, such as a second window, saving over whatever is there. */
  const elsewhere = (name: string) => app.call("workflows.save", { id: w.id, definition: steps(name) }, ws);
  /** Saving never publishes and never starts anything. */
  const quiet = async () => {
    const now = (await get()) as WorkflowView & { live_version?: number | null };
    expect(now.live_version ?? null).toBeNull();
    expect(now.state).toBe("draft");
    expect(await app.call("workflows.runs", { workflow_id: w.id }, ws)).toMatchObject({ runs: [] });
  };
  return { ws, w, get, title, history, elsewhere, quiet };
}

/** Stand between the page and the engine: refuse saves, or hold the next one back. */
async function between(page: Page) {
  const gate = {
    refuse: false,
    hold: false,
    release: undefined as undefined | (() => void),
    operations: [] as string[],
  };
  await page.routeWebSocket("**/rpc", (socket) => {
    const server = socket.connectToServer();
    socket.onMessage((message) => {
      const frame = JSON.parse(String(message)) as { id: number; op?: string };
      if (frame.op) gate.operations.push(frame.op);
      if (frame.op === "workflows.save" && gate.refuse)
        socket.send(
          JSON.stringify({
            id: frame.id,
            error: { code: "invalid_input", message: "The test engine did not take this change." },
          }),
        );
      else if (frame.op === "workflows.save" && gate.hold) {
        gate.hold = false;
        gate.release = () => server.send(message);
      } else server.send(message);
    });
  });
  return gate;
}

const copies = (page: Page) =>
  page.evaluate(() => Object.keys(localStorage).filter((k) => k.startsWith("chausar.workflow-draft.")));

async function rename(page: Page, name: string, step = "Show proof") {
  const field = page.getByRole("textbox", { name: "Name of the step" });
  if (!(await field.isVisible())) await page.getByRole("main").getByText(step, { exact: true }).click();
  await field.fill(name);
}

test.beforeEach(async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
});

test("edits save by themselves, leave no copy behind and never publish or run", async ({ app, page }) => {
  const { ws, w, title, quiet } = await setup(app);
  await app.open(page, "/workflows/" + w.id, ws);
  await rename(page, "Show the signed proof");
  await expect.poll(() => title()).toBe("Show the signed proof");
  await expect.poll(() => copies(page)).toEqual([]);
  await page.reload();
  await expect(page.getByRole("main").getByText("Show the signed proof")).toBeVisible();
  await quiet();
});

test("a refused save is kept through a reload and comes back only when asked", async ({ app, page }) => {
  const { ws, w, title, quiet } = await setup(app);
  const gate = await between(page);
  await app.open(page, "/workflows/" + w.id, ws);
  const main = page.getByRole("main");
  gate.refuse = true;
  await rename(page, "Half finished proof");
  await expect(main.getByText("The workflow could not be saved.")).toBeVisible();
  await expect(main.getByText("Your changes are kept on this device.")).toBeVisible();

  await page.reload();
  const kept = main.getByRole("list", { name: "Changes kept on this device" });
  await expect(kept.getByText("Unsaved changes are kept on this device.")).toBeVisible();
  await expect(main.getByText("Show proof", { exact: true })).toBeVisible();
  await kept.getByRole("button", { name: "See what differs" }).click();
  await expect(kept).toContainText("Half finished proof");
  expect(gate.operations).not.toContain("workflows.diff");
  expect(await title()).toBe("Show proof");

  gate.refuse = false;
  await kept.getByRole("button", { name: "Bring them back" }).click();
  await expect.poll(() => title()).toBe("Half finished proof");
  await expect(kept).toHaveCount(0);
  await expect.poll(() => copies(page)).toEqual([]);
  await quiet();
});

test("another tab only offers a copy after its author closes the editor", async ({ app, page }) => {
  const { ws, w, title } = await setup(app);
  const gate = await between(page);
  await app.open(page, "/workflows/" + w.id, ws);
  gate.refuse = true;
  await rename(page, "Proof in the first tab");
  await expect(page.getByText("Your changes are kept on this device.")).toBeVisible();

  const secondTab = await page.context().newPage();
  await app.open(secondTab, "/workflows/" + w.id, ws);
  await expect(secondTab.getByRole("main").getByText("Show proof", { exact: true })).toBeVisible();
  const kept = secondTab.getByRole("list", { name: "Changes kept on this device" });
  await expect(kept).toHaveCount(0);
  await page.close();
  await secondTab.reload();
  await expect(kept).toBeVisible();
  expect(await title()).toBe("Show proof");
});

test("two writers: differences are shown and keeping mine leaves theirs in the history", async ({
  app,
  page,
}) => {
  const { ws, w, title, history, elsewhere, quiet } = await setup(app);
  const gate = await between(page);
  await app.open(page, "/workflows/" + w.id, ws);
  const main = page.getByRole("main");
  gate.hold = true;
  await rename(page, "My proof");
  await expect.poll(() => !!gate.release).toBe(true);
  await elsewhere("Their proof");
  gate.release!();
  const clash = main.getByRole("alert").filter({ hasText: "Someone else changed this workflow" });
  await expect(clash).toBeVisible();
  await clash.getByRole("button", { name: "See what differs" }).click();
  await expect(clash).toContainText("Their proof");
  await expect(clash).toContainText("My proof");
  expect(gate.operations).not.toContain("workflows.diff");
  expect(await title()).toBe("Their proof");

  await clash.getByRole("button", { name: "Keep mine" }).click();
  await expect.poll(() => title()).toBe("My proof");
  await expect(clash).toHaveCount(0);
  expect((await history()).slice(-2)).toEqual(["Their proof", "My proof"]);
  await quiet();
});

test("taking theirs keeps mine on this device until it is discarded", async ({ app, page }) => {
  const { ws, w, title, elsewhere } = await setup(app);
  const gate = await between(page);
  await app.open(page, "/workflows/" + w.id, ws);
  const main = page.getByRole("main");
  gate.hold = true;
  await rename(page, "My proof");
  await expect.poll(() => !!gate.release).toBe(true);
  await elsewhere("Their proof");
  gate.release!();
  await main.getByRole("button", { name: "Take theirs" }).click();
  const kept = main.getByRole("list", { name: "Changes kept on this device" });
  await expect(kept).toBeVisible();
  expect(await title()).toBe("Their proof");

  await page.reload();
  await expect(main.getByText("Their proof", { exact: true })).toBeVisible();
  await kept.getByRole("button", { name: "Discard" }).click();
  const sure = page.getByRole("dialog", { name: "Discard these unsaved changes?" });
  await sure.getByRole("button", { name: "Cancel" }).click();
  await expect(kept).toBeVisible();
  await kept.getByRole("button", { name: "Discard" }).click();
  await sure.getByRole("button", { name: "Discard" }).click();
  await expect(kept).toHaveCount(0);
  await expect.poll(() => copies(page)).toEqual([]);
  expect(await title()).toBe("Their proof");
});

test("going back to a version saves what was just typed first and removes nothing", async ({ app, page }) => {
  const { ws, w, title, history, quiet } = await setup(app);
  await app.call("workflows.save", { id: w.id, definition: steps("Second proof"), note: "Second" }, ws);
  const gate = await between(page);
  await app.open(page, "/workflows/" + w.id, ws);
  await page.getByRole("button", { name: "More", exact: true }).last().click();
  await page.getByRole("menuitem", { name: "Versions" }).click();
  await expect(page.getByRole("button", { name: "Version 1", exact: true })).toBeVisible();
  // Typed, and restored while the engine has not yet taken it.
  await page.getByRole("button", { name: "Close", exact: true }).click();
  gate.hold = true;
  await rename(page, "Typed just now", "Second proof");
  await page.getByRole("button", { name: "More", exact: true }).last().click();
  await page.getByRole("menuitem", { name: "Versions" }).click();
  await page.getByRole("button", { name: "Version 1", exact: true }).hover();
  await page.getByRole("button", { name: "More for version 1" }).click();
  await page.getByRole("menuitem", { name: "Bring this one back" }).click();
  await expect.poll(() => !!gate.release).toBe(true);
  expect(await history()).toEqual(["Show proof", "Second proof"]);
  gate.release!();
  await expect(page.getByText("Version 1 is back as the newest one.", { exact: true })).toBeVisible();
  await expect.poll(() => title()).toBe("Show proof");
  const kept = ["Show proof", "Second proof", "Typed just now", "Show proof"];
  expect(await history()).toEqual(kept);
  await page.getByRole("button", { name: "Undo", exact: true }).click();
  await expect.poll(() => title()).toBe("Typed just now");
  expect(await history()).toEqual([...kept, "Typed just now"]);
  await quiet();
});

test("only the latest 50 versions can be browsed or restored, even during review", async ({ app, page }) => {
  const { ws, w, get, title, quiet } = await setup(app);
  const save = (version: number) =>
    app.call(
      "workflows.save",
      { id: w.id, definition: steps("Proof " + version), note: "Proof " + version },
      ws,
    );
  // Versions 2 and 4 have the same graph, separated by a different edit.
  await save(2);
  await save(3);
  await save(2);
  for (let version = 5; version <= 50; version++) await save(version);
  const gate = await between(page);
  await app.open(page, "/workflows/" + w.id, ws);
  await page.getByRole("button", { name: "More", exact: true }).last().click();
  await page.getByRole("menuitem", { name: "Versions" }).click();
  const list = page.getByRole("list", { name: "Versions", exact: true });
  const rows = list.getByRole("button", { name: /^Version \d+$/ });
  const row = (n: number) => list.getByRole("button", { name: "Version " + n, exact: true });
  const menu = async (n: number) => {
    await row(n).hover();
    await list.getByRole("button", { name: "More for version " + n, exact: true }).click();
  };
  await expect(rows).toHaveCount(50);
  await expect(page.getByText("Showing the latest 50 versions.")).toBeVisible();
  await menu(1);
  await page.getByRole("menuitem", { name: "Preview version" }).click();
  const preview = page.getByRole("dialog", { name: "Preview version 1" });
  await expect(preview.getByText("Show proof", { exact: true })).toBeVisible();
  await save(51);
  await expect(preview.getByRole("alert")).toContainText("no longer among the latest 50");
  await expect(preview.getByRole("button", { name: "Bring this one back" })).toHaveCount(0);
  await preview.getByRole("button", { name: "Close", exact: true }).click();
  await expect(row(1)).toHaveCount(0);
  await expect(row(51)).toBeVisible();
  await expect(rows).toHaveCount(50);
  await expect(page.getByRole("button", { name: "Older versions" })).toHaveCount(0);
  expect(await app.call("workflows.versions", { id: w.id, before: 2 }, ws)).toEqual([]);
  await row(2).click();
  await expect(list.getByText("The previous version is outside this history.")).toBeVisible();
  expect(gate.operations).not.toContain("workflows.diff");
  expect(gate.operations).not.toContain("workflows.restore");
  await menu(2);
  await page.getByRole("menuitem", { name: "Bring this one back" }).click();
  await expect(page.getByText("Version 2 is back as the newest one.", { exact: true })).toBeVisible();
  await expect.poll(() => title()).toBe("Proof 2");
  expect((await get()).version).toBe(52);
  expect(await title(51)).toBe("Proof 51");
  await expect(row(2)).toHaveCount(0);
  await expect(row(52)).toBeVisible();
  await expect(rows).toHaveCount(50);

  // The draft can match an earlier graph. Restoring that graph still records a new version.
  await menu(4);
  await page.getByRole("menuitem", { name: "Preview version" }).click();
  const matching = page.getByRole("dialog", { name: "Preview version 4" });
  await expect(matching.getByText("This version matches the saved draft.")).toBeVisible();
  await matching.getByRole("button", { name: "Bring this one back" }).click();
  await expect.poll(async () => (await get()).version).toBe(53);
  await quiet();
});

test("a read-only version preview requires a fresh review when the draft changes elsewhere", async ({
  app,
  page,
}) => {
  const { ws, w, title, history, elsewhere, quiet } = await setup(app);
  await app.call("workflows.save", { id: w.id, definition: steps("Second proof"), note: "Second" }, ws);
  const gate = await between(page);
  await app.open(page, "/workflows/" + w.id, ws);
  await page.getByRole("button", { name: "More", exact: true }).last().click();
  await page.getByRole("menuitem", { name: "Versions" }).click();
  const dialog = page.getByRole("dialog", { name: "Preview version 1" });
  const preview = async () => {
    await page.getByRole("button", { name: "Version 1", exact: true }).hover();
    await page.getByRole("button", { name: "More for version 1" }).click();
    await page.getByRole("menuitem", { name: "Preview version" }).click();
    await expect(dialog.getByText("Show proof", { exact: true })).toBeVisible();
    await expect(dialog.getByText("Second proof", { exact: true })).toHaveCount(0);
    await expect(dialog.getByRole("button", { name: "Add a step" })).toHaveCount(0);
  };

  await preview();
  await dialog.getByRole("radio", { name: "Show as a list" }).click();
  await expect(dialog.getByRole("button", { name: /Show proof/ })).toBeVisible();
  expect(await title()).toBe("Second proof");
  await elsewhere("Changed while reviewing");
  await expect(dialog.getByRole("alert")).toContainText("The workflow changed during review");
  await expect(dialog.getByRole("button", { name: "Bring this one back" })).toBeDisabled();
  expect(gate.operations).not.toContain("workflows.restore");
  expect(gate.operations).not.toContain("workflows.save");

  await dialog.getByRole("button", { name: "Close", exact: true }).click();
  await preview();
  await dialog.getByRole("button", { name: "Bring this one back" }).click();
  await expect(dialog).toHaveCount(0);
  await expect.poll(history).toEqual(["Show proof", "Second proof", "Changed while reviewing", "Show proof"]);
  await quiet();
});

test("work typed while the engine is away is saved once it is back", async ({ fresh, page }) => {
  test.setTimeout(60_000);
  await fresh.call("providers.connect", { id: "openai", key: KEYS.good });
  const { ws, w, title, quiet } = await setup(fresh);
  await fresh.open(page, "/workflows/" + w.id, ws);
  const main = page.getByRole("main");
  await main.getByText("Show proof", { exact: true }).click();
  await fresh.kill();
  await rename(page, "Typed while away");
  await expect(main.getByText("Your changes are kept on this device.")).toBeVisible();
  expect(await copies(page)).toHaveLength(1);
  await fresh.restart();
  await expect.poll(() => title(), { timeout: 30_000 }).toBe("Typed while away");
  await expect(main.getByText("Your changes are kept on this device.")).toHaveCount(0);
  await expect.poll(() => copies(page)).toEqual([]);
  await quiet();
});

test("recovery and conflict choices read in Hindi", async ({ app, page }) => {
  const { ws, w, elsewhere } = await setup(app, "Hindi proof desk");
  await page.addInitScript(() => localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi" })));
  const gate = await between(page);
  await app.open(page, "/workflows/" + w.id, ws);
  const main = page.getByRole("main");
  const field = page.getByRole("textbox", { name: "कदम का नाम" });
  gate.hold = true;
  await main.getByText("Show proof", { exact: true }).click();
  await field.fill("मेरा प्रूफ़");
  await expect.poll(() => !!gate.release).toBe(true);
  await elsewhere("उनका प्रूफ़");
  gate.release!();
  await expect(main.getByText("आपके बदलते समय किसी और ने यह वर्कफ़्लो बदल दिया।")).toBeVisible();
  await expect(main.getByRole("button", { name: "देखें क्या अलग है" })).toBeVisible();
  await main.getByRole("button", { name: "उनका रखें" }).click();
  await expect(main.getByText("बिना सहेजे बदलाव इस डिवाइस पर रखे हैं।")).toBeVisible();
  await expect(main.getByRole("button", { name: "उन्हें वापस लाएँ" })).toBeVisible();
});
