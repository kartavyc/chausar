import type { Conversation, Pairing, PlanOption, PlanSaved } from "../../src/contracts";
import { research, turns, words } from "./earning";
import { story } from "./earning-story";
import { expect, test } from "./fixtures";

const port = Number(process.env.CHAUSAR_E2E_PORT ?? 4810) + 70;

test("return to an earning conversation, compare buyers, review the plan and see the real result", async ({
  page,
  app,
}, info) => {
  test.setTimeout(120_000);
  const ws = await app.workspace("Neighbourhood studio");
  const pages = await research(port + info.workerIndex);
  const before = app.ai.turns;
  app.ai.turns = [...before, ...turns("en", pages.url)];
  try {
    await app.open(page, "/", ws);
    const main = page.getByRole("main");
    const resume = main.getByRole("region", { name: "Your earning plan" });
    const text = main.getByRole("textbox").last();
    let original = "";
    const id = await story(page, app, { ws, language: "en" }, async (name) => {
      if (name === "first-question") {
        original = new URL(page.url()).pathname;
        await text.fill("Private unsent note");
        for (const title of ["Schedule", "Design", "Print", "Studio"])
          await app.call("conversations.create", { title }, ws);
        await page.getByRole("link", { name: "Home", exact: true }).first().click();
        await expect(resume).toContainText("Continue finding paid work");
        await expect(main).not.toContainText(/Private unsent|recruitment|lakh|hours/);
        await expect(main.getByRole("heading", { name: "Pick up where you left off" })).toBeVisible();
        await text.fill("Not ready to send");
        await page.screenshot({ path: info.outputPath("first.png"), animations: "disabled" });
        await resume.getByRole("link").press("Enter");
        await expect(page).toHaveURL(app.url + original);
        await expect(text).toHaveValue("Private unsent note");
      }
      if (name === "ways") {
        await page.goto(app.url);
        await expect(resume).toContainText("Compare 3 ways to earn");
        await expect(text).toHaveValue("Not ready to send");
        await expect(main).not.toContainText(/At most ₹10,000|I read two pages/);
        await page.screenshot({ path: info.outputPath("compare.png"), animations: "disabled" });
        await resume.getByRole("link").click();
        await expect(page.getByRole("heading", { name: words.en.ways[0] })).toBeVisible();
        expect(new URL(page.url()).pathname).toBe(original);
      }
      if (name === "plan-beside") {
        const preview = page.getByRole("dialog", { name: "What switching on creates" });
        const closeReview = async () => {
          await expect(preview.getByRole("heading", { name: words.en.first })).toBeVisible();
          await expect(preview.getByRole("button", { name: "Switch it on" })).toBeVisible();
          await preview.getByRole("button", { name: "Not yet" }).click();
          await expect(preview).toBeHidden();
          await expect(page.getByText("Ready to switch on").last()).toBeVisible();
          expect(new URL(page.url()).pathname).toBe(original);
          expect(new URL(page.url()).searchParams.has("reviewPlan")).toBe(false);
        };
        await page.goto(app.url);
        await resume.getByRole("link").press("Enter");
        await closeReview();
        await page.goto(app.url + "/plans");
        await expect(resume).toContainText("Review plan");
        await expect(resume).toContainText("A page with twenty firms and what to write");
        await expect(resume).toContainText("Owners written to");
        await expect(resume).toContainText("1 routine");
        await page.screenshot({ path: info.outputPath("ready.png"), animations: "disabled" });
        const review = resume.getByRole("link", { name: "Review plan" });
        const address = new URL((await review.getAttribute("href"))!, app.url);
        await review.click();
        await closeReview();
        address.searchParams.set("reviewPlan", "another-plan.1");
        await page.goto(address.href);
        await expect(page.getByText("Ready to switch on").last()).toBeVisible();
        await expect(page).not.toHaveURL(/reviewPlan=/);
        await expect(preview).toHaveCount(0);
      }
      if (name === "home-week") {
        await expect(resume).toContainText("Your first result is ready");
        await page.screenshot({ path: info.outputPath("result.png"), animations: "disabled" });
        await page.reload();
        await expect(resume).toContainText("Your first result is ready");
        await resume.getByRole("link").press("Enter");
        await expect(page).toHaveURL(/\/plans\/.+\?panel=task:/);
        await expect(page.getByRole("heading", { name: words.en.first }).last()).toBeVisible();
      }
    });

    // Reading the task is local to this owner. It never counts as weekly progress.
    await page.goto(app.url);
    await expect(main.getByText(words.en.result).first()).toBeVisible();
    await expect(resume).toHaveCount(0);
    const week = (await app.call("plans.week", { id }, ws)) as { title: string; goals: { done: number }[] };
    expect(week.goals.every((g) => g.done === 0)).toBe(true);
    await main.getByRole("button", { name: week.title, exact: true }).click();
    await expect(page).toHaveURL(app.url + "/plans/" + id);
    await expect(main.getByText(words.en.result).first()).toBeVisible();
    const { code } = (await app.call("devices.pair_start", {
      name: "Teammate",
      role: "member",
      workspaces: [ws],
    })) as Pairing;
    const response = await fetch(app.url + "/api/pair", {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({ code, name: "Teammate" }),
    });
    const { ok } = (await response.json()) as { ok: { token: string } };
    await page.goto(app.url + "/#token=" + ok.token);
    await expect(main.getByText("This week")).toBeVisible();
    await expect(resume).toHaveCount(0);
    await expect(text).not.toHaveValue("Not ready to send");
    await page.goto(app.url + "/plans#token=" + app.token);
    await expect(main.getByText(week.title).first()).toBeVisible();
    await expect(resume).toHaveCount(0);
    await page.goto(app.url);
    await expect(text).toHaveValue("Not ready to send");
    await expect(main.getByText(words.en.result).first()).toBeVisible();
    await expect(resume).toHaveCount(0);

    // A revised plan is a new decision even when its first task is unchanged.
    await app.call(
      "plans.save",
      {
        id,
        changes: { day: ["Check replies and review the shortlist"] },
        why: "Start with the replies",
      },
      ws,
    );
    await page.reload();
    await expect(resume).toContainText("Your first result is ready");
  } finally {
    app.ai.turns = before;
    await pages.stop();
  }
});

test("the saved choice reopens its details and a draft uses the correct workspace and section", async ({
  page,
  app,
}, info) => {
  test.setTimeout(90_000);
  const ws = await app.workspace("New customers");
  const pages = await research(port + info.workerIndex);
  const before = app.ai.turns;
  app.ai.turns = [...before, ...turns("en", pages.url)];
  const choice = page.getByRole("region", { name: "Your earning plan" });
  const messages = async () => app.call("messages.list", { conversation_id: c.id }, ws);
  const c = (await app.call("conversations.create", { title: "Personal discussion" }, ws)) as Conversation;
  try {
    await app.call("messages.send", { conversation_id: c.id, text: words.en.wants }, ws);
    await expect
      .poll(async () => JSON.stringify(await messages()), { timeout: 15000 })
      .toContain(words.en.asks);
    await app.call("messages.send", { conversation_id: c.id, text: words.en.answers }, ws);
    await expect
      .poll(async () => JSON.stringify(await messages()), { timeout: 45000 })
      .toContain(words.en.found);
    const options = (await app.call("options.list", { conversation_id: c.id }, ws)) as PlanOption[];
    const way = options[1]!;
    await app.call("options.choose", { id: way.id }, ws);
    const start = await messages();
    await page.setViewportSize({ width: 375, height: 740 });
    await app.open(page, "/", ws);
    await expect(choice).toContainText("Review choice");
    await page.screenshot({ path: info.outputPath("choice.png"), animations: "disabled" });
    await choice.getByRole("link").click();
    await expect(page.getByRole("button", { name: "Make a plan of it" })).toBeVisible();
    await expect(page.getByRole("heading", { name: way.body.title })).toBeVisible();
    const { plan } = (await app.call("plans.save", { option_id: way.id }, ws)) as PlanSaved;
    expect(plan.state).toBe("draft");
    await page.goto(app.url);
    await expect(choice).toContainText("Next section to work on");
    await expect(choice).not.toContainText(way.body.title);
    await choice.getByRole("link").click();
    await expect(page).toHaveURL(app.url + "/chat/" + c.id + "?panel=plan:" + plan.id);
    await expect(page.getByRole("button", { name: "Write them with Chausar" })).toBeVisible();
    expect(await messages()).toEqual(start);
    await page.addInitScript(() => localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi" })));
    await page.goto(app.url);
    await expect(page.getByText("अपनी कमाई की योजना पूरी करें")).toBeVisible();
    expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(375);
    await page.screenshot({ path: info.outputPath("draft-hi.png"), animations: "disabled" });
    await app.call("conversations.archive", { id: c.id }, ws);
    await expect(page.getByRole("region", { name: "आपकी कमाई की योजना" }).getByRole("link")).toHaveAttribute(
      "href",
      "/plans/" + plan.id,
    );
    const another = await page.context().newPage();
    try {
      const other = await app.workspace("Other studio");
      await app.open(another, "/", other);
      await expect(another.getByText("जानूँ कि मैं ज़्यादा कैसे कमा सकता हूँ")).toBeVisible();
      await expect(another.getByRole("region", { name: "आपकी कमाई की योजना" })).toHaveCount(0);
      await expect(another.locator('a[href*="' + plan.id + '"]')).toHaveCount(0);
    } finally {
      await another.close();
    }
  } finally {
    app.ai.turns = before;
    await pages.stop();
  }
});
