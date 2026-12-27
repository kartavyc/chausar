/**
 * What an owner does with posts for a client's account: reads a month, says one yes to all of it,
 * changes one post and sees its yes taken back with the reason, and posts one by hand from the list.
 * Meta is a stand-in served here with an invented client; nothing leaves this computer.
 * With SHOTS=<folder> each step is also photographed at 1440 and 390 wide.
 */
import { join } from "node:path";
import AxeBuilder from "@axe-core/playwright";
import type { Page } from "@playwright/test";
import { seedPosts } from "../look/social-seed";
import { expect, test } from "./fixtures";

async function shot(page: Page, name: string) {
  const dir = process.env.SHOTS;
  if (!dir) return;
  for (const [w, h] of [
    [1440, 900],
    [390, 844],
  ] as const) {
    await page.setViewportSize({ width: w, height: h });
    await page.waitForTimeout(400);
    await page.screenshot({ path: join(dir, `${name}-${w}-${process.env.LANG_SHOT ?? "en"}.png`) });
  }
  await page.setViewportSize({ width: 1280, height: 720 });
}

async function clean(page: Page, scope?: string) {
  await page.waitForTimeout(500); // the window finishes fading in
  const b = new AxeBuilder({ page }).withTags(["wcag2a", "wcag2aa", "wcag22aa"]);
  const { violations } = await (scope ? b.include(scope) : b).analyze();
  expect(violations.map((v) => `${v.id}: ${v.nodes.map((n) => n.target.join(" ")).join(" | ")}`)).toEqual([]);
}

test("a month is read in full and said yes to once, and a change takes that post's yes back", async ({
  page,
  app,
}) => {
  const ws = await app.workspace("Posts a");
  const world = await seedPosts(app.call, ws);
  try {
    await app.open(page, "/posts", ws);
    await expect(page.getByRole("heading", { name: "Posts", level: 1 })).toBeVisible();
    await expect(page.getByText("Two flats left in Koregaon Park.")).toBeVisible();
    await shot(page, "posts-month");
    await clean(page);

    await page.getByRole("button", { name: "Read them and say yes" }).click();
    const dialog = page.getByRole("dialog");
    await expect(dialog.getByText("Post 1 of 2: words")).toBeVisible();
    await expect(dialog.getByText("Post 2 of 2: words")).toBeVisible();
    await expect(dialog.getByText("Two flats left in Koregaon Park.")).toBeVisible();
    await shot(page, "posts-yes");
    await clean(page, "[role=dialog]");
    await dialog.getByRole("button", { name: "Say yes to these posts" }).click();
    await expect(dialog).toBeHidden();
    const rows = (state: string) => page.getByRole("listitem").filter({ hasText: state });
    await expect(rows("Will be posted")).toHaveCount(2);

    // A change to one post takes its yes back and says what changed; the other keeps its yes.
    await page.getByRole("button", { name: /Two flats left/ }).click();
    await page.getByRole("button", { name: "Change" }).click();
    const words = page.getByRole("dialog").getByLabel("Words");
    await words.fill("One flat left in Koregaon Park. Walk-throughs this weekend.");
    await page.getByRole("button", { name: "Save", exact: true }).click();
    await expect(
      page.getByText("Your yes no longer holds: the words changed after you said yes."),
    ).toBeVisible();
    await shot(page, "posts-changed");
    await page.getByRole("button", { name: "Close" }).click();
    await expect(rows("Will be posted")).toHaveCount(1);
    await expect(rows("Needs a new yes")).toHaveCount(1);
    expect(world.fake.posts).toEqual([]);
  } finally {
    world.stop();
  }
});

test("a post without an account is posted by hand and marked done by the person", async ({ page, app }) => {
  const ws = await app.workspace("Posts b");
  const world = await seedPosts(app.call, ws);
  try {
    await app.open(page, "/posts", ws);
    await expect(page.getByRole("heading", { name: "To post by hand" })).toBeVisible();
    await shot(page, "posts-by-hand");
    await page
      .getByRole("button", { name: /New listing in Baner/ })
      .first()
      .click();
    const dialog = page.getByRole("dialog");
    await expect(dialog.getByText("Post the words below on Instagram.")).toBeVisible();
    await shot(page, "posts-hand-post");
    await clean(page, "[role=dialog]");
    await dialog.getByRole("button", { name: "I posted it" }).click();
    await expect(dialog).toBeHidden();
    await expect(page.getByRole("heading", { name: "To post by hand" })).toBeHidden();
    const post = (await app.call("social.get", { id: world.byHand }, ws)) as {
      state: string;
      done_by: string;
    };
    expect(post.state).toBe("done");
    expect(post.done_by).toMatch(/owner|person/i);
    expect(world.fake.posts).toEqual([]);
  } finally {
    world.stop();
  }
});

test("where posts can go says honestly what Instagram needs", async ({ page, app }) => {
  const ws = await app.workspace("Posts c");
  const world = await seedPosts(app.call, ws);
  try {
    await app.open(page, "/posts", ws);
    await expect(page.getByRole("heading", { name: "Where posts can go" })).toBeVisible();
    await expect(
      page.getByText(/Instagram only takes a picture from a public web address/).first(),
    ).toBeVisible();
    await shot(page, "posts-channels");
  } finally {
    world.stop();
  }
});

test("in Hindi, and with the keyboard alone, a month is read and said yes to", async ({ page, app }) => {
  const ws = await app.workspace("Posts d");
  const world = await seedPosts(app.call, ws);
  try {
    await page.addInitScript(() => localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi" })));
    await app.open(page, "/posts", ws);
    await expect(page.getByRole("heading", { name: "हाथ से डालने की पोस्ट" })).toBeVisible();
    await expect(page.getByText("पोस्ट कहाँ जा सकती हैं")).toBeVisible();
    process.env.LANG_SHOT = "hi";
    await shot(page, "posts-month");
    await clean(page);
    const yes = page.getByRole("button", { name: "पढ़ें और हाँ कहें" });
    await yes.focus();
    await page.keyboard.press("Enter");
    const dialog = page.getByRole("dialog");
    await expect(dialog.getByText("पोस्ट 1 / 2: शब्द")).toBeVisible();
    await shot(page, "posts-yes");
    await clean(page, "[role=dialog]");
    // Tab to the main button and press it: nothing needs a mouse.
    for (let i = 0; i < 8; i++) {
      const name = await page.evaluate(() => document.activeElement?.textContent ?? "");
      if (name.includes("इन पोस्ट पर हाँ कहें")) break;
      await page.keyboard.press("Tab");
    }
    await page.keyboard.press("Enter");
    await expect(dialog).toBeHidden();
    await expect(page.getByRole("listitem").filter({ hasText: "डाली जाएगी" })).toHaveCount(2);
    expect(world.fake.posts).toEqual([]);
  } finally {
    process.env.LANG_SHOT = "en";
    world.stop();
  }
});

for (const language of ["en", "hi"] as const) {
  test(`posts are a view of Content, and a post is written there (${language})`, async ({ page, app }) => {
    const ws = await app.workspace(`Posts e ${language}`);
    const world = await seedPosts(app.call, ws);
    const hi = language === "hi";
    const say = {
      posts: hi ? "पोस्ट" : "Posts",
      write: hi ? "पोस्ट लिखें" : "Write a post",
      save: hi ? "पोस्ट सहेजें" : "Save the post",
      words: hi ? "शब्द" : "Words",
      account: hi ? "खाता" : "Account",
    };
    try {
      await page.addInitScript(
        (l) => localStorage.setItem("chausar.prefs", JSON.stringify({ language: l })),
        language,
      );
      await app.open(page, "/content?view=posts", ws);
      // The view is there, selected, and shows the month.
      await expect(page.getByRole("radio", { name: say.posts })).toBeChecked();
      await expect(page.getByText("Two flats left in Koregaon Park.")).toBeVisible();
      process.env.LANG_SHOT = language;
      await shot(page, "content-posts");
      await clean(page);
      // Write a post with the keyboard and the form: it comes up in the month, not yet said yes to.
      await page.getByRole("button", { name: say.write }).click();
      const dialog = page.getByRole("dialog");
      await dialog.getByLabel(say.account).click();
      await page.getByRole("option", { name: /Mehta Homes/ }).click();
      await dialog.getByLabel(say.words).fill("Chai and a site visit at four. All welcome.");
      await shot(page, "posts-write");
      await clean(page, "[role=dialog]");
      await dialog.getByRole("button", { name: say.save }).click();
      await expect(dialog).toBeHidden();
      await expect(page.getByText("Chai and a site visit at four.")).toBeVisible();
      const list = (await app.call("social.month", {}, ws)) as { posts: { text: string; state: string }[] };
      expect(list.posts.find((p) => p.text.startsWith("Chai"))?.state).toBe("draft");
      expect(world.fake.posts).toEqual([]);
    } finally {
      process.env.LANG_SHOT = "en";
      world.stop();
    }
  });
}
