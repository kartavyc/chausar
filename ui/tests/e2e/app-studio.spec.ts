/**
 * Local App Studio end-to-end tests against the real Chausar engine on temporary CHAUSAR_HOME
 * and CODEX_HOME, using only fictional sample projects and zero external network effects.
 */
import AxeBuilder from "@axe-core/playwright";
import type { Page } from "@playwright/test";
import { expect, KEYS, test } from "./fixtures";

async function go(page: Page, path: string) {
  await page.evaluate((to) => {
    history.pushState(null, "", to);
    dispatchEvent(new PopStateEvent("popstate"));
  }, path);
}

async function checkA11y(page: Page, label: string) {
  const { violations } = await new AxeBuilder({ page }).withTags(["wcag2a", "wcag2aa", "wcag22aa"]).analyze();
  expect(
    violations.map((v) => `${v.id}: ${v.nodes.map((n) => n.target.join(" ")).join(" | ")}`),
    label,
  ).toEqual([]);
}

test("opens from Files, creates distinct starter projects, interacts locally, isolates chat and survives reload", async ({
  page,
  app,
}) => {
  const ws = await app.workspace("Kaveri Fictional Studio");
  const externalUrls: string[] = [];
  page.on("request", (req) => {
    const url = req.url();
    if (/^https?:\/\//.test(url) && !/^https?:\/\/(?:127\.0\.0\.1|localhost)(?::\d+)?\//.test(url)) {
      externalUrls.push(url);
    }
  });

  await app.open(page, "/", ws);
  await go(page, "/files");
  await page.getByRole("button", { name: "App Studio" }).click();
  await expect(page.getByRole("heading", { name: "App Studio", level: 1 })).toBeVisible();
  await checkA11y(page, "app-studio-empty");

  // Create Project A (Order intake pad) with zero AI turns needed.
  await page.getByRole("button", { name: "New app project" }).first().click();
  await page.getByLabel("Project name").fill("Kaveri Tea Counter");
  await page.getByRole("button", { name: "Create project" }).click();
  await expect(page.getByRole("heading", { name: "Kaveri Tea Counter", level: 1 })).toBeVisible();

  // Exercise local preview interactions without touching external services.
  const boxesCounter = page.locator("[data-counter-id='boxes_counter']");
  await expect(boxesCounter).toHaveText("2");
  await page.getByRole("button", { name: "Increase Order boxes" }).click();
  await expect(boxesCounter).toHaveText("3");
  await page.getByLabel("Add item to pack").fill("Darjeeling gift box");
  await page.getByRole("button", { name: "Add item" }).click();
  await expect(page.getByText("Darjeeling gift box")).toBeVisible();
  await page.getByRole("button", { name: "Reset preview" }).click();
  await expect(boxesCounter).toHaveText("2");
  await expect(page.getByText("Darjeeling gift box")).toHaveCount(0);

  // Edit title and save version 2.
  await page.getByLabel("App title").fill("Kaveri Tea Desk");
  await page.getByLabel("Version note").fill("Renamed to Tea Desk");
  await page.getByRole("button", { name: "Save version" }).click();
  await expect(page.getByText("Version 2", { exact: true })).toBeVisible();

  // Send a project-specific message in Project A's dedicated chat.
  await page.getByRole("radio", { name: "Chat" }).click();
  await page.getByLabel("Message for this project").fill("Keep Kaveri notes private to this app");
  await page.getByRole("button", { name: "Send" }).click();
  await expect(page.getByText("Keep Kaveri notes private to this app")).toBeVisible();

  // Create Project B (Quick quote calculator) and verify strict isolation.
  await go(page, "/app-studio");
  await expect(page.getByText("Kaveri Tea Counter")).toBeVisible();
  await page.getByRole("button", { name: "New app project" }).click();
  await page.getByLabel("Project name").fill("Narmada Print Estimator");
  await page.getByRole("radio", { name: /Quick quote calculator/ }).click();
  await page.getByRole("button", { name: "Create project" }).click();
  await expect(page.getByRole("heading", { name: "Narmada Print Estimator", level: 1 })).toBeVisible();
  await expect(page.locator("[data-metric-id='metric_quote']")).toHaveText("INR 2500");

  // Project B's chat must not contain Project A's messages.
  await page.getByRole("radio", { name: "Chat" }).click();
  await expect(page.getByText("No project messages yet")).toBeVisible();
  await expect(page.getByText("Keep Kaveri notes private to this app")).toHaveCount(0);

  // Reload page completely and verify both projects reopen with their own state and conversations.
  await page.reload();
  await expect(page.getByRole("heading", { name: "Narmada Print Estimator", level: 1 })).toBeVisible();
  await page.getByRole("button", { name: "kaveri-tea-counter" }).click();
  await expect(page.getByRole("heading", { name: "Kaveri Tea Counter", level: 1 })).toBeVisible();
  await expect(page.getByRole("heading", { name: "Kaveri Tea Desk", level: 2 })).toBeVisible();
  await page.getByRole("radio", { name: "Chat" }).click();
  await expect(page.getByText("Keep Kaveri notes private to this app")).toBeVisible();

  expect(externalUrls).toEqual([]);
});

test("versions preview separately, guard concurrent edits and busy turns, restore and undo cleanly", async ({
  page,
  app,
}) => {
  const ws = await app.workspace("Version Guard Studio");
  await app.open(page, "/app-studio", ws);

  await page.getByRole("button", { name: "New app project" }).first().click();
  await page.getByLabel("Project name").fill("Vindhya Tracker");
  await page.getByRole("button", { name: "Create project" }).click();
  await expect(page.getByRole("heading", { name: "Vindhya Tracker", level: 1 })).toBeVisible();

  // Save version 2.
  await page.getByLabel("App title").fill("Vindhya V2");
  await page.getByRole("button", { name: "Save version" }).click();
  await expect(page.getByText("Version 2", { exact: true })).toBeVisible();

  // Preview version 1 in read-only mode without altering the saved file.
  await page.getByRole("radio", { name: "Versions" }).click();
  const v1Row = page.getByRole("listitem").filter({ has: page.getByText("Version 1", { exact: true }) });
  await v1Row.getByRole("button", { name: "Preview" }).click();
  await expect(page.getByText("Viewing version 1", { exact: true })).toBeVisible();
  await expect(page.getByRole("heading", { name: "Vindhya Tracker", level: 2 })).toBeVisible();

  // Confirm live saved file on engine is still version 2.
  const beforeExternal = (await app.call(
    "files.read",
    { path: "App Studio/vindhya-tracker/app.json" },
    ws,
  )) as { file: { version: number }; text: string };
  expect(beforeExternal.file.version).toBe(2);
  expect(beforeExternal.text).toContain("Vindhya V2");

  // Simulate an external concurrent edit (version 3) while UI still holds version 2.
  const externalBp = JSON.parse(beforeExternal.text) as { title: string };
  externalBp.title = "Concurrent External V3";
  await app.call(
    "files.write",
    {
      path: "App Studio/vindhya-tracker/app.json",
      text: JSON.stringify(externalBp, null, 2) + "\n",
      expect_version: 2,
      note: "External teammate edit",
    },
    ws,
  );

  // Attempting to restore version 1 while holding stale version 2 must be refused cleanly.
  await v1Row.getByRole("button", { name: "Restore" }).click();
  await expect(page.getByText(/Another edit was saved after version 2/)).toBeVisible();

  // Attempting to save an editor change while holding stale version 2 must also refuse to overwrite.
  await page.getByRole("radio", { name: "Edit" }).click();
  await page.getByLabel("App title").fill("Stale Local Edit");
  await page.getByRole("button", { name: "Save version" }).click();
  await expect(page.getByText(/This app changed elsewhere \(now version 3\)/)).toBeVisible();

  const afterStaleAttempts = (await app.call(
    "files.read",
    { path: "App Studio/vindhya-tracker/app.json" },
    ws,
  )) as { file: { version: number }; text: string };
  expect(afterStaleAttempts.file.version).toBe(3);
  expect(afterStaleAttempts.text).toContain("Concurrent External V3");

  // Reload latest syncs to version 3 without losing the concurrent edit, then restore version 1 as version 4.
  await page.getByRole("button", { name: "Reload latest" }).click();
  await expect(page.getByRole("heading", { name: "Concurrent External V3", level: 2 })).toBeVisible();
  await page.getByRole("radio", { name: "Versions" }).click();
  await page
    .getByRole("listitem")
    .filter({ has: page.getByText("Version 1", { exact: true }) })
    .getByRole("button", { name: "Restore" })
    .click();
  await expect(page.getByText("Version 4", { exact: true }).first()).toBeVisible();
  await expect(page.getByRole("heading", { name: "Vindhya Tracker", level: 2 })).toBeVisible();

  // Undo restore creates version 5 matching version 3 without losing history.
  await page.getByRole("button", { name: "Undo restore" }).click();
  await expect(page.getByText("Version 5", { exact: true }).first()).toBeVisible();
  await expect(page.getByRole("heading", { name: "Concurrent External V3", level: 2 })).toBeVisible();

  // Start a slow reply in the project's conversation and verify restore refuses while busy.
  await page.getByRole("radio", { name: "Chat" }).click();
  await page.getByLabel("Message for this project").fill("Write a long list for Vindhya");
  await page.getByRole("button", { name: "Send" }).click();
  await expect(page.getByText("Reply in progress")).toBeVisible();

  await page.getByRole("radio", { name: "Versions" }).click();
  await page
    .getByRole("listitem")
    .filter({ has: page.getByText("Version 1", { exact: true }) })
    .getByRole("button", { name: "Restore" })
    .click();
  await expect(
    page.getByText("Wait for the active chat reply to finish before restoring an earlier version."),
  ).toBeVisible();

  // Stop the reply so worker teardown stays clean.
  await page.getByRole("radio", { name: "Chat" }).click();
  const stopBtn = page.getByRole("button", { name: "Stop" });
  if (await stopBtn.isVisible()) await stopBtn.click();
});

test("reviews, restores and undoes a version of every project file", async ({ page, app }) => {
  const ws = await app.workspace("Whole Project Studio");
  await app.open(page, "/app-studio", ws);
  await page.getByRole("button", { name: "New app project" }).first().click();
  await page.getByLabel("Project name").fill("Aravalli Notes");
  await page.getByRole("button", { name: "Create project" }).click();
  await expect(page.getByRole("heading", { name: "Aravalli Notes", level: 1 })).toBeVisible();

  const file = (name: string) => `App Studio/aravalli-notes/${name}`;
  const text = async (name: string) =>
    ((await app.call("files.read", { path: file(name) }, ws)) as { text: string }).text;
  await app.call("files.write", { path: file("notes.md"), text: "First notes" }, ws);

  await page.getByRole("radio", { name: "Versions" }).click();
  await page.getByRole("button", { name: "Save project version" }).click();
  await expect(page.getByText("Project now", { exact: true })).toBeVisible();

  await app.call("files.write", { path: file("notes.md"), text: "Second notes" }, ws);
  await app.call("files.write", { path: file("drafts/idea.md"), text: "Added later" }, ws);

  const row = page.getByRole("listitem").filter({ hasText: "Saved project version" });
  await row.getByRole("button", { name: "Review changes" }).click();
  await expect(page.getByText("drafts/idea.md", { exact: true })).toBeVisible();
  await page.getByRole("button", { name: "Try this project version" }).click();
  const earlier = page.getByRole("region", { name: "App preview" }).filter({ hasText: "Viewing version 1" });
  await earlier.getByRole("button", { name: "Increase Order boxes" }).click();
  await expect(earlier.getByRole("spinbutton", { name: "Order boxes" })).toHaveAttribute(
    "aria-valuenow",
    "3",
  );
  await page.getByRole("button", { name: "Close preview", exact: true }).click();
  await expect(page.getByRole("spinbutton", { name: "Order boxes" })).toHaveAttribute("aria-valuenow", "2");
  const notes = page.getByRole("listitem").filter({ hasText: "notes.md" });
  await notes.getByRole("button", { name: "Show content" }).click();
  await expect(page.getByText("First notes", { exact: true })).toBeVisible();
  await expect(page.getByText("Second notes", { exact: true })).toBeVisible();
  await checkA11y(page, "app-studio-project-version-review");

  await page.getByRole("button", { name: "Restore project" }).click();
  await page.getByRole("dialog").getByRole("button", { name: "Restore project" }).click();
  await expect(page.getByText("The project as it was before the restore is still saved.")).toBeVisible();
  expect(await text("notes.md")).toBe("First notes");
  await expect(app.call("files.read", { path: file("drafts/idea.md") }, ws)).rejects.toThrow();

  await page.getByRole("button", { name: "Undo project restore" }).click();
  await page.getByRole("dialog").getByRole("button", { name: "Undo project restore" }).click();
  await expect.poll(() => text("notes.md")).toBe("Second notes");
  expect(await text("drafts/idea.md")).toBe("Added later");
});

test("runs bounded local tests, reports unsupported Godot runtime, scans secrets and works in Hindi at narrow width", async ({
  page,
  app,
}) => {
  const ws = await app.workspace("Tests and Locale Studio");

  // Seed an imported external Godot project cleanly in workspace files.
  await app.call(
    "files.write",
    {
      path: "App Studio/godot-demo/project.json",
      text: JSON.stringify(
        {
          schemaVersion: 1,
          slug: "godot-demo",
          name: "Godot Demo",
          description: "External engine test fixture",
          starterId: "imported",
          runtime: "godot",
          runtimeName: "Godot",
          conversationId: "",
          createdAt: 1700000000000,
          updatedAt: 1700000000000,
        },
        null,
        2,
      ),
    },
    ws,
  );
  await app.call(
    "files.write",
    {
      path: "App Studio/godot-demo/app.json",
      text: JSON.stringify(
        {
          schemaVersion: 1,
          title: "Godot Demo",
          subtitle: "Imported",
          accent: "slate",
          initialState: {},
          blocks: [],
          checks: [],
        },
        null,
        2,
      ),
    },
    ws,
  );

  // Verify unsupported Godot host message.
  await app.open(page, "/app-studio/godot-demo", ws);
  await expect(page.getByText("Preview unavailable")).toBeVisible();
  await page.getByRole("radio", { name: "Tests" }).click();
  await expect(page.getByText("Testing not supported here")).toBeVisible();
  await expect(page.getByText("Godot is unavailable in App Studio. No test ran.")).toBeVisible();
  await expect(page.getByText("Open this project in Godot to try it.")).toBeVisible();
  await expect(page.getByRole("button", { name: "Run all checks" })).toHaveCount(0);

  // Create a declarative project and run local interaction checks + safety scan.
  await go(page, "/app-studio");
  await page.getByRole("button", { name: "New app project" }).click();
  await page.getByLabel("Project name").fill("Satpura Shift Pad");
  await page.getByRole("button", { name: "Create project" }).click();
  await expect(page.getByRole("heading", { name: "Satpura Shift Pad", level: 1 })).toBeVisible();

  await page.getByRole("radio", { name: "Tests" }).click();
  await page.getByRole("button", { name: "Run all checks" }).click();
  await expect(page.getByText("Passed").first()).toBeVisible();

  // Trigger local secret scan without saving or sending anything outside.
  await page.getByRole("radio", { name: "Edit" }).click();
  await page.getByLabel("Subtitle").fill("Test key sk-fakesecret1234567890abcdef");
  await expect(page.getByText(/Looks like a saved secret/)).toBeVisible();
  await page.getByLabel("Subtitle").fill("Local counter helper");
  await expect(page.getByText("No secrets or unsafe markup found.")).toBeVisible();

  // Check narrow width (390x844) layout, accessibility and Hindi copy.
  await page.setViewportSize({ width: 390, height: 844 });
  await expect(page.getByRole("radio", { name: "Preview" })).toBeVisible();
  await page.getByRole("radio", { name: "Preview" }).click();
  await expect(page.getByText("Local preview only")).toBeVisible();
  const overflow = await page.evaluate(
    () => document.documentElement.scrollWidth - document.documentElement.clientWidth,
  );
  expect(overflow).toBeLessThanOrEqual(1);
  await checkA11y(page, "app-studio-narrow-en");

  // Switch language to Hindi and confirm localized UI renders cleanly.
  await page.evaluate(() => {
    const raw = localStorage.getItem("chausar.prefs");
    const prefs = raw ? JSON.parse(raw) : {};
    prefs.language = "hi";
    localStorage.setItem("chausar.prefs", JSON.stringify(prefs));
  });
  await page.reload();
  await expect(page.getByRole("radio", { name: "झलक" })).toBeVisible();
  await page.getByRole("radio", { name: "झलक" }).click();
  await expect(page.getByText("केवल स्थानीय झलक")).toBeVisible();
});

test("a project keeps its AI after reload and refuses a conversation copied from another project", async ({
  fresh,
  page,
}) => {
  fresh.ai.models = ["small-test-1", "gpt-5-fixture"];
  await fresh.call("providers.connect", { id: "openai", key: KEYS.good });
  fresh.ai.asked = [];
  const ws = await fresh.workspace("Lake Designs");
  const chat = page.getByRole("radio", { name: "Chat", exact: true });
  const choose = page.getByRole("button", { name: /AI for this chat$/ });
  const create = async (name: string) => {
    await fresh.open(page, "/app-studio", ws);
    await page.getByRole("button", { name: "New app project" }).first().click();
    await page.getByLabel("Project name").fill(name);
    await page.getByRole("button", { name: "Create project" }).click();
    await expect(page.getByRole("heading", { name, level: 1 })).toBeVisible();
    await chat.click();
    await expect(choose).toBeVisible();
  };
  await create("Morning Lake");
  await choose.click();
  const dialog = page.getByRole("dialog", { name: "AI for this chat" });
  await dialog.getByRole("combobox", { name: "AI", exact: true }).click();
  await page.getByRole("option", { name: "OpenAI", exact: true }).click();
  await dialog.getByRole("combobox", { name: "Model", exact: true }).click();
  await page.getByRole("option", { name: "gpt-5-fixture" }).click();
  await dialog.getByRole("button", { name: "Use for this chat" }).click();
  await expect(choose).toHaveAccessibleName(/gpt-5-fixture/);
  await page.reload();
  await chat.click();
  await expect(choose).toHaveAccessibleName(/gpt-5-fixture/);
  await create("Evening Lake");
  await expect(choose).not.toHaveAccessibleName(/gpt-5-fixture/);
  const read = async (slug: string) => {
    const path = "App Studio/" + slug + "/project.json";
    const { text } = (await fresh.call("files.read", { path }, ws)) as { text: string };
    return JSON.parse(text) as { conversationId: string };
  };
  const morning = await read("morning-lake");
  const evening = await read("evening-lake");
  expect(evening.conversationId).not.toBe(morning.conversationId);
  await fresh.call(
    "files.write",
    {
      path: "App Studio/evening-lake/project.json",
      text: JSON.stringify({ ...evening, conversationId: morning.conversationId }),
    },
    ws,
  );
  await page.reload();
  await chat.click();
  await expect(page.getByText("This project's chat is not available")).toBeVisible();
  await expect(choose).toHaveCount(0);
  await expect(page.getByLabel("Message for this project")).toHaveCount(0);
  await page.getByRole("button", { name: "Start a new project chat" }).click();
  await expect(choose).toBeVisible();
  const replacement = await read("evening-lake");
  expect([morning.conversationId, evening.conversationId]).not.toContain(replacement.conversationId);
  expect(await read("morning-lake")).toEqual(morning);
  expect(fresh.ai.asked).toEqual([]);
});

test("matches a tea shop's keyboard and pointer inputs, then retires results after an outside save", async ({
  page,
  app,
}) => {
  const ws = await app.workspace("Fictional packing desk");
  await app.open(page, "/app-studio", ws);
  await page.getByRole("button", { name: "New app project" }).first().click();
  await page.getByLabel("Project name").fill("Mint Tea Orders");
  await page.getByRole("button", { name: "Create project" }).click();

  const preview = page.getByRole("region", { name: "App preview" });
  const item = preview.getByLabel("Add item to pack");
  await item.fill("   ");
  await item.press("Enter");
  await expect(preview.getByRole("button", { name: "Add item" })).toBeDisabled();
  await item.fill("Nilgiri tea");
  await item.press("Enter");
  await preview.getByRole("radio", { name: "Open", exact: true }).click();
  await preview.getByRole("checkbox", { name: "Nilgiri tea" }).click();
  await expect(preview.locator("[data-metric-id=metric_open]")).toHaveText("1");
  await preview.getByRole("spinbutton", { name: "Order boxes" }).press("ArrowUp");
  await expect(preview.locator("[data-metric-id=metric_boxes]")).toHaveText("3");

  await page.setViewportSize({ width: 390, height: 844 });
  await page.getByRole("radio", { name: "Tests", exact: true }).click();
  const custom = page.getByRole("region", { name: "Custom local steps" });
  const choose = async (label: string, option: string) => {
    await custom.getByRole("combobox", { name: label }).click();
    await page.getByRole("option", { name: option, exact: true }).click();
  };
  const add = custom.getByRole("button", { name: "Add step" });
  await choose("Step action", "Add list item");
  await custom.getByLabel("Item text").fill("   ");
  await expect(add).toBeDisabled();
  await choose("Step action", "Type text");
  await custom.getByLabel("Text to type").fill("Nilgiri tea");
  await add.click();
  await choose("Step action", "Press Enter");
  await add.click();
  await choose("Step action", "Choose an option");
  await choose("Target control", "Show items");
  await choose("Choose an option", "Open");
  await add.click();
  await choose("Step action", "Check or uncheck a row");
  await custom.getByLabel("Visible row number").fill("2");
  await add.click();
  await choose("Step action", "Press up arrow");
  await add.click();
  await custom.getByRole("button", { name: "Run sequence" }).click();
  await expect(custom.getByText("Steps completed")).toBeVisible();
  await expect(custom.getByText("Items left to pack · 1", { exact: true })).toBeVisible();
  await expect(custom.getByText("Boxes · 3", { exact: true })).toBeVisible();
  await expect(custom.getByText("Passed")).toHaveCount(0);
  await page.getByRole("button", { name: "Run all checks" }).click();
  await expect(page.getByText("Passed", { exact: true })).toHaveCount(2);
  await checkA11y(page, "app-studio-input-narrow");
  expect(await custom.evaluate((el) => el.scrollWidth - el.clientWidth)).toBeLessThanOrEqual(1);

  const path = "App Studio/mint-tea-orders/app.json";
  const saved = (await app.call("files.read", { path }, ws)) as { text: string; file: { version: number } };
  expect(saved.text).not.toContain("Nilgiri tea");
  const bp = JSON.parse(saved.text);
  bp.initialState.boxes = 50;
  await app.call("files.write", { path, text: JSON.stringify(bp), expect_version: saved.file.version }, ws);
  await page.getByRole("button", { name: "Reload latest" }).click();
  await expect(page.getByText("Passed", { exact: true })).toHaveCount(0);
  await expect(custom.getByRole("button", { name: "Run sequence" })).toBeDisabled();
  await page.getByRole("button", { name: "Run all checks" }).click();
  await expect(page.getByText("Failed", { exact: true })).toBeVisible();
  await expect(page.getByText(/is at its limit/)).toBeVisible();
});

test("recognizes a Godot folder without either App Studio file and explains the next step after reload", async ({
  page,
  app,
}) => {
  const ws = await app.workspace("Fictional shop imports");
  await app.call(
    "files.write",
    { path: "App Studio/stock-room/project.godot", text: "config_version=5\n" },
    ws,
  );
  await app.open(page, "/app-studio", ws);
  await page.getByText("stock-room", { exact: true }).click();
  await page.getByRole("radio", { name: "Tests" }).click();
  await expect(page.getByText("Godot is unavailable in App Studio. No test ran.")).toBeVisible();
  await expect(page.getByText("Open this project in Godot to try it.")).toBeVisible();
  await expect(page.getByRole("button", { name: "Run sequence" })).toHaveCount(0);
  await page.evaluate(() => {
    const prefs = JSON.parse(localStorage.getItem("chausar.prefs") ?? "{}");
    localStorage.setItem("chausar.prefs", JSON.stringify({ ...prefs, language: "hi" }));
  });
  await page.reload();
  await expect(page.getByText("ऐप स्टूडियो में Godot उपलब्ध नहीं है। कोई जाँच नहीं चली।")).toBeVisible();
  await expect(page.getByText("इसे आज़माने के लिए प्रोजेक्ट को Godot में खोलें।")).toBeVisible();
  const files = (await app.call("files.list", { path: "App Studio/stock-room" }, ws)) as { name: string }[];
  expect(files.map((f) => f.name)).toEqual(["project.godot"]);
});
