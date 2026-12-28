import type {
  Agent,
  MarketDetail,
  MarketEdition,
  MarketInstalled,
  MarketSubmission,
  MarketSubmissions,
  Routine,
  Skill,
} from "../../src/contracts";
import type { Locator } from "@playwright/test";
import { expect, test } from "./fixtures";

const instructions = "Check each brief for a clear next step.";
const skillBody = "List the next step and who owns it.";
const routinePrompt = "Review the weekly brief for a missing next step.";
const routineTitle = "Weekly brief review";

async function file(dialog: Locator, name: string) {
  await dialog.getByRole("combobox", { name: /Files/ }).click();
  await dialog.page().getByRole("option", { name, exact: true }).click();
  return dialog.locator("pre");
}

test("an agent release is reviewed, returned for changes, shared and withdrawn", async ({
  app,
  page,
  browser,
}) => {
  const ws = await app.workspace("Draft studio");
  const host = await app.workspace("Review studio");
  const skill = (await app.call(
    "skills.save",
    { name: "brief-check", description: "Review a brief.", body: skillBody },
    ws,
  )) as Skill;
  await app.call(
    "skills.save",
    { name: "unassigned-check", description: "Review a draft.", body: skillBody },
    ws,
  );
  const withFiles = (await app.call(
    "skills.save",
    {
      name: "brief-with-files",
      description: "Review a brief.",
      body: skillBody,
      files: [{ path: "sample.txt", text: "A fictional brief." }],
    },
    ws,
  )) as Skill;
  const agent = (await app.call(
    "agents.create",
    { name: "Brief editor", instructions, skills: [skill.id, withFiles.id] },
    ws,
  )) as Agent;
  const rgba = "c04488ff".repeat(96 * 96);
  const original = await app.call("agents.set_portrait", { id: agent.id, previous: "", rgba }, ws);
  const chat = (await app.call(
    "conversations.create",
    { title: "Private draft", agent_ids: [agent.id] },
    ws,
  )) as {
    id: string;
  };
  await app.call("messages.send", { conversation_id: chat.id, text: "Private fictional chat marker." }, ws);
  const schedule = { cron: "0 9 * * 1", timezone: "UTC" };
  const routine = (await app.call(
    "routines.save",
    { title: routineTitle, schedule, do: { agent_id: agent.id, prompt: routinePrompt }, paused: true },
    ws,
  )) as Routine;
  await app.call(
    "routines.save",
    {
      title: "Private chat routine",
      schedule,
      do: { agent_id: agent.id, prompt: routinePrompt, conversation_id: chat.id },
      paused: true,
    },
    ws,
  );
  const draft = { kind: "agent", item: agent.id, version: "1.0.0", changes: "First edition" };
  const preview = (await app.call("market.share_preview", draft, ws)) as MarketEdition;
  expect(preview.files["instructions.md"]).toBe(instructions);
  expect(preview.files["portrait.rgba"]).toBeUndefined();
  expect(JSON.parse(preview.files["template.json"]!)).toMatchObject({ skills: [], routines: [] });
  expect(JSON.stringify(preview.files)).not.toContain("Private fictional chat marker.");
  expect(JSON.stringify(preview.files)).not.toContain("Private draft");

  await app.open(page, "/market?view=shared", ws);
  const reviewer = await browser.newPage();
  await app.open(reviewer, "/market?view=shared", host);
  const queue = reviewer.getByRole("region", { name: "Review queue" });
  const review = reviewer.getByRole("dialog", { name: "Review version" });
  async function submit(includeParts: boolean) {
    await page.getByRole("button", { name: "New submission" }).click();
    const dialog = page.getByRole("dialog", { name: "New submission" });
    await dialog.getByRole("combobox", { name: "Kind" }).click();
    await page.getByRole("option", { name: "Agent", exact: true }).click();
    await dialog.getByRole("combobox", { name: "Which" }).click();
    await page.getByRole("option", { name: "Brief editor", exact: true }).click();
    const picture = dialog.getByRole("checkbox", { name: "Include this agent’s picture" });
    await expect(picture).not.toBeChecked();
    const skillChoice = dialog.getByRole("checkbox", { name: skill.name, exact: true });
    const routineChoice = dialog.getByRole("checkbox", { name: routineTitle, exact: true });
    await expect(skillChoice).toBeVisible();
    await expect(routineChoice).toBeVisible();
    await expect(skillChoice).not.toBeChecked();
    await expect(routineChoice).not.toBeChecked();
    for (const name of ["unassigned-check", withFiles.name, "Private chat routine"]) {
      await expect(dialog.getByRole("checkbox", { name, exact: true })).toHaveCount(0);
    }
    if (includeParts) {
      await picture.check();
      await skillChoice.check();
      await routineChoice.check();
    }
    await dialog
      .getByLabel("Release notes")
      .fill(includeParts ? "Adds the brief checklist and schedule" : "First edition");
    await dialog.getByRole("button", { name: "Preview files" }).click();
    const files = page.getByRole("dialog", { name: "Check what will be shared" });
    const portrait = files.getByRole("img", { name: "Agent picture" });
    await expect(portrait).toHaveCount(includeParts ? 1 : 0);
    const reviewed = includeParts ? await portrait.getAttribute("src") : null;
    if (includeParts) expect(reviewed).toMatch(/^data:image\/png;base64,/);
    await expect(await file(files, "instructions.md")).toHaveText(instructions);
    const template = await file(files, "template.json");
    await expect(template).toContainText(includeParts ? skillBody : '"skills": []');
    await expect(template).toContainText(includeParts ? routinePrompt : '"routines": []');
    const scanned = (await template.textContent())!;
    for (const local of [agent.id, skill.id, routine.id, chat.id, "Private draft"]) {
      expect(scanned).not.toContain(local);
    }
    await files.getByRole("button", { name: "Submit for review" }).click();
    await expect(files).toHaveCount(0);
    if (includeParts)
      await app.call("agents.set_portrait", { id: agent.id, previous: original, rgba: null }, ws);
    await reviewer.reload();
    await queue
      .getByRole("article")
      .filter({ hasText: "Draft studio" })
      .getByRole("button", { name: "Review version" })
      .click();
    const frozen = review.getByRole("img", { name: "Agent picture" });
    if (reviewed) await expect(frozen).toHaveAttribute("src", reviewed);
    else await expect(frozen).toHaveCount(0);
    await expect(await file(review, "template.json")).toHaveText(scanned);
    await review.getByRole("combobox", { name: "Decision" }).click();
  }
  await submit(false);
  await reviewer.getByRole("option", { name: /Clarify the instructions/ }).click();
  await review.getByLabel("Reason for changes").fill("Explain the expected next step.");
  await review.getByRole("button", { name: "Request changes" }).click();
  await expect(page.getByText("Explain the expected next step.")).toBeVisible();
  await submit(true);
  await reviewer.getByRole("option", { name: "Approve and share" }).click();
  await review.getByRole("checkbox").check();
  await review.getByRole("button", { name: "Approve and share" }).click();
  await expect(queue.getByText("No versions are waiting for review.")).toBeVisible();
  await expect(
    page.getByRole("main").getByRole("button", { name: "Brief editor", exact: true }),
  ).toBeVisible();
  const history = (await app.call("market.submissions", {}, ws)) as MarketSubmissions;
  const published = history.items.find((x) => x.state === "published")!;
  const ref = { kind: published.kind, id: published.package_id, source: published.source };
  const detail = (await app.call("market.get", ref, host)) as MarketDetail;
  const { files } = detail.about as Pick<MarketEdition, "files">;
  expect(files["portrait.rgba"]).toBe(rgba);
  expect(JSON.parse(files["template.json"]!)).toMatchObject({
    skills: [{ name: skill.name, body: skillBody }],
    routines: [{ title: routineTitle, schedule, prompt: routinePrompt, paused: true }],
  });
  await reviewer.getByRole("button", { name: "Brief editor", exact: true }).click();
  await reviewer.getByRole("button", { name: "Install", exact: true }).click();
  const install = reviewer.getByRole("dialog", { name: "Install Brief editor?" });
  await expect(install.getByRole("img", { name: "Agent picture" })).toBeVisible();
  await install.getByRole("button", { name: "Install", exact: true }).click();
  await expect(reviewer.getByRole("dialog", { name: "Brief editor is installed" })).toBeVisible();
  const installed = ((await app.call("market.get", ref, host)) as MarketDetail).installed!;
  const { items } = (await app.call(
    "market.installation",
    { installation: installed.installation },
    host,
  )) as MarketInstalled;
  expect(items.map(({ kind }) => kind)).toEqual(["agent", "skill", "routine"]);
  const [agentCopy, skillCopy, routineCopy] = items;
  expect(agentCopy!.id).not.toBe(agent.id);
  expect(skillCopy!.id).not.toBe(skill.id);
  expect(routineCopy!.id).not.toBe(routine.id);
  const copy = (await app.call("agents.get", { id: agentCopy!.id }, host)) as Agent;
  expect(copy.portrait).not.toBe(original);
  expect(await app.call("agents.portrait", { id: copy.id, revision: copy.portrait }, host)).toBe(rgba);
  expect(copy).toMatchObject({
    instructions,
    skills: [skillCopy!.id],
  });
  expect(await app.call("skills.get", { id: skillCopy!.id }, host)).toMatchObject({
    name: skill.name,
    state: "draft",
    current: null,
    proposed: { body: skillBody },
  });
  expect(await app.call("routines.get", { id: routineCopy!.id }, host)).toMatchObject({
    title: routineTitle,
    state: "paused",
    schedule,
    do: { agent_id: agentCopy!.id, prompt: routinePrompt },
  });
  await page.getByRole("button", { name: "Withdraw", exact: true }).click();
  await page
    .getByRole("dialog", { name: "Withdraw Brief editor 1.0.0?" })
    .getByRole("button", { name: "Withdraw" })
    .click();
  await expect(page.getByRole("main").getByRole("button", { name: "Brief editor", exact: true })).toHaveCount(
    0,
  );
  expect(await app.call("market.installation", { installation: installed.installation }, host)).toMatchObject(
    { items },
  );
  await reviewer.close();
});

test("sharing instructions alone gives the installed agent no skill access", async ({ app }) => {
  const ws = await app.workspace("Instructions studio");
  const recipient = await app.workspace("Reading studio");
  await app.call(
    "skills.save",
    { name: "local-check", description: "Check a local brief.", body: skillBody },
    recipient,
  );
  const agent = (await app.call("agents.create", { name: "Instructions desk", instructions }, ws)) as Agent;
  const draft = { kind: "agent", item: agent.id, version: "1.0.0", changes: "Shares the instructions" };
  const { fingerprint } = (await app.call("market.share_preview", draft, ws)) as MarketEdition;
  const submission = (await app.call("market.submit", { draft, fingerprint }, ws)) as MarketSubmission;
  await app.call(
    "market.review",
    { revision: { id: submission.id, fingerprint }, decision: "approve" },
    recipient,
  );
  const ref = { kind: submission.kind, id: submission.package_id, source: submission.source };
  const { content } = (await app.call("market.get", ref, recipient)) as MarketDetail;
  const { items } = (await app.call("market.install", { ...ref, content }, recipient)) as MarketInstalled;
  expect(items.map(({ kind }) => kind)).toEqual(["agent"]);
  expect(await app.call("agents.get", { id: items[0]!.id }, recipient)).toMatchObject({
    instructions,
    skills: ["@none"],
  });
});
