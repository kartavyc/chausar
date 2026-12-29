import type {
  Agent,
  MarketDetail,
  MarketEdition,
  MarketInstalled,
  MarketSubmission,
  MarketSubmissions,
  Routine,
  RoutineRow,
  Skill,
} from "../../src/contracts";
import type { Locator } from "@playwright/test";
import { expect, test } from "./fixtures";

const instructions = "Check each handoff note for a named owner and due date.";
const skillBodyV1 = "Verify that every handoff note names one owner.";
const skillBodyV2 = "Verify that every handoff note names one owner and a due date.";
const routinePrompt = "Check this week's handoff notes for missing owners.";
const routineTitle = "Friday handoff";

async function file(dialog: Locator, name: string) {
  await dialog.getByRole("combobox", { name: /Files/ }).click();
  await dialog.page().getByRole("option", { name, exact: true }).click();
  return dialog.locator("pre");
}

test("stale skill edits and resumed routines block submission until re-previewed", async ({ app, page }) => {
  const ws = await app.workspace("Checklist studio");
  const skill = (await app.call(
    "skills.save",
    { name: "review-checklist", description: "Check a handoff note.", body: skillBodyV1 },
    ws,
  )) as Skill;
  const disabledSkill = (await app.call(
    "skills.save",
    { name: "paused-checklist", description: "Disabled checklist.", body: skillBodyV1 },
    ws,
  )) as Skill;
  await app.call("skills.switch", { id: disabledSkill.id, on: false }, ws);
  const agent = (await app.call(
    "agents.create",
    { name: "Checklist editor", instructions, skills: [skill.id, disabledSkill.id] },
    ws,
  )) as Agent;
  const otherAgent = (await app.call("agents.create", { name: "Backup editor", instructions }, ws)) as Agent;
  const schedule = { cron: "0 9 * * 1", timezone: "UTC" };
  const routine = (await app.call(
    "routines.save",
    { title: routineTitle, schedule, do: { agent_id: agent.id, prompt: routinePrompt }, paused: true },
    ws,
  )) as Routine;
  await app.call(
    "routines.save",
    {
      title: "Active daily check",
      schedule,
      do: { agent_id: agent.id, prompt: "Check active notes." },
      paused: false,
    },
    ws,
  );
  await app.call(
    "routines.save",
    {
      title: "Backup checklist",
      schedule,
      do: { agent_id: otherAgent.id, prompt: "Check backup notes." },
      paused: true,
    },
    ws,
  );

  await app.open(page, "/market?view=shared", ws);
  await page.getByRole("button", { name: "New submission" }).click();
  const dialog = page.getByRole("dialog", { name: "New submission" });
  await dialog.getByRole("combobox", { name: "Kind" }).click();
  await page.getByRole("option", { name: "Agent", exact: true }).click();
  await dialog.getByRole("combobox", { name: "Which" }).click();
  await page.getByRole("option", { name: "Checklist editor", exact: true }).click();

  const skillChoice = dialog.getByRole("checkbox", { name: skill.name, exact: true });
  const routineChoice = dialog.getByRole("checkbox", { name: routineTitle, exact: true });
  await expect(skillChoice).toBeVisible();
  await expect(routineChoice).toBeVisible();
  await expect(skillChoice).not.toBeChecked();
  await expect(routineChoice).not.toBeChecked();
  for (const excluded of [disabledSkill.name, "Active daily check", "Backup checklist"]) {
    await expect(dialog.getByRole("checkbox", { name: excluded, exact: true })).toHaveCount(0);
  }

  await skillChoice.check();
  await routineChoice.check();
  await dialog.getByLabel("Release notes").fill("Adds handoff checklist and paused routine");
  await dialog.getByRole("button", { name: "Preview files" }).click();

  const files = page.getByRole("dialog", { name: "Check what will be shared" });
  await expect(await file(files, "template.json")).toContainText(skillBodyV1);
  await expect(files.locator("pre")).toContainText(routinePrompt);

  // Changing a selected skill after preview invalidates the reviewed fingerprint.
  await app.call(
    "skills.save",
    { name: skill.name, description: "Check a handoff note.", body: skillBodyV2 },
    ws,
  );
  await files.getByRole("button", { name: "Submit for review" }).click();
  await expect(
    page.getByText("This version changed or is no longer available. Open the list again.", { exact: true }),
  ).toBeVisible();
  await expect(files).toBeVisible();
  expect(await app.call("market.submissions", {}, ws)).toMatchObject({ items: [] });

  await files.getByRole("button", { name: "Back", exact: true }).click();
  await expect(skillChoice).toBeChecked();
  await expect(routineChoice).toBeChecked();
  await dialog.getByRole("button", { name: "Preview files" }).click();
  const refreshed = await file(files, "template.json");
  await expect(refreshed).toContainText(skillBodyV2);
  await expect(refreshed).not.toContainText(skillBodyV1);

  // Switching a selected routine on after preview makes the bundle ineligible until paused again.
  await app.call("routines.resume", { id: routine.id, hash: routine.hash }, ws);
  await files.getByRole("button", { name: "Submit for review" }).click();
  await expect(
    page.getByText("Check the agent, its assigned text skills and its paused routines before sharing."),
  ).toBeVisible();
  await expect(files).toBeVisible();
  expect(await app.call("market.submissions", {}, ws)).toMatchObject({ items: [] });

  await app.call("routines.pause", { id: routine.id }, ws);
  await files.getByRole("button", { name: "Back", exact: true }).click();
  await expect(routineChoice).toBeChecked();
  await dialog.getByRole("button", { name: "Preview files" }).click();
  await expect(await file(files, "template.json")).toContainText(skillBodyV2);
  await files.getByRole("button", { name: "Submit for review" }).click();
  await expect(files).toHaveCount(0);

  const history = (await app.call("market.submissions", {}, ws)) as MarketSubmissions;
  expect(history.items).toHaveLength(1);
  const pending = history.items[0]!;
  expect(pending.state).toBe("pending");
  const frozen = (await app.call(
    "market.review_files",
    { id: pending.id, fingerprint: pending.fingerprint },
    ws,
  )) as MarketEdition;
  expect(JSON.parse(frozen.files["template.json"]!)).toMatchObject({
    skills: [{ name: skill.name, body: skillBodyV2 }],
    routines: [{ title: routineTitle, schedule, prompt: routinePrompt, paused: true }],
  });
});

test("installed template skills stay draft and routines stay paused until reviewed in the UI", async ({
  app,
  page,
}) => {
  const source = await app.workspace("Template author");
  const recipient = await app.workspace("Recipient desk");
  const skill = (await app.call(
    "skills.save",
    { name: "handoff-check", description: "Verify handoff notes.", body: skillBodyV2 },
    source,
  )) as Skill;
  const agent = (await app.call(
    "agents.create",
    { name: "Handoff editor", instructions, skills: [skill.id] },
    source,
  )) as Agent;
  const schedule = { cron: "0 9 * * 5", timezone: "UTC" };
  const routine = (await app.call(
    "routines.save",
    { title: routineTitle, schedule, do: { agent_id: agent.id, prompt: routinePrompt }, paused: true },
    source,
  )) as Routine;
  const draft = {
    kind: "agent",
    item: agent.id,
    version: "1.0.0",
    changes: "Shares handoff checklist and paused routine",
    skill_ids: [skill.id],
    routine_ids: [routine.id],
  };
  const { fingerprint } = (await app.call("market.share_preview", draft, source)) as MarketEdition;
  const submission = (await app.call("market.submit", { draft, fingerprint }, source)) as MarketSubmission;
  await app.call(
    "market.review",
    { revision: { id: submission.id, fingerprint }, decision: "approve" },
    recipient,
  );
  const localAgent = (await app.call("agents.create", { name: "Local desk" }, recipient)) as Agent;

  await app.open(page, "/market?view=shared", recipient);
  await page.getByRole("button", { name: "Handoff editor", exact: true }).click();
  await page.getByRole("button", { name: "Install", exact: true }).click();
  const install = page.getByRole("dialog", { name: "Install Handoff editor?" });
  await install.getByRole("button", { name: "Install", exact: true }).click();
  const installedDialog = page.getByRole("dialog", { name: "Handoff editor is installed" });
  await expect(installedDialog).toBeVisible();
  await installedDialog.getByRole("button", { name: "Done", exact: true }).click();

  const ref = { kind: submission.kind, id: submission.package_id, source: submission.source };
  const installed = ((await app.call("market.get", ref, recipient)) as MarketDetail).installed!;
  const before = (await app.call(
    "market.installation",
    { installation: installed.installation },
    recipient,
  )) as MarketInstalled;
  expect(before.items.map(({ kind }) => kind)).toEqual(["agent", "skill", "routine"]);
  const [agentCopy, skillCopy, routineCopy] = before.items;
  expect(before.health).toMatchObject({
    state: "needs_you",
    words: "Review the skill before using it.",
  });

  // Before explicit review, the installed skill is still a draft and the routine stays paused.
  const details = page.getByRole("complementary", { name: "Details" });
  await expect(details.getByText("Review the skill before using it.")).toBeVisible();
  await expect(page.getByRole("button", { name: "Start first task" })).toHaveCount(0);
  expect(await app.call("skills.get", { id: skillCopy!.id }, recipient)).toMatchObject({
    name: skill.name,
    state: "draft",
    current: null,
    proposed: { body: skillBodyV2 },
  });
  const pausedRoutine = (await app.call("routines.get", { id: routineCopy!.id }, recipient)) as RoutineRow;
  expect(pausedRoutine).toMatchObject({ state: "paused", next_at: null });
  expect(pausedRoutine.hands).toHaveLength(1);

  // Explicitly review and accept the installed draft skill from the package panel.
  await details.getByRole("button", { name: "Open it", exact: true }).click();
  const skillDialog = page.getByRole("dialog", { name: skill.name });
  await expect(skillDialog).toContainText(skillBodyV2);
  await skillDialog.getByRole("button", { name: "Accept", exact: true }).click();
  await expect(skillDialog).toHaveCount(0);

  const acceptedSkill = (await app.call("skills.get", { id: skillCopy!.id }, recipient)) as Skill;
  expect(acceptedSkill).toMatchObject({
    state: "active",
    proposed: null,
    current: { body: skillBodyV2 },
  });
  expect(acceptedSkill.origin).toMatch(/^playbook:/);
  expect(await app.call("agents.get", { id: agentCopy!.id }, recipient)).toMatchObject({
    skills: [skillCopy!.id],
  });
  expect(((await app.call("agents.get", { id: localAgent.id }, recipient)) as Agent).skills).not.toContain(
    skillCopy!.id,
  );

  // Accepting the skill still leaves the installed routine paused until separately read and switched on.
  await expect(details.getByText("The routine is paused.")).toBeVisible();
  await details.getByRole("button", { name: "Open it", exact: true }).click();
  await expect(page.getByRole("heading", { name: routineTitle })).toBeVisible();
  await expect(page.getByText(/Switching it on makes it yours\./)).toBeVisible();

  await page.getByRole("button", { name: "Resume", exact: true }).click();
  const readFirst = page.getByRole("dialog", { name: `Switch "${routineTitle}" on?` });
  await expect(readFirst).toContainText("Someone else wrote this. Read it before you say yes");
  await expect(readFirst).toContainText(routinePrompt);
  await readFirst.getByRole("button", { name: "Not now", exact: true }).click();
  await expect(readFirst).toHaveCount(0);

  const stillPaused = (await app.call("routines.get", { id: routineCopy!.id }, recipient)) as RoutineRow;
  expect(stillPaused).toMatchObject({ state: "paused", next_at: null });
  expect(stillPaused.hands).toHaveLength(1);

  await page.getByRole("button", { name: "Resume", exact: true }).click();
  await readFirst.getByRole("button", { name: "Switch it on", exact: true }).click();
  await expect(readFirst).toHaveCount(0);

  const activeRoutine = (await app.call("routines.get", { id: routineCopy!.id }, recipient)) as RoutineRow;
  expect(activeRoutine).toMatchObject({ state: "active", hands: [] });
  expect(typeof activeRoutine.next_at).toBe("number");

  const after = (await app.call(
    "market.installation",
    { installation: installed.installation },
    recipient,
  )) as MarketInstalled;
  expect(after.health).toMatchObject({ state: "working", words: "Ready for work." });
});
