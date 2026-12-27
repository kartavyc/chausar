/**
 * What people are told and who wrote, on the job-search screens: every commercial term in its own
 * shape, the owner's words, and messages only the owner can place. Invented people, stand-in mailbox
 * and WhatsApp number on this computer.
 */
import AxeBuilder from "@axe-core/playwright";
import type { Page } from "@playwright/test";
import { candidateRecord, waiting } from "./careers-story";
import { expect, test } from "./fixtures";
import { standInMail } from "./mail-stand-in";
import { standInPhone } from "./phone-stand-in";

const clean = async (page: Page) => {
  const { violations } = await new AxeBuilder({ page }).withTags(["wcag2a", "wcag2aa", "wcag22aa"]).analyze();
  expect(violations.map((v) => `${v.id}: ${v.nodes.map((n) => n.target.join(" ")).join(" | ")}`)).toEqual([]);
};

test("each term is decided in its own shape, and stops being stated", async ({ page, app }) => {
  const ws = await app.workspace("Switchkar shapes");
  await app.open(page, "/careers/terms", ws);
  const everyone = page.getByRole("region", { name: "For everyone" });
  const decide = async (name: string, fill: [label: string, value: string][], sentence: string) => {
    const row = everyone.getByRole("listitem").filter({ hasText: name }).first();
    await row.getByRole("button", { name: "Decide" }).click();
    const go = row.getByRole("button", { name: "Decide" });
    for (const [label, value] of fill) {
      await expect(row.getByLabel(label)).toHaveValue("");
      await row.getByLabel(label).fill(value);
    }
    await expect(go).toHaveAttribute("aria-disabled", "true");
    await row.getByLabel("The exact sentence people are told").fill(sentence);
    await go.click();
    await expect(row.getByText(`"${sentence}"`)).toBeVisible();
  };
  await decide(
    "Interview promise",
    [
      ["How many interviews you promise", "3"],
      ["Within how many days", "60"],
    ],
    "We aim for three interviews in sixty days (test sentence).",
  );
  await decide("Deadline", [["In how many days", "45"]], "The work takes 45 days (test sentence).");
  await decide(
    "Refund",
    [
      ["How much of the price goes back, in percent", "50"],
      ["If they ask within how many days", "30"],
    ],
    "Half goes back if you ask within thirty days (test sentence).",
  );
  await clean(page);
  const set = async () =>
    Object.fromEntries(
      ((await app.call("careers.terms", {}, ws)) as { term: string; is_set: boolean; value?: unknown }[])
        .filter((r) => r.is_set)
        .map((r) => [r.term, r.value]),
    );
  expect(await set()).toEqual({
    interview_promise: { interviews: 3, within_days: 60 },
    deadline: { days: 45 },
    refund: { percent: 50, within_days: 30 },
  });
  const row = everyone.getByRole("listitem").filter({ hasText: "Deadline" }).first();
  await row.getByRole("button", { name: "Stop stating it" }).click();
  await expect(row.getByText("Never stated. People are told a person will explain.")).toBeVisible();
  expect(Object.keys(await set()).sort()).toEqual(["interview_promise", "refund"]);
});

test("the owner writes what people are told, with the keyboard, and can take it back", async ({
  page,
  app,
}) => {
  const ws = await app.workspace("Switchkar words");
  const phone = await standInPhone();
  try {
    await phone.connect((op, input) => app.call(op, input, ws), app.url);
    await app.open(page, "/careers/messages", ws);
    await clean(page);

    // A message nobody has written is not sent, and says so.
    const sends = page.getByRole("region", { name: "What the service sends by itself" });
    const unwritten = sends.getByRole("listitem").filter({ hasText: "Not written" });
    await expect(unwritten.first()).toBeVisible();
    const before = await unwritten.count();
    await unwritten.first().getByRole("button", { name: "Write it" }).focus();
    await page.keyboard.press("Enter");
    await expect(page.getByLabel("What they read")).toBeFocused();
    await page.keyboard.type("Hello {name}, this is a test sentence.");
    await page.keyboard.press("Tab");
    await page.keyboard.press("Enter");
    await expect(sends.getByText('"Hello {name}, this is a test sentence."')).toBeVisible();
    await expect(unwritten).toHaveCount(before - 1);

    // Only a template WhatsApp has approved can be chosen.
    const templates = page.getByRole("region", { name: "WhatsApp templates" });
    const news = templates.getByRole("listitem").filter({ hasText: "There is news" });
    await news.getByRole("button", { name: "Choose" }).click();
    await news.getByLabel("Its name in your WhatsApp account").fill("not_yet");
    await news.getByRole("button", { name: "Save" }).click();
    await expect(news.getByRole("alert")).toBeVisible();
    await news.getByLabel("Its name in your WhatsApp account").fill("news_ready");
    await news.getByRole("button", { name: "Save" }).click();
    await expect(news.getByText("news_ready (en), counted as utility")).toBeVisible();

    // An approved answer: added, shown word for word, taken away.
    const answers = page.getByRole("region", { name: "Approved answers" });
    await answers.getByRole("button", { name: "Add an answer" }).click();
    await answers.getByLabel("What they ask").fill("What do you do?");
    await answers.getByLabel("What they are told, word for word").fill("We look for jobs that fit you.");
    await answers.getByRole("button", { name: "Save" }).click();
    await expect(answers.getByText("We look for jobs that fit you.")).toBeVisible();
    await answers.getByRole("button", { name: "Change" }).click();
    await answers.getByRole("button", { name: "Take it away" }).click();
    await expect(answers.getByText("No answers yet.")).toBeVisible();

    // The ways to open a first email, and the rules agents read.
    const ways = page.getByRole("region", { name: "Ways to open a first email" });
    await ways.getByRole("button", { name: "Change" }).click();
    await ways.getByLabel("Short name").first().fill("The posting");
    await ways.getByLabel("How it opens").first().fill("Starts with what the posting asks for.");
    await ways.getByRole("button", { name: "Save" }).click();
    await expect(ways.getByText("Starts with what the posting asks for.")).toBeVisible();
    const rules = page.getByRole("region", { name: "Rules for agents" });
    await rules.getByRole("button", { name: "Write them" }).click();
    await rules.getByLabel("The rules").fill("Never say anything about a person that they did not say.");
    await rules.getByRole("button", { name: "Save" }).click();
    await expect(rules.getByText(/Version 1, since/)).toBeVisible();
    await clean(page);
  } finally {
    await phone.stop();
  }
});

test("somebody on an unknown number is matched by the owner, and by nobody else", async ({ page, app }) => {
  const ws = await app.workspace("Switchkar stranger");
  const phone = await standInPhone();
  try {
    const { person } = await waiting(app.call, ws, "told");
    await phone.connect((op, input) => app.call(op, input, ws), app.url);
    await app.open(page, "/careers", ws);
    await phone.writes("+447700900188", "Aarav", "Hello, this is my new number");
    await phone.writes("+447700900189", "Kim", "Hello, is this the bakery?");
    const needs = page.getByRole("region", { name: "Needs you" });
    const asks = needs.getByRole("listitem").filter({ hasText: "wrote from a number nobody here has" });
    await expect(asks).toHaveCount(2, { timeout: 30_000 });
    // Until it is read, a row says only that somebody wrote. Then their own words tell them apart.
    await asks.first().getByRole("button", { name: "Read it" }).click();
    await asks.last().getByRole("button", { name: "Read it" }).click();
    const his = asks.filter({ hasText: "Hello, this is my new number" });
    await expect(his).toHaveCount(1);
    await expect(his.getByRole("button", { name: "It is them" })).toHaveAttribute("aria-disabled", "true");
    await clean(page);
    await his.getByRole("combobox", { name: "Who is this?" }).click();
    await page.getByRole("option", { name: /Aarav Kulkarni/ }).click();
    await his.getByRole("button", { name: "It is them" }).click();
    await expect(asks).toHaveCount(1);
    await asks.getByRole("button", { name: "Not one of ours" }).click();
    await expect(asks).toHaveCount(0);
    const c = JSON.stringify(await app.call("careers.candidate", { id: person }, ws));
    expect(c).toContain("7700900188");
    expect(c).not.toContain("7700900189");
  } finally {
    await phone.stop();
  }
});

test("a reply that fits two people is given to the one the owner names", async ({ page, app }) => {
  test.setTimeout(180_000);
  const ws = await app.workspace("Switchkar whose");
  const call = (op: string, input: object) => app.call(op, input, ws);
  const desk = await standInMail();
  try {
    const { connection_id } = (await call("connections.start", {
      connector: "mail",
      config: { plain: true, poll_seconds: 5 },
      values: desk.values("desk@switchdesk.example"),
    })) as { connection_id: string };
    // The owner's own choices in Outreach: approved emails leave at once, at any hour.
    await call("outreach.limits_save", {
      undo_minutes: 0,
      gap_days: 1,
      quiet_from: "00:00",
      quiet_to: "00:00",
      skip_days_off: false,
    });
    const people = [
      await waiting(app.call, ws, "ready"),
      await waiting(app.call, ws, "ready", { name: "Neha Bhatt", phone: "+91 98220 40517" }),
    ];
    const state = async (id: string) =>
      ((await call("careers.opportunity", { id })) as { state: string }).state;
    await app.open(page, "/careers", ws);
    for (const [i, p] of people.entries()) {
      // The two historical conversations used the same mailbox at different times.
      await call("connections.belongs", {
        id: connection_id,
        to: await candidateRecord(app.call, ws, p.person),
      });
      const name = ["Aarav Kulkarni", "Neha Bhatt"][i]!;
      const email = ["ravi@orbitlabs.example", "sunil@orbitlabs.example"][i]!;
      const subject = "Product Manager role";
      const text = `Hello, I would like to talk about the Product Manager role.\n\n${name}`;
      const s = (await call("careers.approach_start", {
        opportunity_id: p.role,
        email,
        connection_id,
        emails: [{ subject, text }],
      })) as { id: string };
      await page.goto(`${app.url}/careers/people/${p.person}?panel=job-approach:${p.person}/${s.id}`);
      const review = page.locator("[data-panel]");
      await review.getByRole("button", { name: "Show approval question" }).click();
      const question = review.getByRole("region", { name: "Approval question" });
      await expect(question).toContainText(email);
      await expect(question).toContainText(subject);
      await expect(question).toContainText(text);
      const code = question.getByLabel("Reply code");
      await expect(code).toHaveText(/^[a-f0-9]{12}$/);
      expect(desk.sent).toHaveLength(i);

      // Simulate the private call after the question is shown. The owner's record of the
      // candidate's whole answer must be in a later millisecond than the saved question.
      const shownAt = Date.now();
      await expect.poll(() => Date.now()).toBeGreaterThan(shownAt);
      await review.getByLabel("Their words").fill(`Yes ${await code.textContent()}`);
      await review.getByRole("button", { name: "Record their yes" }).click();
      await expect(review).toContainText("Nothing here waits for their yes.");
      await expect.poll(() => desk.sent.length, { timeout: 60_000 }).toBe(i + 1);
      expect(desk.sent[i]!.to).toEqual([email]);
      await expect.poll(() => state(p.role)).toBe("working");
    }
    desk.receive(
      [
        "From: Meera Joshi <meera@orbitlabs.example>",
        "To: desk@switchdesk.example",
        "Subject: Thursday",
        "Message-ID: <own-1@orbitlabs.example>",
        `Date: ${new Date().toUTCString().replace("GMT", "+0000")}`,
        "",
        "We would like to meet your candidate. Is Thursday fine?",
        "",
      ].join("\n"),
    );
    await page.goto(`${app.url}/careers`);
    const ask = page
      .getByRole("region", { name: "Needs you" })
      .getByRole("listitem")
      .filter({ hasText: "A reply could be about more than one person" });
    await expect(ask).toHaveCount(1, { timeout: 60_000 });
    expect(await state(people[0]!.role)).toBe("working");
    expect(await state(people[1]!.role)).toBe("working");
    await ask.getByRole("button", { name: "Read it" }).click();
    await expect(ask.getByText('"We would like to meet your candidate. Is Thursday fine?"')).toBeVisible();
    await ask.getByRole("combobox", { name: "Who is it about?" }).click();
    await expect(
      page.getByRole("option", { name: "Aarav Kulkarni: Product Manager at Orbit Labs" }),
    ).toBeVisible();
    await page.getByRole("option", { name: /Neha Bhatt: Product Manager at Orbit Labs/ }).click();
    await ask.getByRole("button", { name: "Keep it there" }).click();
    await expect(ask).toHaveCount(0);
    expect(await state(people[1]!.role)).toBe("replied");
    expect(await state(people[0]!.role)).toBe("working");
  } finally {
    await desk.stop();
  }
});
