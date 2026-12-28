import { mkdir, mkdtemp, readFile, realpath, rename, rm, stat, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { dirname, join, toNamespacedPath } from "node:path";
import type { Page } from "@playwright/test";
import type { Agent } from "../../src/contracts";
import { expect, KEYS, test, type Stage } from "./fixtures";

test.skip(!["darwin", "linux", "win32"].includes(process.platform), "Unsupported workspace host");

const profileText = "Check the delivery date.";
const changed = "The workspace instruction file changed. Reload it to review the latest version.";

async function managedFile(app: Stage, workspace: string, name: "AGENTS.md" | "CLAUDE.md", text: string) {
  const agent = (await app.call(
    "agents.create",
    { name: "Maya", instructions: profileText, tools: ["browser.snapshot"] },
    workspace,
  )) as Agent;
  expect(agent.dir).toMatch(/^Agents\/[^/\\]+$/);
  const path = join(app.home, "files", workspace, agent.dir!, name);
  if (process.platform === "win32") {
    // Node mode bits cannot create a protected Windows DACL. Seed through the real editor.
    const id = agent.id;
    const { revision } = (await app.call("agents.workspace_rules", { id }, workspace)) as {
      revision: string;
    };
    await app.call("agents.save_workspace_rules", { id, expected: revision, text }, workspace);
    if (name === "CLAUDE.md") await rename(join(dirname(path), "AGENTS.md"), path);
  } else {
    await mkdir(dirname(path), { recursive: true, mode: 0o700 });
    await writeFile(path, text, { mode: 0o600, flag: "wx" });
  }
  return {
    agent,
    path,
    readProfile: () => app.call("agents.get", { id: agent.id }, workspace) as Promise<Agent>,
  };
}

const openButton = (page: Page) =>
  page.getByRole("button", { name: "Workspace instruction file", exact: true });

test("the owner opens, saves and reviews a file before separately applying it", async ({
  page,
  fresh: app,
}) => {
  await app.call("providers.connect", { id: "openai", key: KEYS.good, base_url: app.ai.url });
  const workspace = await app.workspace("Print studio");
  const original = "# Print orders\nCheck the paper size.";
  const edited = "# Print orders\nConfirm the paper size with the customer.";
  const { agent, path, readProfile } = await managedFile(app, workspace, "AGENTS.md", original);
  await app.open(page, `/agents/${agent.id}`, workspace);

  const profile = page.getByRole("textbox", { name: "How it should work" });
  await expect(profile).toHaveValue(profileText);
  await openButton(page).click();
  const dialog = page.getByRole("dialog");
  const file = dialog.getByRole("textbox", { name: "File text" });
  const save = dialog.getByRole("button", { name: "Save file", exact: true });
  const review = dialog.getByRole("button", { name: "Review and apply", exact: true });
  await expect(dialog).toContainText(`${agent.dir}/AGENTS.md`);
  await expect(file).toHaveValue(original);
  await expect(save).toBeDisabled();

  await file.fill(edited);
  await expect(review).toBeDisabled();
  expect(await readFile(path, "utf8")).toBe(original);
  expect((await readProfile()).instructions).toBe(profileText);

  await save.click();
  await expect(review).toBeEnabled();
  await expect(save).toBeDisabled();
  expect(await readFile(path, "utf8")).toBe(edited);
  expect((await readProfile()).instructions).toBe(profileText);

  await review.click();
  await expect(dialog).toHaveAccessibleName("Review instructions for Maya");
  await expect(dialog.getByText("Saved version", { exact: true })).toBeVisible();
  await expect(dialog.getByText(profileText, { exact: true })).toBeVisible();
  await expect(dialog.getByText(edited, { exact: true })).toBeVisible();
  await dialog.getByRole("button", { name: "Back", exact: true }).click();
  await expect(file).toHaveValue(edited);
  expect((await readProfile()).instructions).toBe(profileText);

  await review.click();
  await dialog.getByRole("button", { name: "Apply to Maya", exact: true }).click();
  await expect(dialog).toBeHidden();
  await expect(profile).toHaveValue(edited);
  expect(await readProfile()).toMatchObject({ instructions: edited, tools: agent.tools });
  expect(await readFile(path, "utf8")).toBe(edited);
});

test("reload preserves the owner's draft after an external edit invalidates a save", async ({
  page,
  fresh: app,
}) => {
  await app.call("providers.connect", { id: "openai", key: KEYS.good, base_url: app.ai.url });
  const workspace = await app.workspace("Proof desk");
  const original = "Use the weekday schedule.";
  const external = "Use the weekend schedule.";
  const draft = "Check the schedule with the print lead.";
  const { agent, path, readProfile } = await managedFile(app, workspace, "CLAUDE.md", original);
  await app.open(page, `/agents/${agent.id}`, workspace);
  await openButton(page).click();
  const dialog = page.getByRole("dialog");
  const file = dialog.getByRole("textbox", { name: "File text" });
  const save = dialog.getByRole("button", { name: "Save file", exact: true });
  const review = dialog.getByRole("button", { name: "Review and apply", exact: true });
  const reload = dialog.getByRole("button", { name: "Reload file", exact: true });
  await expect(dialog).toContainText(`${agent.dir}/CLAUDE.md`);
  await expect(file).toHaveValue(original);

  await file.fill(draft);
  await writeFile(path, external);
  await save.click();
  await expect(dialog.getByRole("alert")).toContainText(changed);
  await expect(file).toHaveValue(draft);
  await expect(save).toBeDisabled();
  expect(await readFile(path, "utf8")).toBe(external);

  await reload.click();
  await expect(file).toHaveValue(external);
  await expect(dialog.getByText("Your unsaved file edits", { exact: true })).toBeVisible();
  await expect(dialog.getByText(draft, { exact: true })).toBeVisible();
  await expect(save).toBeDisabled();
  await dialog.getByRole("button", { name: "Use my draft", exact: true }).click();
  await expect(file).toHaveValue(draft);
  await expect(review).toBeDisabled();
  expect(await readFile(path, "utf8")).toBe(external);

  await save.click();
  await review.click();
  await expect(dialog.getByText(draft, { exact: true })).toBeVisible();
  expect(await readFile(path, "utf8")).toBe(draft);

  const newer = "Ask the floor manager for today's schedule.";
  await writeFile(path, newer);
  await dialog.getByRole("button", { name: "Apply to Maya", exact: true }).click();
  await expect(dialog.getByRole("alert")).toContainText(changed);
  await expect(review).toBeDisabled();
  expect((await readProfile()).instructions).toBe(profileText);
  expect(await readFile(path, "utf8")).toBe(newer);
  await reload.click();
  await expect(file).toHaveValue(newer);
  await expect(review).toBeEnabled();
});

test("the desktop editor creates a private file and reviews the current file and profile before assigning it", async ({
  page,
  fresh: app,
}) => {
  await app.call("providers.connect", { id: "openai", key: KEYS.good, base_url: app.ai.url });
  const workspace = await app.workspace("Desktop Studio");
  const agent = (await app.call(
    "agents.create",
    { name: "Maya", instructions: profileText },
    workspace,
  )) as Agent;
  const id = agent.id;
  const path = join(app.home, "files", workspace, agent.dir!, "AGENTS.md");
  const readProfile = () => app.call("agents.get", { id }, workspace) as Promise<Agent>;
  await page.addInitScript(
    ({ url, token }) => {
      Object.assign(window, {
        __CHAUSAR__: { url, token, platform: "desktop" },
        __TAURI__: {
          core: { invoke: async () => {} },
          event: { listen: async () => () => {} },
        },
      });
    },
    { url: app.url, token: app.token },
  );
  await app.open(page, `/agents/${id}`, workspace);
  await openButton(page).click();
  const dialog = page.getByRole("dialog");
  const file = dialog.getByRole("textbox", { name: "File text" });
  const review = dialog.getByRole("button", { name: "Review and apply", exact: true });
  const reload = dialog.getByRole("button", { name: "Reload file", exact: true });
  const apply = dialog.getByRole("button", { name: "Apply to Maya", exact: true });
  await expect(dialog).toContainText(`${agent.dir}/AGENTS.md`);
  await expect(dialog).toContainText("Saving creates this file.");
  await expect(stat(path)).rejects.toMatchObject({ code: "ENOENT" });

  const edited = "Check the delivery address.";
  await file.fill(edited);
  await dialog.getByRole("button", { name: "Save file", exact: true }).click();
  await expect(review).toBeEnabled();
  if (process.platform === "win32") {
    // Reopening verifies the protected ACL on the published handle.
    expect(await app.call("agents.workspace_rules", { id }, workspace)).toMatchObject({ text: edited });
  } else {
    expect((await stat(path)).mode & 0o777).toBe(0o600);
  }
  expect((await readProfile()).instructions).toBe(profileText);
  await expect(dialog).toContainText("The saved file differs from this agent’s current instructions.");

  const external = "Confirm the stock count before replying.";
  await writeFile(path, external);
  await review.click();
  await expect(dialog.getByRole("alert")).toContainText(changed);
  await expect(apply).toHaveCount(0);
  await reload.click();
  await expect(file).toHaveValue(external);
  await review.click();
  await expect(dialog.getByText(profileText, { exact: true })).toBeVisible();

  const profileChange = "Wait for the afternoon stock count.";
  await app.call("agents.update", { id, instructions: profileChange }, workspace);
  await apply.click();
  await expect(dialog.getByRole("alert")).toContainText("This setting changed elsewhere.");
  expect((await readProfile()).instructions).toBe(profileChange);
  await reload.click();
  await review.click();
  await expect(dialog.getByText(profileChange, { exact: true })).toBeVisible();
  await expect(dialog.getByText(external, { exact: true })).toBeVisible();
  await apply.click();
  await expect(dialog).toBeHidden();
  await expect(page.getByRole("textbox", { name: "How it should work" })).toHaveValue(external);
  expect(await readFile(path, "utf8")).toBe(external);

  await openButton(page).click();
  await expect(dialog).toContainText("The saved file matches this agent’s current instructions.");
});

test("managed rules stay in their workspace even when an agent folder has the same name", async ({
  page,
  fresh: app,
}) => {
  await app.call("providers.connect", { id: "openai", key: KEYS.good, base_url: app.ai.url });
  const privateWorkspace = await app.workspace("Private studio");
  const sharedWorkspace = await app.workspace("Shared studio");
  const privateText = "Keep the unreleased kite design in the studio.";
  const sharedText = "Keep the display board up to date.";
  const own = await managedFile(app, privateWorkspace, "AGENTS.md", privateText);
  const shared = await managedFile(app, sharedWorkspace, "AGENTS.md", sharedText);
  expect(shared.agent.dir).toBe(own.agent.dir);

  await app.open(page);
  const switchTo = async (name: string) => {
    await page.getByRole("button", { name: /^Workspace: / }).click();
    await page.getByRole("menuitemcheckbox", { name, exact: true }).click();
    await expect(page.getByRole("button", { name: `Workspace: ${name}`, exact: true })).toBeVisible();
  };
  const file = page.getByRole("dialog").getByRole("textbox", { name: "File text" });
  const privateUrl = `${app.url}/agents/${own.agent.id}`;
  await switchTo("Private studio");
  await page.goto(privateUrl);
  await openButton(page).click();
  await expect(file).toHaveValue(privateText);
  await page.keyboard.press("Escape");
  await expect(file).toBeHidden();

  await switchTo("Shared studio");
  await page.goto(privateUrl);
  await expect(page.getByRole("main").getByRole("alert")).toContainText("That agent no longer exists.");
  await expect(openButton(page)).toHaveCount(0);
  await expect(app.call("agents.workspace_rules", { id: own.agent.id }, sharedWorkspace)).rejects.toThrow(
    "That agent no longer exists.",
  );

  await page.goto(`${app.url}/agents/${shared.agent.id}`);
  await openButton(page).click();
  await expect(file).toHaveValue(sharedText);
  expect(await readFile(own.path, "utf8")).toBe(privateText);
});

test("adding an external folder keeps the instruction editor in the agent’s working folder", async ({
  page,
  fresh: app,
}) => {
  await app.call("providers.connect", { id: "openai", key: KEYS.good, base_url: app.ai.url });
  const workspace = await app.workspace("Workshop");
  const original = "Check the workshop roster.";
  const { agent, path, readProfile } = await managedFile(app, workspace, "CLAUDE.md", original);
  const external = await mkdtemp(join(tmpdir(), "chausar-extra-"));
  try {
    const externalRules = join(external, "AGENTS.md");
    await writeFile(externalRules, "Check the exhibition roster.", { mode: 0o600, flag: "wx" });
    await app.open(page, `/agents/${agent.id}?tab=details`, workspace);
    const folder = page.getByRole("textbox", { name: "Add a folder on this computer" });
    await expect(folder).toHaveAccessibleDescription(`The agent’s working folder in Files is ${agent.dir}.`);
    await folder.fill(external);
    await page.getByRole("button", { name: "Add", exact: true }).click();
    await page.getByRole("button", { name: "Allow it", exact: true }).click();
    await expect
      .poll(async () => (await readProfile()).extra_dirs)
      .toEqual([toNamespacedPath(await realpath(external))]);
    await expect(folder).toHaveAccessibleDescription(`The agent’s working folder in Files is ${agent.dir}.`);

    await page.goto(`${app.url}/agents/${agent.id}`);
    await openButton(page).click();
    const dialog = page.getByRole("dialog");
    const file = dialog.getByRole("textbox", { name: "File text" });
    await expect(dialog).toContainText(`${agent.dir}/CLAUDE.md`);
    await expect(file).toHaveValue(original);
    const draft = "Check the signed workshop roster.";
    await file.fill(draft);
    await dialog.getByRole("button", { name: "Save file", exact: true }).click();
    await expect(dialog.getByRole("button", { name: "Review and apply", exact: true })).toBeEnabled();
    expect(await readFile(path, "utf8")).toBe(draft);
    expect(await readFile(externalRules, "utf8")).toBe("Check the exhibition roster.");
    expect((await readProfile()).instructions).toBe(profileText);
  } finally {
    await rm(external, { recursive: true, force: true });
  }
});
