import { readFile } from "node:fs/promises";
import type { Agent, Skill } from "../../src/contracts";
import { expect, KEYS, test } from "./fixtures";

test("copies a selection from a server ZIP into the current workspace for review", async ({
  fresh,
  second,
  page,
}) => {
  await fresh.call("providers.connect", { id: "openai", key: KEYS.good, base_url: fresh.ai.url });
  const source = await fresh.workspace("Print studio");
  const otherSource = await fresh.workspace("Binding studio");
  await second.call("providers.connect", { id: "openai", key: KEYS.good, base_url: second.ai.url });
  const target = await second.workspace("Proofing bench");
  const makeSkill = (name: string, workspace: string) =>
    fresh.call(
      "skills.save",
      { name, description: "Check a book proof", body: "Check each printed page." },
      workspace,
    ) as Promise<Skill>;
  const proof = await makeSkill("check-trim", source);
  const binding = await makeSkill("check-binding", otherSource);
  const reader = (await fresh.call(
    "agents.create",
    {
      name: "Proofreader",
      role: "Checks proofs",
      instructions: "Compare the crop marks.",
      skills: [proof.id],
    },
    source,
  )) as Agent;
  await fresh.call(
    "agents.create",
    {
      name: "Proofreader",
      role: "Checks proofs",
      instructions: "Check the binding.",
      skills: [(await makeSkill("check-trim", otherSource)).id],
    },
    otherSource,
  );
  await fresh.call(
    "routines.save",
    {
      title: "Thursday trim",
      paused: true,
      schedule: { cron: "15 9 * * 4", timezone: "Asia/Kolkata" },
      do: { agent_id: reader.id, prompt: "Review the next proof." },
    },
    source,
  );
  await fresh.call("agents.create", { name: "Binder", skills: [binding.id] }, otherSource);
  const retired = (await fresh.call("agents.create", { name: "Retired printer" }, source)) as Agent;
  await fresh.call("agents.archive", { id: retired.id }, source);
  await fresh.call("settings.set", { key: "browser.language", value: "hi" });
  const shared = { instructions: "Check the print run.\nपृष्ठ गिनें।", personality: "Use short paragraphs." };
  await fresh.call("agents.set_server_guidance", { revision: "", shared });
  const existing = (await second.call("agents.create", { name: "Proofreader" }, target)) as Agent;

  await fresh.call("messages.set_delivery_default", { join: false, revision: "initial" }, source);
  await fresh.open(page, "/settings", source);
  const search = page.getByRole("searchbox", { name: "Search settings" });
  await search.fill("Transfer agents between servers");
  await search.press("Enter");
  await expect(page.getByRole("group", { name: "Transfer agents between servers" })).toBeFocused();
  const section = page.getByRole("region", { name: "Transfer agents between servers" });
  const exportSettings = section.getByRole("checkbox", { name: "Include the server’s browser language" });
  await expect(exportSettings).not.toBeChecked();
  await exportSettings.check();
  const delivery = section.getByRole("checkbox", { name: "Include when new messages reach a busy agent" });
  await expect(delivery).not.toBeChecked();
  await delivery.check();
  const exportGuidance = section.getByRole("checkbox", {
    name: "Include server instructions and reply style",
  });
  await expect(exportGuidance).not.toBeChecked();
  await exportGuidance.check();
  const routines = section.getByRole("checkbox", { name: "Include recurring agent routines" });
  await expect(routines).not.toBeChecked();
  await routines.check();
  await section.getByRole("button", { name: "Prepare ZIP" }).click();
  await expect(section.getByText(/3 agents · 3 skills/)).toBeVisible();
  await expect(section.getByText("Settings in the ZIP · browser.language = hi")).toBeVisible();
  await expect(section.getByText(shared.instructions)).toBeVisible();
  await expect(section.getByText(shared.personality)).toBeVisible();
  await expect(section.getByText("Review the next proof.")).toBeVisible();
  const saving = page.waitForEvent("download");
  await section.getByRole("button", { name: "Download ZIP" }).click();
  const download = await saving;
  const archive = {
    name: download.suggestedFilename(),
    mimeType: "application/zip",
    buffer: await readFile(await download.path()),
  };

  await second.open(page, "/settings/data", target);
  await expect(section.getByRole("heading", { name: "Import into Proofing bench" })).toBeVisible();
  const input = section.getByLabel("Agent transfer ZIP");
  await input.setInputFiles(archive);
  const choose = section.getByRole("checkbox", { name: "Proofreader · Checks proofs · Print studio" });
  const other = section.getByRole("checkbox", { name: "Proofreader · Checks proofs · Binding studio" });
  const routine = section.getByRole("checkbox", { name: "Import paused routine · Thursday trim" });
  await expect(other).not.toBeChecked();
  await expect(section.getByText("Compare the crop marks.")).toBeVisible();
  await expect(section.getByText("Check the binding.")).toBeVisible();
  await expect(section.getByText("Review the next proof.")).toBeVisible();
  await expect(routine).toBeDisabled();
  const apply = section.getByRole("button", { name: "Import selection" });
  const includeSettings = section.getByRole("checkbox", { name: "Import the browser language" });
  const importGuidance = section.getByRole("checkbox", {
    name: "Import instructions and reply style for the whole server",
  });
  await expect(importGuidance).not.toBeChecked();
  await expect(section.getByText(shared.instructions)).toBeVisible();
  await expect(section.getByText(shared.personality)).toBeVisible();
  expect(await second.call("agents.server_guidance", {})).toMatchObject({ revision: "" });
  await expect(choose).not.toBeChecked();
  await expect(includeSettings).not.toBeChecked();
  await expect(section.getByRole("checkbox", { name: "Binder", exact: true })).toBeVisible();
  await expect(section.getByText("Retired printer")).toHaveCount(0);
  await expect(apply).toBeDisabled();
  const agents = async () =>
    ((await second.call("agents.list", {}, target)) as Agent[]).filter((agent) => !agent.lead);
  expect((await agents()).map((agent) => agent.id)).toEqual([existing.id]);

  await choose.check();
  await expect(routine).not.toBeChecked();
  await routine.check();
  const wait = section.getByRole("checkbox", {
    name: "For all workspaces, hold new messages until the next reply",
  });
  await expect(wait).not.toBeChecked();
  await includeSettings.check();
  await apply.click();
  await expect(section.getByText("Agents added · Proofreader 2")).toBeVisible();
  await expect(section.getByText("Skills added · check-trim")).toBeVisible();
  await expect(section.getByText("Settings added · browser.language = hi")).toBeVisible();
  await expect(section.getByText("Paused routines added · Thursday trim")).toBeVisible();
  const team = await agents();
  expect(await second.call("routines.list", {}, target)).toMatchObject([
    {
      title: "Thursday trim",
      state: "paused",
      next_at: null,
      do: { agent_id: team.find((agent) => agent.id !== existing.id)!.id, prompt: "Review the next proof." },
    },
  ]);
  expect(team).toHaveLength(2);
  expect(team.find((agent) => agent.id !== existing.id)).toMatchObject({
    name: "Proofreader 2",
    state: "paused",
    autonomy: "suggest",
  });
  const skills = (await second.call("skills.list", {}, target)) as Skill[];
  expect(skills.find((skill) => skill.name === "check-trim")).toMatchObject({
    proposed: { body: "Check each printed page." },
  });
  expect(skills.some((skill) => skill.name === "check-binding")).toBe(false);
  expect(await second.call("runs.list", {}, target)).toEqual([]);

  await input.setInputFiles(archive);
  await expect(choose).toBeVisible();
  await expect(includeSettings).toHaveCount(0);
  await expect(apply).toBeDisabled();
  await expect(importGuidance).not.toBeChecked();
  expect(await second.call("agents.server_guidance", {})).toMatchObject({ revision: "" });
  await expect(section.getByText("The last import from this ZIP finished here.")).toBeVisible();
  await expect(section.getByText("Agents added · Proofreader 2")).toBeVisible();
  expect(await second.call("messages.delivery_default", {}, target)).toMatchObject({ join: true });
  await wait.check();
  await importGuidance.check();
  await expect(apply).toBeDisabled();
  await section.getByRole("checkbox", { name: /I want to import from this ZIP again/ }).check();
  await apply.click();
  await expect(
    section.getByText("Settings added · Server instructions and style, Messages while an agent is working"),
  ).toBeVisible();
  expect(await second.call("messages.delivery_default", {}, target)).toMatchObject({ join: false });
  expect(await second.call("agents.server_guidance", {})).toMatchObject({ shared });
  await page.setViewportSize({ width: 360, height: 780 });
  await input.setInputFiles(archive);
  await expect(choose).toBeVisible();
  await expect(other).toBeVisible();
  await expect(routine).toBeDisabled();
  expect(await section.evaluate((el) => el.scrollWidth - el.clientWidth)).toBeLessThanOrEqual(1);
  await expect(section.getByText(/Its text will stay unchanged/)).toBeVisible();
  await expect(section.getByText(/already has a message delivery choice/)).toBeVisible();
  await expect(wait).toHaveCount(0);
  await expect(importGuidance).toHaveCount(0);
  await expect(apply).toBeDisabled();
});
