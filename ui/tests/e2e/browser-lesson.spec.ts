import { createServer } from "node:http";
import type { AddressInfo } from "node:net";
import type { Page } from "@playwright/test";
import type { Agent, Skill, SkillTeachingSession, Tab, WorkflowView } from "../../src/contracts";
import { expect, type Stage, test } from "./fixtures";

const site = createServer((_, res) => {
  res.setHeader("content-type", "text/html");
  res.end(
    '<title>Private candidate name</title><body style="height:3000px;margin:0"><input aria-label="Hidden job seeker" style="position:absolute;inset:0;width:95%;height:50%"></body>',
  );
});
test.beforeAll(async () => {
  await new Promise<void>((done) => site.listen(0, "127.0.0.1", done));
});
test.afterAll(() => site.close());
const url = () => "http://127.0.0.1:" + (site.address() as AddressInfo).port + "/PrivatePath?ticket=NoShare";

async function reviewLive(app: Stage, page: Page) {
  const ws = await app.workspace("Fictional workshop");
  const { id: hidden } = (await app.call("browser.open", { url: url() }, ws)) as Tab;
  await app.call("browser.ask_person", { tab: hidden, reason: "Private entry" }, ws);
  const { id: tab } = (await app.call("browser.open", { url: url() }, ws)) as Tab;
  await app.open(page, "/chat/new", ws);
  const box = page.getByRole("textbox", { name: /Message Chausar/ });
  await box.fill("Check before replying");
  await page.getByRole("button", { name: "Tools", exact: true }).click();
  await page.getByRole("menuitem", { name: "Teach a task", exact: true }).click();
  const show = "Show a task in the browser";
  await page.getByRole("button", { name: show }).click();
  const picker = page.getByRole("dialog", { name: show });
  const tabButton = picker.getByRole("button", { name: /127\.0\.0\.1/ });
  await expect(tabButton).toHaveCount(1);
  await tabButton.click();
  await picker.getByRole("button", { name: "Take over" }).click();
  const image = picker.getByRole("img", { name: /Live view of/ });
  await expect(image).toBeVisible({ timeout: 20000 });
  await picker.getByRole("button", { name: "Teach this task" }).click();
  await image.click({ position: { x: 35, y: 28 } });
  await page.keyboard.type("Sensitive");
  await picker.getByRole("button", { name: "Review 3 steps" }).click();
  const dialog = page.getByRole("dialog", { name: "Teach this task" });
  await expect(dialog.getByLabel("Step 1 instructions")).toHaveValue("");
  await dialog.getByLabel("Lesson name").fill("Check a listing");
  await dialog.getByLabel("What should the agent achieve?").fill("Find open roles");
  await dialog.getByLabel("Step 1 instructions").fill("Open the jobs board");
  await dialog.getByLabel("Step 2 instructions").fill("Choose search");
  await dialog.getByLabel("Step 3 instructions").fill("Enter the role");
  await dialog.getByRole("button", { name: "Review lesson" }).click();
  const review = page.getByRole("dialog", { name: "Review browser lesson" });
  const omitted = /127\.0\.0\.1|Sensitive|PrivatePath|Hidden job seeker|Private candidate|NoShare/;
  await expect(review).not.toContainText(omitted);
  return { review, omitted, box, ws, tab, hidden };
}

test("teach from chat on a regular tab and keep only reviewed steps in the original draft", async ({
  app,
  page,
}, info) => {
  test.setTimeout(90000);
  const { review, omitted, box, ws, tab, hidden } = await reviewLive(app, page);
  await page.screenshot({ path: info.outputPath("chat-live-review.png") });
  await review.getByRole("button", { name: "Propose a skill" }).click();
  await expect(review.getByRole("button", { name: "Review skill" })).toBeVisible();
  const skill = (await app.call("skills.get", { id: "check-a-listing" }, ws)) as Skill;
  expect(skill.state).toBe("draft");
  expect(skill.proposed?.body).toContain("Fill a field — Enter the role");
  expect(JSON.stringify(skill)).not.toMatch(omitted);
  await review.getByRole("button", { name: "Adapt in chat" }).click();
  await expect(box).toHaveValue(/Check before replying[\s\S]*Enter the role/);
  await expect(box).not.toHaveValue(omitted);
  await expect(page.getByRole("article", { name: "You said" })).toHaveCount(0);
  expect(await app.call("browser.tab", { tab }, ws)).toMatchObject({ state: "person" });
  expect(await app.call("browser.tab", { tab: hidden }, ws)).toMatchObject({ state: "asked" });
});
test("owner teaching uses action types only, retains the previous draft and never sends", async ({
  app,
  page,
}, info) => {
  test.setTimeout(90000);
  const ws = await app.workspace("Lesson test");
  const { id: tab } = (await app.call("browser.open", { url: url() }, ws)) as Tab;
  await app.call("browser.take", { tab }, ws);
  await app.open(page, "/chat/new", ws);
  const box = page.getByRole("textbox", { name: /Message/ }).last();
  await box.fill("Existing draft");
  await page.goto(app.url + "/browser?tab=" + tab);
  const image = page.getByRole("img", { name: /Live view of/ });
  await expect(image).toBeVisible({ timeout: 20000 });
  await page.getByRole("button", { name: "Teach this task" }).click();
  await image.click({ position: { x: 40, y: 50 } });
  await page.keyboard.type("Sensitive");
  await page.getByRole("button", { name: "Review 3 steps" }).click();
  const dialog = page.getByRole("dialog");
  await expect(dialog.getByRole("button", { name: "Review lesson" })).toBeDisabled();
  await dialog.getByLabel("Lesson name").fill("Screen new job listings");
  await dialog.getByLabel("What should the agent achieve?").fill("Find illustration roles");
  await dialog.getByLabel("Step 2 instructions").fill("Open job search");
  await dialog.getByLabel("Step 3 instructions").fill("Role to look for");
  await page.screenshot({ path: info.outputPath("live-review.png") });
  await dialog.getByRole("button", { name: "Review lesson" }).click();
  await expect(dialog).not.toContainText(/Sensitive|PrivatePath|Hidden job seeker|Private candidate|NoShare/);
  await dialog.getByRole("button", { name: "Adapt in chat" }).click();
  await expect(box).toHaveValue(/Existing draft[\s\S]*Role to look for/);
  await expect(box).not.toHaveValue(/Sensitive|PrivatePath|Hidden job seeker|Private candidate|NoShare/);
  await expect(page.getByRole("article", { name: "You said" })).toHaveCount(0);
});
test("a selected recording becomes a proposal and a manual draft after explicit review", async ({
  app,
  page,
}, info) => {
  test.setTimeout(90000);
  const ws = await app.workspace("Research");
  const { id: tab } = (await app.call("browser.open", { url: url() }, ws)) as Tab;
  await app.call("browser.scroll", { tab, dy: 350 }, ws);
  await app.open(page, "/browser?view=recordings&recording=" + tab, ws);
  await page.getByRole("button", { name: "Teach this task" }).click();
  const dialog = page.getByRole("dialog");
  await dialog.getByLabel("Lesson name").fill("Review illustration roles");
  await dialog.getByLabel("What should the agent achieve?").fill("Check {{ trigger.name }}");
  await expect(dialog.getByRole("button", { name: "Review lesson" })).toBeDisabled();
  await dialog.getByLabel("What should the agent achieve?").fill("Identify the three newest roles");
  await page.setViewportSize({ width: 390, height: 840 });
  await dialog.getByRole("button", { name: "Review lesson" }).click();
  await expect(dialog).toContainText("Scroll the page");
  await expect(dialog).not.toContainText(/PrivatePath|Hidden job seeker|Private candidate|NoShare/);
  await page.screenshot({ path: info.outputPath("lesson-mobile.png") });
  await dialog.getByRole("button", { name: "Propose a skill" }).click();
  await expect(dialog.getByRole("button", { name: "Review skill" })).toBeVisible();
  await expect(await app.call("skills.get", { id: "review-illustration-roles" }, ws)).toMatchObject({
    state: "draft",
    proposed: { version: 1 },
  });
  await dialog.getByRole("button", { name: "Review skill" }).click();
  await expect(page.getByRole("dialog", { name: "review-illustration-roles" })).toContainText(
    "Identify the three newest roles",
  );
  await page.keyboard.press("Escape");
  await dialog.getByRole("button", { name: "Save workflow draft" }).click();
  await dialog.getByRole("button", { name: "Open workflow" }).click();
  await expect(page).toHaveURL(/workflows\/wfl_/);
  const id = page.url().match(/wfl_\w+/)?.[0];
  const w = (await app.call("workflows.get", { id }, ws)) as WorkflowView;
  expect(w.state).toBe("draft");
  expect(w.definition.nodes?.[0]?.config?.on).toBe("manual");
  expect(w.problems.filter((p) => p.severity === "error")).toEqual([]);
  expect(w.definition.nodes?.map((n) => n.kind)).toEqual(["trigger", "agent", "end"]);
  expect(JSON.stringify(w.definition)).not.toMatch(/PrivatePath|NoShare|Hidden job seeker|Private candidate/);
});

test("a live lesson becomes an editable AI draft in its own resumable chat", async ({ app, page }, info) => {
  test.setTimeout(90000);
  app.ai.asked = [];
  const { review, omitted, box, ws, tab } = await reviewLive(app, page);
  const agent = (await app.call("agents.lead", {}, ws)) as Agent;
  const session = () =>
    app.call("skills.teaching_session", { id: agent.id }, ws) as Promise<SkillTeachingSession | null>;
  await review.getByRole("button", { name: "Edit steps" }).click();
  await page.getByLabel("Step 3 instructions").fill("Ask for the role each time");
  await page.getByRole("button", { name: "Review lesson", exact: true }).click();
  await page.setViewportSize({ width: 390, height: 844 });
  const ask = review.getByRole("button", { name: "Ask for a skill draft" });
  await expect(ask).toBeEnabled();
  await expect(review).toContainText("Chausar");
  expect(await review.evaluate((el) => el.scrollWidth <= el.clientWidth)).toBe(true);
  expect(await session()).toBeNull();
  expect(app.ai.asked).toEqual([]);
  const release = Promise.withResolvers<void>();
  const body = [
    "1. Ask which role to check and confirm the jobs board and account.",
    "2. Choose search and enter that role. Stop if the page differs.",
    "3. List matching open roles for review. Do not submit applications.",
  ].join("\n");
  app.ai.turns = [
    {
      when: "Ask for the role each time",
      steps: [
        async () => {
          await release.promise;
          return {
            tool: {
              name: "skills.save",
              input: { name: "check-open-roles", description: "When shortlisting jobs", body },
            },
          };
        },
        () => ({ text: "The shortlist procedure is ready for review." }),
      ],
    },
  ];
  const teaching = page.getByRole("dialog", { name: /Teach Chausar .* a skill/ });
  try {
    await ask.click();
    await expect(teaching).toContainText("Preparing your skill draft");
    await expect.poll(() => app.ai.asked?.length).toBe(1);
    const request = JSON.stringify(app.ai.asked);
    expect(request).toContain("Ask for the role each time");
    expect(request).toContain("quoted text");
    expect(request).not.toContain("Enter the role");
    expect(request).not.toContain("Check before replying");
    expect(request).not.toMatch(omitted);
    await teaching.getByRole("button", { name: "Continue later" }).click();
    await expect(box).toHaveValue("Check before replying");
  } finally {
    release.resolve();
  }
  const original = (await session())!.id;
  await page.reload();
  await page.getByRole("button", { name: "Tools", exact: true }).click();
  await page.getByRole("menuitem", { name: "Teach a task", exact: true }).click();
  await page.getByRole("button", { name: "Resume teaching" }).click();
  await expect(teaching).toContainText("Your draft is ready");
  await teaching.getByRole("button", { name: "Review skill proposal" }).click();
  const proposal = page.getByRole("dialog", { name: "check-open-roles" });
  await expect(proposal).toContainText("When shortlisting jobs");
  const visibleSheets = page.locator('[role="dialog"][data-state="open"]:visible');
  await expect(visibleSheets).toHaveCount(1);
  await page.keyboard.press("Escape");
  const reviewAgain = teaching.getByRole("button", { name: "Review skill proposal" });
  await expect(reviewAgain).toBeFocused();
  await expect(visibleSheets).toHaveCount(1);
  await page.keyboard.press("Escape");
  const resume = page.getByRole("button", { name: "Resume teaching" });
  await expect(resume).toBeFocused();
  await resume.click();
  await reviewAgain.click();
  await expect(visibleSheets).toHaveCount(1);
  const current = (await session())!;
  expect(current.id).toBe(original);
  const skill = () => app.call("skills.get", { id: current.proposal_id }, ws) as Promise<Skill>;
  expect(await skill()).toMatchObject({
    origin: "skill-teaching:" + original,
    state: "draft",
    proposed: { version: 1, body, files: [] },
  });
  await proposal.getByRole("button", { name: "Reword it first" }).click();
  const edited = body + "\n4. Flag missing closing dates.";
  await proposal.getByLabel("Its steps").fill(edited);
  expect((await skill()).current ?? null).toBeNull();
  await page.screenshot({ path: info.outputPath("lesson-ai-review-narrow.png") });
  await proposal.getByRole("button", { name: "Accept as reworded" }).click();
  await expect.poll(async () => (await skill()).current?.body).toBe(edited);
  expect(await session()).toBeNull();
  const after = (await app.call("agents.lead", {}, ws)) as Agent;
  expect(after.skills).toEqual(agent.skills);
  expect(after.tools).toEqual(agent.tools);
  expect(await app.call("browser.tab", { tab }, ws)).toMatchObject({ state: "person" });
});
