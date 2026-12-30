import { readFileSync } from "node:fs";
import type { Page } from "@playwright/test";
import type { Agent, Pairing } from "../../src/contracts";
import { archive } from "../agent-zip";
import { expect, test, type Stage } from "./fixtures";
import { desktopComputers } from "./computers";
import { openSidebarTools } from "./sidebar-tools";

const rakazo = {
  version: 1,
  exportedAt: "2026-01-01T00:00:00Z",
  bot: {
    name: "Paper guide",
    description: "Helps choose paper",
    instructions: "Compare fictional paper samples.",
    model: "private-model",
    network: true,
    tools: ["dangerous-tool"],
  },
  memory: [{ text: "private-memory-marker" }],
  routines: [{ text: "private-routine-marker" }],
  files: [{ text: "private-file-marker" }],
  history: [{ text: "private-history-marker" }],
};

const grok = {
  format: "grok-bot-export",
  version: 1,
  bots: [
    {
      export_id: "bot-1",
      name: "Paper guide",
      title: "Sample reviewer",
      description: "Reviews samples",
      instructions: "Compare the samples.",
      apps: [
        {
          name: "Sample catalog",
          endpoint: "https://example.invalid/private-endpoint",
          headers: { Authorization: "fixture-secret-marker" },
        },
      ],
      model: "private-model",
      tools: ["dangerous-tool"],
      memory: "private-memory-marker",
    },
    { export_id: "bot-2", name: "Proof reader", instructions: "Check the proof." },
  ],
  groups: [{ name: "Print team", members: ["bot-1", "bot-2", "missing-bot"] }],
};

// A stored ZIP built in memory keeps the fixture self-contained and requires no ZIP package.
function storedZip(name: string, contents: string): Buffer {
  const filename = Buffer.from(name);
  const body = Buffer.from(contents);
  let crc = 0xffffffff;
  for (const byte of body) {
    crc ^= byte;
    for (let bit = 0; bit < 8; bit++) crc = (crc >>> 1) ^ (crc & 1 ? 0xedb88320 : 0);
  }
  crc = (crc ^ 0xffffffff) >>> 0;
  const local = Buffer.alloc(30);
  local.writeUInt32LE(0x04034b50, 0);
  local.writeUInt16LE(20, 4);
  local.writeUInt32LE(crc, 14);
  local.writeUInt32LE(body.length, 18);
  local.writeUInt32LE(body.length, 22);
  local.writeUInt16LE(filename.length, 26);
  const central = Buffer.alloc(46);
  central.writeUInt32LE(0x02014b50, 0);
  central.writeUInt16LE(20, 4);
  central.writeUInt16LE(20, 6);
  central.writeUInt32LE(crc, 16);
  central.writeUInt32LE(body.length, 20);
  central.writeUInt32LE(body.length, 24);
  central.writeUInt16LE(filename.length, 28);
  const end = Buffer.alloc(22);
  end.writeUInt32LE(0x06054b50, 0);
  end.writeUInt16LE(1, 8);
  end.writeUInt16LE(1, 10);
  end.writeUInt32LE(central.length + filename.length, 12);
  end.writeUInt32LE(local.length + filename.length + body.length, 16);
  return Buffer.concat([local, filename, body, central, filename, end]);
}

test("exports one reviewed Rakazo setup and reimports it as a restricted agent", async ({ app, page }) => {
  const ws = await app.workspace("Rakazo round trip");
  await app.call(
    "agents.create",
    {
      name: "Paper guide",
      description: "Original paper description",
      instructions: "Compare paper samples.",
      role: "role-not-for-export",
      personality: "personality-not-for-export",
    },
    ws,
  );
  await app.call("agents.create", { name: "Other agent", instructions: "other-agent-marker" }, ws);
  const agents = async () => (await app.call("agents.list", {}, ws)) as Agent[];
  await app.open(page, "/agents", ws);
  await expect.poll(async () => (await agents()).some((agent) => agent.lead)).toBe(true);
  const before = await agents();
  const launch = page.getByRole("button", { name: "Import or export agents" });
  await launch.click();
  const popup = page.getByRole("dialog", { name: "Import or export agents" });
  await popup.getByLabel("Agent to export").click();
  await page.getByRole("option", { name: "Paper guide", exact: true }).click();
  await popup.getByRole("button", { name: "Review Rakazo setup" }).click();
  const exportReview = page.getByRole("dialog", { name: "Review Rakazo setup" });
  await expect(exportReview.getByLabel("Name", { exact: true })).toHaveValue("Paper guide");
  await expect(exportReview.getByLabel("Description", { exact: true })).toHaveValue(
    "Original paper description",
  );
  await expect(exportReview.getByLabel("Instructions", { exact: true })).toHaveValue(
    "Compare paper samples.",
  );
  await exportReview.getByLabel("Name", { exact: true }).fill("Paper reviewer");
  await exportReview.getByLabel("Description", { exact: true }).fill("Reviews fictional paper.");
  await exportReview
    .getByLabel("Instructions", { exact: true })
    .fill("Compare paper and ask before ordering.");
  const downloadPromise = page.waitForEvent("download");
  await exportReview.getByRole("button", { name: "Download Rakazo setup" }).click();
  const download = await downloadPromise;
  expect(download.suggestedFilename()).toBe("bot-export.json");
  const text = readFileSync(await download.path(), "utf8");
  const manifest = JSON.parse(text);
  expect(manifest).toEqual({
    version: 1,
    exportedAt: expect.any(String),
    bot: {
      name: "Paper reviewer",
      description: "Reviews fictional paper.",
      instructions: "Compare paper and ask before ordering.",
    },
    memory: [],
    routines: [],
    files: [],
    history: [],
  });
  expect(new Date(manifest.exportedAt).toISOString()).toBe(manifest.exportedAt);
  expect(text).not.toMatch(/role-not-for-export|personality-not-for-export|other-agent-marker/);
  expect(await agents()).toEqual(before);

  await launch.click();
  await page.getByLabel("Agent file", { exact: true }).setInputFiles({
    name: download.suggestedFilename(),
    mimeType: "application/json",
    buffer: Buffer.from(text),
  });
  const importReview = page.getByRole("dialog", { name: "Review import" });
  await expect(importReview).toContainText("Rakazo bot setup");
  await expect(importReview.getByLabel("Name", { exact: true })).toHaveValue("Paper reviewer");
  await expect(importReview.getByLabel("Instructions", { exact: true })).toHaveValue(
    "Compare paper and ask before ordering.",
  );
  expect(await agents()).toHaveLength(before.length);
  await importReview.getByRole("button", { name: "Add one agent" }).click();
  await expect(page.getByRole("dialog", { name: "Agents added" })).toBeVisible();
  const after = await agents();
  expect(after).toHaveLength(before.length + 1);
  expect(after.find((agent) => agent.name === "Paper reviewer")).toMatchObject({
    description: "Reviews fictional paper.",
    instructions: "Compare paper and ask before ordering.",
    autonomy: "suggest",
    network: false,
    tools: ["view.show"],
    skills: ["@none"],
  });
  expect(await app.call("runs.list", {}, ws)).toEqual([]);
});

test("exports the agents of a group chat as one Rakazo ZIP and reviews the clashes on the way back", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("Rakazo group");
  const create = async (name: string, instructions: string) =>
    (await app.call("agents.create", { name, instructions }, ws)) as Agent;
  const guide = await create("Paper guide", "Compare paper samples.");
  const proof = await create("Proof reader", "Check the proof.");
  await create("Outside agent", "outside-group-marker");
  await app.call(
    "conversations.create",
    { title: "Print team", kind: "group", agent_ids: [guide.id, proof.id] },
    ws,
  );
  const agents = async () => (await app.call("agents.list", {}, ws)) as Agent[];
  await app.open(page, "/agents", ws);
  await expect.poll(async () => (await agents()).some((agent) => agent.lead)).toBe(true);
  const before = await agents();
  await page.getByRole("button", { name: "Import or export agents" }).click();
  const popup = page.getByRole("dialog", { name: "Import or export agents" });
  await popup.getByRole("button", { name: "Choose several agents" }).click();
  await popup.getByLabel("Tick the agents in a group chat").click();
  await page.getByRole("option", { name: "Print team", exact: true }).click();
  await popup.getByRole("button", { name: "Review group setup" }).click();
  const exportReview = page.getByRole("dialog", { name: "Review Rakazo setup" });
  await expect(exportReview.getByLabel("Name", { exact: true })).toHaveCount(2);
  const downloadPromise = page.waitForEvent("download");
  await exportReview.getByRole("button", { name: "Download Rakazo setup" }).click();
  const download = await downloadPromise;
  expect(download.suggestedFilename()).toBe("bot-exports.zip");
  const zip = readFileSync(await download.path());
  expect(zip.toString()).not.toContain("outside-group-marker");

  await page.getByRole("button", { name: "Import or export agents" }).click();
  await page.getByLabel("Agent file", { exact: true }).setInputFiles({
    name: download.suggestedFilename(),
    mimeType: "application/zip",
    buffer: zip,
  });
  const review = page.getByRole("dialog", { name: "Review import" });
  await expect(review).toContainText("2 names are already used or repeated.");
  await review.getByRole("checkbox", { name: "Include Proof reader 2" }).click();
  await review.getByRole("button", { name: "Add one agent" }).click();
  await expect(page.getByRole("dialog", { name: "Agents added" })).toBeVisible();
  const after = await agents();
  expect(after).toHaveLength(before.length + 1);
  // The original is untouched and the copy arrives restricted under its own name.
  expect(after.find((agent) => agent.id === guide.id)?.name).toBe("Paper guide");
  expect(after.find((agent) => agent.name === "Paper guide 2")).toMatchObject({
    instructions: "Compare paper samples.",
    autonomy: "suggest",
    network: false,
    tools: ["view.show"],
    skills: ["@none"],
  });
  expect(await app.call("runs.list", {}, ws)).toEqual([]);
});

test("reviews a Rakazo JSON profile, resolves a name conflict and persists only the reviewed profile", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("Rakazo import");
  await app.call("agents.create", { name: "Paper guide" }, ws);
  const agents = async () => (await app.call("agents.list", {}, ws)) as Agent[];
  await app.open(page, "/agents", ws);
  await expect.poll(async () => (await agents()).some((agent) => agent.lead)).toBe(true);
  const before = await agents();
  await page.getByRole("button", { name: "Import or export agents" }).click();
  await page.getByLabel("Agent file", { exact: true }).setInputFiles({
    name: "paper-export.json",
    mimeType: "application/json",
    buffer: Buffer.from(JSON.stringify(rakazo)),
  });
  const review = page.getByRole("dialog", { name: "Review import" });
  await expect(review.getByText("Rakazo bot setup")).toBeVisible();
  await expect(review).toContainText(
    "Memory, routines, files, conversation history and appearance stay behind",
  );
  await expect(review.getByLabel("Name", { exact: true })).toHaveValue("Paper guide 2");
  await review.getByLabel("Name", { exact: true }).fill("Paper guide");
  await expect(review.getByText("This name is already in use. Choose another name.")).toBeVisible();
  await expect(review.getByRole("button", { name: "Add one agent" })).toBeDisabled();
  await review.getByLabel("Name", { exact: true }).fill("Paper advisor");
  await review.getByLabel("Instructions", { exact: true }).fill("Review paper and ask before ordering.");
  await expect(review.getByLabel("Include model, tool and skill settings")).toHaveCount(0);
  expect(await agents()).toHaveLength(before.length);
  await review.getByRole("button", { name: "Add one agent" }).click();
  const added = page.getByRole("dialog", { name: "Agents added" });
  await expect(added).toBeVisible();
  await added.getByRole("button", { name: "Done" }).click();
  await page.reload();
  const saved = (await agents()).find((agent) => agent.name === "Paper advisor");
  expect(saved).toMatchObject({
    description: "Helps choose paper",
    instructions: "Review paper and ask before ordering.",
    autonomy: "suggest",
    network: false,
    tools: ["view.show"],
    skills: ["@none"],
  });
  expect(JSON.stringify(saved)).not.toMatch(
    /private-model|dangerous-tool|private-memory-marker|private-routine-marker|private-file-marker|private-history-marker/,
  );
  expect(await app.call("runs.list", {}, ws)).toEqual([]);
});

test("reviews Grok groups and app requirements without importing their configuration, and can cancel", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("Grok import");
  const agents = async () => (await app.call("agents.list", {}, ws)) as Agent[];
  await app.open(page, "/agents", ws);
  await expect.poll(async () => (await agents()).some((agent) => agent.lead)).toBe(true);
  const before = await agents();
  const launch = page.getByRole("button", { name: "Import or export agents" });
  const upload = () =>
    page.getByLabel("Agent file", { exact: true }).setInputFiles({
      name: "grok.json",
      mimeType: "application/json",
      buffer: Buffer.from(JSON.stringify(grok)),
    });
  await launch.click();
  await upload();
  const review = page.getByRole("dialog", { name: "Review import" });
  await expect(review).toContainText("Grok Bot setup");
  await expect(review).toContainText("Print team");
  await expect(review).toContainText("One member is missing from this export.");
  await expect(review).toContainText("Sample catalog");
  await expect(review).toContainText("Adding this agent creates no app connections or permissions.");
  await expect(review).not.toContainText(
    /fixture-secret-marker|private-endpoint|private-memory-marker|dangerous-tool/,
  );
  await expect(review.getByLabel("Include model, tool and skill settings")).toHaveCount(0);
  await page.keyboard.press("Escape");
  await expect(review).toHaveCount(0);
  expect(await agents()).toHaveLength(before.length);
  await launch.click();
  await upload();
  await review.getByRole("button", { name: "Add 2 agents" }).click();
  await expect(page.getByRole("dialog", { name: "Agents added" })).toBeVisible();
  const saved = (await agents()).filter((agent) => ["Paper guide", "Proof reader"].includes(agent.name));
  expect(saved).toHaveLength(2);
  expect(saved.find((agent) => agent.name === "Paper guide")).toMatchObject({
    role: "Sample reviewer",
    description: "Reviews samples",
    instructions: "Compare the samples.",
    autonomy: "suggest",
    network: false,
    tools: ["view.show"],
    skills: ["@none"],
  });
  expect(JSON.stringify(saved)).not.toMatch(
    /fixture-secret-marker|private-endpoint|private-memory-marker|private-model|dangerous-tool/,
  );
});

test("imports a Rakazo ZIP and shows the review in Hindi", async ({ app, page }) => {
  const ws = await app.workspace("ZIP import");
  const agents = async () => (await app.call("agents.list", {}, ws)) as Agent[];
  await page.addInitScript(() => localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi" })));
  await app.open(page, "/agents", ws);
  await expect.poll(async () => (await agents()).some((agent) => agent.lead)).toBe(true);
  await page.getByRole("button", { name: "एजेंट आयात या निर्यात करें" }).click();
  await page.getByLabel("एजेंट फ़ाइल", { exact: true }).setInputFiles({
    name: "bots.zip",
    mimeType: "application/zip",
    buffer: storedZip("paper-export.json", JSON.stringify(rakazo)),
  });
  const review = page.getByRole("dialog", { name: "लाने से पहले जाँचें" });
  await expect(review).toContainText("Rakazo बॉट सेटअप");
  await expect(review).toContainText("यादें, रूटीन, फ़ाइलें");
  await review.getByRole("button", { name: "एक एजेंट जोड़ें" }).click();
  await expect(page.getByRole("dialog", { name: "एजेंट जोड़े गए" })).toBeVisible();
  expect((await agents()).find((agent) => agent.name === "Paper guide")).toMatchObject({
    instructions: "Compare fictional paper samples.",
    network: false,
  });
});

test("imports a selected OpenBot profile without attaching workspace files or starting work", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("OpenBot profiles");
  await app.open(page, "/agents", ws);
  await importProofReader(app, page, ws);
});

test("the owner can import one OpenBot profile on a joined computer without changing the local team", async ({
  fresh,
  second,
  page,
}) => {
  const local = await fresh.workspace("Local printers");
  const remote = await second.workspace("Proofing room");
  const pairing = (await second.call("devices.pair_start", {
    name: "Proofing owner",
    role: "owner",
    every: true,
    origin: second.url,
  })) as Pairing;
  await desktopComputers(page, fresh, local, []);
  const button = (name: string) => page.getByRole("button", { name, exact: true });
  const workspaces = page.getByRole("button", { name: /^Workspace: / });
  await page.goto("http://tauri.localhost/");
  await button("Look around first").click();
  await workspaces.click();
  const here = () => fresh.call("agents.list", {}, local);
  const before = await here();
  await page.getByRole("menuitem", { name: "Join by invitation" }).click();
  await page.getByLabel("One-time invitation link").fill(pairing.url!);
  await button("Review invitation").click();
  await expect(page.getByText("Owner · You will have full administrative access.")).toBeVisible();
  await button("Join server").click();
  await button("Look around first").click();
  await workspaces.click();
  await page.getByRole("menuitemcheckbox", { name: "Proofing room", exact: true }).click();
  await expect(button("Workspace: Proofing room")).toBeVisible();
  await openSidebarTools(page);
  await page
    .getByRole("navigation", { name: "Main" })
    .getByRole("link", { name: "Agents", exact: true })
    .click();
  await importProofReader(second, page, remote);
  expect(await here()).toEqual(before);
  expect(await fresh.call("runs.list", {}, local)).toEqual([]);
});

async function importProofReader(app: Stage, page: Page, ws: string) {
  const agents = async () => (await app.call("agents.list", {}, ws)) as Agent[];
  await expect.poll(async () => (await agents()).some((agent) => agent.lead)).toBe(true);
  const before = await agents();
  const manifest = {
    format: "openbot-agent-import",
    version: 1,
    agents: [
      { key: "layout", name: "Layout", description: "Review the page." },
      {
        key: "review",
        name: "Proof reader",
        title: "Editor",
        description: "Check the proof.",
        skills: ["paper"],
        files: "agents/review/files",
        routines: [{ active: true, instruction: "private routine" }],
        memories: ["private memory"],
        network: true,
        autonomy: "full",
        tools: ["*"],
      },
    ],
  };
  await page.getByRole("button", { name: "Import or export agents" }).click();
  await page.getByLabel("Agent file", { exact: true }).setInputFiles({
    name: "profiles.zip",
    mimeType: "application/zip",
    buffer: Buffer.from(
      archive([
        { name: "openbot-import.json", body: JSON.stringify(manifest) },
        { name: "agents/review/skills/paper/SKILL.md", body: "private skill" },
        { name: "agents/review/files/INSTRUCTIONS.md", body: "private instructions" },
      ]),
    ),
  });
  const review = page.getByRole("dialog", { name: "Review import" });
  await expect(review.getByRole("button", { name: "Select agents to add" })).toBeDisabled();
  await review.getByRole("checkbox", { name: "Include Proof reader" }).click();
  await review.getByLabel("Instructions", { exact: true }).last().fill("Compare trim marks.");
  await expect(review).not.toContainText("private");
  expect(await agents()).toEqual(before);
  await review.getByRole("button", { name: "Add one agent" }).click();
  await expect(page.getByRole("dialog", { name: "Agents added" })).toBeVisible();
  const after = await agents();
  expect(after).toHaveLength(before.length + 1);
  expect(after.find((agent) => agent.name === "Proof reader")).toMatchObject({
    role: "Editor",
    instructions: "Compare trim marks.",
    tools: ["view.show"],
    skills: ["@none"],
    network: false,
    autonomy: "suggest",
    plan_first: true,
  });
  expect(await app.call("runs.list", {}, ws)).toEqual([]);
  expect(await app.call("routines.list", {}, ws)).toEqual([]);
  expect(await app.call("files.list", {}, ws)).toEqual([]);
}
