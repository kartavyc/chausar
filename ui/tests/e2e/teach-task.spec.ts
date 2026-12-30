import { join } from "node:path";
import { DatabaseSync } from "node:sqlite";
import type { Page } from "@playwright/test";
import type { Skill, WorkflowRunsPage, WorkflowsList, WorkflowView } from "../../src/contracts";
import { expect, type Stage, test } from "./fixtures";

const typed = {
  name: "Quote a banner order",
  goal: "Reply with a quote",
  example: "A made-up customer asks for ten banners",
  steps: "1. Read what was asked\n- Check the price list\n\nWrite the reply",
  result: "A short reply with the total",
};
const lesson = [
  "Goal",
  typed.goal,
  "",
  "Example",
  typed.example,
  "",
  "Steps",
  "1. Read what was asked",
  "2. Check the price list",
  "3. Write the reply",
  "",
  "Expected result",
  typed.result,
  "",
  "The example is only an illustration. If something differs or is missing, stop and ask. This lesson gives no extra access. Usual approvals still apply.",
].join("\n");

const composer = (page: Page) => page.getByRole("textbox", { name: /Message Chausar/ });
const teaching = (page: Page) => page.getByRole("dialog", { name: "Teach a task", exact: true });
const reviewing = (page: Page) => page.getByRole("dialog", { name: "Review task lesson", exact: true });
const browserTeaching = (page: Page) => page.getByRole("dialog", { name: "Teach this task", exact: true });
const browserReviewing = (page: Page) =>
  page.getByRole("dialog", { name: "Review browser lesson", exact: true });

const recordingUrl = "https://secretuser:secretpass@demo.invalid/private-path?token=secretval#hidden-anchor";
const privatePickerText =
  /secretuser|secretpass|\/private-path|token=secretval|#hidden-anchor|Private page title|PRIVATE|Hidden label/;
const privateLessonText =
  /demo\.invalid|secretuser|secretpass|\/private-path|token=secretval|#hidden-anchor|Private page title|PRIVATE|Hidden label/;
const browserLesson = {
  name: "Check illustration listings",
  goal: "Find illustration roles",
  step1: "Open the fictional jobs site",
  step2: "Enter a job title",
};
const browserLessonBody = [
  "Goal",
  browserLesson.goal,
  "",
  `1. Open the site — ${browserLesson.step1}`,
  `2. Fill a field — ${browserLesson.step2}`,
  "3. Stop for review",
  "",
  "Verify the site and account first. If the page differs, stop and ask. Let me enter private details. Stop before sending, publishing, applying, paying or deleting.",
].join("\n");

function seedRecording(home: string, ws: string, tab: string) {
  const db = new DatabaseSync(join(home, "chausar.sqlite"));
  try {
    db.exec("PRAGMA busy_timeout = 4000");
    db.prepare(
      "INSERT INTO browser_tabs(id,workspace_id,profile_id,url,title,state,created_at,updated_at) VALUES(?,?,'bprof_synthetic',?,?,'closed',1700000001000,1700000003000)",
    ).run(tab, ws, recordingUrl, "Private page title");
    const step = db.prepare(
      "INSERT INTO browser_steps(tab_id,workspace_id,action,url,actor,at) VALUES(?,?,?,?,'owner',?)",
    );
    for (const [index, op] of ["browser.open", "browser.type", "browser.pay"].entries()) {
      step.run(
        tab,
        ws,
        JSON.stringify({ op, input: { text: "PRIVATE", target: { name: "Hidden label" } } }),
        recordingUrl,
        1700000001000 + index * 1000,
      );
    }
  } finally {
    db.close();
  }
}

function appendRecordingStep(home: string, ws: string, tab: string, at: number) {
  const db = new DatabaseSync(join(home, "chausar.sqlite"));
  try {
    db.exec("PRAGMA busy_timeout = 4000");
    db.prepare(
      "INSERT INTO browser_steps(tab_id,workspace_id,action,url,actor,at) VALUES(?,?,?,?,'owner',?)",
    ).run(tab, ws, JSON.stringify({ op: "browser.scroll", input: { dy: 300 } }), recordingUrl, at);
  } finally {
    db.close();
  }
}

async function openRecordedLesson(page: Page) {
  const dialog = teaching(page);
  await dialog.getByRole("button", { name: "Use a browser recording", exact: true }).click();
  const picker = dialog.getByRole("combobox", { name: "Browser recording" });
  await expect(picker).toBeVisible();
  await expect(dialog.getByRole("button", { name: "Use these steps" })).toHaveCount(0);
  await picker.click();
  const option = page.getByRole("option", { name: /demo\.invalid.*3 steps/ });
  await expect(option).toBeVisible();
  await expect(option).not.toContainText(privatePickerText);
  await option.click();
  await dialog.getByRole("button", { name: "Use these steps", exact: true }).click();
  await expect(browserTeaching(page)).toBeVisible();
}

async function reviewRecordedLesson(page: Page) {
  const dialog = browserTeaching(page);
  const reviewButton = dialog.getByRole("button", { name: "Review lesson" });
  await expect(reviewButton).toBeDisabled();
  await expect(dialog).not.toContainText(privateLessonText);
  await expect(dialog.getByLabel("Step 1 instructions")).toHaveValue("");
  await expect(dialog.getByLabel("Step 2 instructions")).toHaveValue("");

  await dialog.getByLabel("Lesson name").fill(browserLesson.name);
  await dialog.getByLabel("What should the agent achieve?").fill(browserLesson.goal);
  await expect(reviewButton).toBeDisabled();

  await dialog.getByLabel("Step 1 instructions").fill(browserLesson.step1);
  await dialog.getByLabel("Step 2 instructions").fill(browserLesson.step2);
  await reviewButton.click();

  const review = browserReviewing(page);
  await expect(review).toBeVisible();
  await expect(review).toContainText(`1. Open the site — ${browserLesson.step1}`);
  await expect(review).toContainText(`2. Fill a field — ${browserLesson.step2}`);
  await expect(review).toContainText("3. Stop for review");
  await expect(review).not.toContainText(privateLessonText);
  await expect(review.getByRole("button", { name: "Save workflow draft" })).toHaveCount(0);
}

async function teach(page: Page) {
  await page.getByRole("button", { name: "Tools", exact: true }).click();
  await page.getByRole("menuitem", { name: "Teach a task", exact: true }).click();
  await expect(teaching(page)).toBeVisible();
}

async function fill(page: Page) {
  const dialog = teaching(page);
  await dialog.getByLabel("Lesson name").fill(typed.name);
  await dialog.getByLabel("What should the agent achieve?").fill(typed.goal);
  await dialog.getByLabel("Example you started with (optional)").fill(typed.example);
  await dialog.getByLabel("Steps you took, one per line").fill(typed.steps);
  await dialog.getByLabel("What a good result looks like (optional)").fill(typed.result);
}

/** Nothing was sent to a chat, no agent ran and the stand-in AI was never asked. */
async function expectNothingSent(app: Stage, page: Page, ws: string) {
  await expect(page.getByRole("article", { name: "You said" })).toHaveCount(0);
  expect(await app.call("conversations.list", {}, ws)).toEqual([]);
  expect(await app.call("runs.list", {}, ws)).toEqual([]);
  expect(app.ai.seen).toHaveLength(0);
}

const workflows = async (app: Stage, ws: string) =>
  ((await app.call("workflows.list", {}, ws)) as WorkflowsList).workflows;

const lessonSkills = async (app: Stage, ws: string) =>
  ((await app.call("skills.list", {}, ws)) as Skill[]).filter((s) => s.origin === "browser-lesson");

test("a taught task is appended to the chat draft and is not sent", async ({ app, page }) => {
  const ws = await app.workspace("Teach into a draft");
  await app.open(page, "/chat/new", ws);
  await composer(page).fill("Keep these words");
  await teach(page);
  await fill(page);
  await teaching(page).getByRole("button", { name: "Review lesson" }).click();
  await reviewing(page).getByRole("button", { name: "Adapt in chat" }).click();

  await expect(page.getByRole("dialog")).toHaveCount(0);
  await expect(composer(page)).toHaveValue(
    [
      "Keep these words",
      "Adapt this task lesson into a reusable checklist. Ask about missing details. Do not run it or save changes.",
      typed.name,
      lesson,
    ].join("\n\n"),
  );
  await expect(composer(page)).toBeFocused();
  await expectNothingSent(app, page, ws);
  expect(await workflows(app, ws)).toEqual([]);
});

test("discarding a typed lesson asks first and returns focus to the message box", async ({ app, page }) => {
  const ws = await app.workspace("Discard a lesson");
  await app.open(page, "/chat/new", ws);
  await composer(page).fill("Keep these words");
  await teach(page);
  await fill(page);
  const ask = page.getByRole("dialog", { name: "Discard this lesson?", exact: true });

  await teaching(page).getByRole("button", { name: "Close", exact: true }).click();
  await ask.getByRole("button", { name: "Cancel", exact: true }).click();
  await expect(teaching(page).getByLabel("Lesson name")).toHaveValue(typed.name);
  await expect(teaching(page).getByLabel("Steps you took, one per line")).toHaveValue(typed.steps);

  await teaching(page).getByRole("button", { name: "Close", exact: true }).click();
  await ask.getByRole("button", { name: "Discard", exact: true }).click();
  await expect(page.getByRole("dialog")).toHaveCount(0);
  await expect(composer(page)).toBeFocused();
  await expect(composer(page)).toHaveValue("Keep these words");

  // Opening it again starts empty.
  await teach(page);
  await expect(teaching(page).getByLabel("Lesson name")).toHaveValue("");
  await expectNothingSent(app, page, ws);
  expect(await workflows(app, ws)).toEqual([]);
});

test("a reviewed example is saved as an unpublished manual workflow", async ({ app, page }) => {
  const ws = await app.workspace("Teach a workflow");
  await app.open(page, "/chat/new", ws);
  await composer(page).fill("Keep these words");
  await teach(page);
  await fill(page);
  await teaching(page).getByRole("button", { name: "Review lesson" }).click();
  const review = reviewing(page);
  await expect(review).toContainText("2. Check the price list");
  // Reviewing alone saves nothing.
  expect(await workflows(app, ws)).toEqual([]);
  await review.getByRole("button", { name: "Save workflow draft" }).click();
  await expect(review.getByRole("button", { name: "Open workflow" })).toBeVisible();

  const saved = await workflows(app, ws);
  expect(saved).toHaveLength(1);
  const workflow = (await app.call("workflows.get", { id: saved[0]!.id }, ws)) as WorkflowView;
  expect(workflow).toMatchObject({ title: typed.name, description: typed.goal, state: "draft" });
  expect(workflow.live_version ?? null).toBeNull();
  expect(workflow.origin).toMatch(/^browser-lesson:[0-9a-f]{32}$/);
  expect(workflow.problems.filter((p) => p.severity === "error")).toEqual([]);
  expect(workflow.definition.nodes?.map((n) => n.kind)).toEqual(["trigger", "agent", "end"]);
  expect(workflow.definition.nodes?.[0]?.config).toEqual({ on: "manual" });
  expect(workflow.definition.nodes?.[1]?.config).toEqual({ prompt: lesson });

  await review.getByRole("button", { name: "Done", exact: true }).click();
  await expect(page.getByRole("dialog")).toHaveCount(0);
  await expect(composer(page)).toBeFocused();
  await expect(composer(page)).toHaveValue("Keep these words");
  expect(((await app.call("workflows.runs", { trials: true }, ws)) as WorkflowRunsPage).runs).toEqual([]);
  await expectNothingSent(app, page, ws);
});

test("a saved browser recording can be adapted in chat without importing private details", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("Teach from recording draft");
  await app.open(page, "/chat/new", ws);
  await composer(page).fill("Keep these words");
  await teach(page);

  const toggle = teaching(page).getByRole("button", { name: "Use a browser recording", exact: true });
  await expect(toggle).toHaveAttribute("aria-expanded", "false");
  await toggle.click();
  await expect(toggle).toHaveAttribute("aria-expanded", "true");
  await expect(teaching(page).getByRole("status")).toHaveText("No browser recordings in this workspace.");
  await toggle.click();
  await expect(toggle).toHaveAttribute("aria-expanded", "false");

  seedRecording(app.home, ws, "tab_lesson_adapt_" + ws);
  await openRecordedLesson(page);
  await reviewRecordedLesson(page);

  await browserReviewing(page).getByRole("button", { name: "Adapt in chat" }).click();
  await expect(page.getByRole("dialog")).toHaveCount(0);
  await expect(composer(page)).toHaveValue(
    [
      "Keep these words",
      "Adapt this browser lesson into a reusable checklist. Ask about missing details. Do not run it or save changes.",
      browserLesson.name,
      browserLessonBody,
    ].join("\n\n"),
  );
  await expect(composer(page)).not.toHaveValue(privateLessonText);
  await expect(composer(page)).toBeFocused();
  await expectNothingSent(app, page, ws);
  expect(await workflows(app, ws)).toEqual([]);
  expect(await lessonSkills(app, ws)).toEqual([]);
});

test("a saved browser recording proposes a draft skill without accepting it or saving a workflow", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("Teach from recording skill");
  seedRecording(app.home, ws, "tab_lesson_skill_" + ws);
  await app.open(page, "/chat/new", ws);
  await composer(page).fill("Keep these words");
  await teach(page);
  await openRecordedLesson(page);
  await reviewRecordedLesson(page);

  // Reviewing alone creates nothing.
  expect(await lessonSkills(app, ws)).toEqual([]);
  expect(await workflows(app, ws)).toEqual([]);

  const review = browserReviewing(page);
  await review.getByRole("button", { name: "Propose a skill" }).click();
  await expect(review.getByRole("button", { name: "Review skill" })).toBeVisible();
  await expect(review.getByRole("button", { name: "Propose a skill" })).toHaveCount(0);

  const proposed = (await app.call("skills.get", { id: "check-illustration-listings" }, ws)) as Skill;
  expect(proposed).toMatchObject({
    name: "check-illustration-listings",
    state: "draft",
    origin: "browser-lesson",
    proposed: { version: 1, description: browserLesson.goal, body: browserLessonBody },
  });
  expect(proposed.current ?? null).toBeNull();
  expect(JSON.stringify(proposed)).not.toMatch(privateLessonText);

  await review.getByRole("button", { name: "Review skill" }).click();
  const skillDialog = page.getByRole("dialog", { name: "check-illustration-listings", exact: true });
  await expect(skillDialog).toContainText(browserLesson.goal);
  await expect(skillDialog).toContainText(`Fill a field — ${browserLesson.step2}`);
  await expect(skillDialog).toContainText("Stop for review");
  await expect(skillDialog).not.toContainText(privateLessonText);
  await skillDialog.getByRole("button", { name: "Close", exact: true }).click();

  await review.getByRole("button", { name: "Done", exact: true }).click();
  await expect(teaching(page)).toBeVisible();
  await teaching(page).getByRole("button", { name: "Close", exact: true }).click();
  await expect(page.getByRole("dialog")).toHaveCount(0);
  await expect(composer(page)).toBeFocused();
  await expect(composer(page)).toHaveValue("Keep these words");

  const after = (await app.call("skills.get", { id: "check-illustration-listings" }, ws)) as Skill;
  expect(after.current ?? null).toBeNull();
  expect(await workflows(app, ws)).toEqual([]);
  await expectNothingSent(app, page, ws);
});

test("a changed browser recording refreshes before use and returning keeps typed steps", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("Stale recording lesson");
  const tab = "tab_lesson_stale_" + ws;
  seedRecording(app.home, ws, tab);
  await app.open(page, "/chat/new", ws);
  await teach(page);
  await fill(page);

  await teaching(page).getByRole("button", { name: "Use a browser recording", exact: true }).click();
  await teaching(page).getByRole("combobox", { name: "Browser recording" }).click();
  await page.getByRole("option", { name: /demo\.invalid.*3 steps/ }).click();
  const useSteps = teaching(page).getByRole("button", { name: "Use these steps", exact: true });
  await expect(useSteps).toBeVisible();

  appendRecordingStep(app.home, ws, tab, 1700000004000);
  await useSteps.click();
  await expect(teaching(page).getByRole("status")).toHaveText(
    "This recording has changed. Choose a recording again.",
  );
  await expect(useSteps).toHaveCount(0);

  await teaching(page).getByRole("combobox", { name: "Browser recording" }).click();
  await page.getByRole("option", { name: /demo\.invalid.*4 steps/ }).click();
  await useSteps.click();
  await expect(browserTeaching(page)).toBeVisible();
  await expect(browserTeaching(page)).toContainText("4 steps included");
  await expect(browserTeaching(page)).toContainText("4. Scroll the page");

  await browserTeaching(page).getByRole("button", { name: "Close", exact: true }).click();
  await expect(teaching(page)).toBeVisible();
  await expect(teaching(page).getByLabel("Lesson name")).toHaveValue(typed.name);
  await expect(teaching(page).getByLabel("Steps you took, one per line")).toHaveValue(typed.steps);

  await teaching(page).getByRole("button", { name: "Review lesson" }).click();
  await expect(reviewing(page)).toContainText(typed.name);
  await expect(reviewing(page)).toContainText("2. Check the price list");
  expect(await lessonSkills(app, ws)).toEqual([]);
  expect(await workflows(app, ws)).toEqual([]);
  await expectNothingSent(app, page, ws);
});

test("a narrow Hindi recording lesson can recover when the assistant needs more detail", async ({
  app,
  page,
}, info) => {
  await page.setViewportSize({ width: 390, height: 844 });
  const ws = await app.workspace("Teach recording Hindi");
  await app.open(page, "/chat/new", ws);
  await page.evaluate(() =>
    localStorage.setItem(
      "chausar.prefs",
      JSON.stringify({ ...JSON.parse(localStorage.getItem("chausar.prefs") ?? "{}"), language: "hi" }),
    ),
  );
  await page.reload();

  await page.getByRole("button", { name: "टूल", exact: true }).click();
  await page.getByRole("menuitem", { name: "कोई काम सिखाएँ", exact: true }).click();
  const dialog = page.getByRole("dialog", { name: "कोई काम सिखाएँ", exact: true });
  await expect(dialog).toBeVisible();

  const toggle = dialog.getByRole("button", { name: "ब्राउज़र की रिकॉर्डिंग इस्तेमाल करें", exact: true });
  await toggle.click();
  await expect(dialog.getByRole("status")).toHaveText("इस वर्कस्पेस में ब्राउज़र की कोई रिकॉर्डिंग नहीं है।");
  await toggle.click();

  seedRecording(app.home, ws, "tab_lesson_hi_" + ws);
  await toggle.click();
  await dialog.getByRole("combobox", { name: "ब्राउज़र की रिकॉर्डिंग" }).click();
  await page.getByRole("option", { name: /demo\.invalid.*3 कदम/ }).click();
  await dialog.getByRole("button", { name: "इन चरणों का इस्तेमाल करें", exact: true }).click();
  const steps = page.getByRole("dialog", { name: "यह काम सिखाएँ" });
  await steps.getByLabel("पाठ का नाम").fill("खाली पद देखें");
  await steps.getByLabel("एजेंट का लक्ष्य क्या है?").fill("चित्रकार के पदों की सूची बनाएँ");
  await steps.getByLabel("चरण 1 के निर्देश").fill("नौकरी की साइट खोलें");
  await steps.getByLabel("चरण 2 के निर्देश").fill("पद का नाम भरें");
  await steps.getByRole("button", { name: "पाठ जाँचें" }).click();
  const review = page.getByRole("dialog", { name: "ब्राउज़र का पाठ जाँचें" });
  const ask = review.getByRole("button", { name: "कौशल का मसौदा माँगें" });
  await expect(ask).toBeEnabled();
  expect(await review.evaluate((el) => el.scrollWidth <= el.clientWidth)).toBe(true);
  await expectNothingSent(app, page, ws);
  await page.screenshot({ path: info.outputPath("recording-review-hi.png") });
  app.ai.asked = [];
  const question = "कितने पद दिखाने हैं?";
  const reply = "सिर्फ़ तीन सबसे नए पद दिखाएँ।";
  app.ai.turns = [
    { when: "नौकरी की साइट खोलें", steps: [() => ({ text: question })] },
    {
      when: reply,
      steps: [
        () => ({
          tool: {
            name: "skills.save",
            input: {
              name: "find-openings",
              description: "चित्रकार की नौकरी ढूँढ़ते समय",
              body: "1. साइट और खाता जाँचें।\n2. पद का नाम पूछें और खोजें।\n3. तीन नए पद दिखाएँ। आवेदन न करें।",
            },
          },
        }),
        () => ({ text: "मसौदा जाँचें।" }),
      ],
    },
  ];
  await ask.click();
  const teaching = page.getByRole("dialog", { name: /स्किल सिखाएँ/ });
  await expect(teaching).toContainText(question);
  await expect(teaching).toContainText("अभी मसौदा नहीं बना है");
  await expect(teaching.getByRole("button", { name: "स्किल का प्रस्ताव जाँचें" })).toHaveCount(0);
  const box = teaching.getByRole("textbox", { name: /को संदेश लिखें/ });
  await box.fill(reply);
  await teaching.getByRole("button", { name: "भेजें", exact: true }).click();
  await expect(teaching).toContainText("मसौदा तैयार है");
  await teaching.getByRole("button", { name: "स्किल का प्रस्ताव जाँचें" }).click();
  const proposal = page.getByRole("dialog", { name: "find-openings" });
  await expect(proposal).toContainText("तीन नए पद दिखाएँ");
  expect(await proposal.evaluate((el) => el.scrollWidth <= el.clientWidth)).toBe(true);
  expect(JSON.stringify(app.ai.asked)).not.toMatch(privateLessonText);
  expect(await app.call("skills.get", { id: "find-openings" }, ws)).toMatchObject({ state: "draft" });
});
