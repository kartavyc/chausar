import { expect, type Page } from "@playwright/test";
import type { World } from "./engine";
import {
  desktop,
  enrollTeams,
  fileTeams,
  lark,
  larkMessage,
  pairMember,
  readyLark,
  readyTeams,
  teams,
  test,
} from "./teams-lark-fixture";

const first = "Can you reserve the paper lanterns?";
const later = "कृपया दो की जगह तीन लालटेन रखें।";
const original = "I can reserve two.";
const revised = "I can reserve three.\nधन्यवाद।";
const work = { name: "Fictional lantern workshop", kind: "business" };

const copy = {
  en: {
    reply: "Reply",
    edit: "Edit reply",
    teamsOn: "Teams inbox sync is on.",
    teamsOff: "Teams inbox sync is off.",
    stopTeams: "Switch off Teams inbox sync",
    teamsAccount: "Check Teams inbox sync in Connections before replying.",
    teamsReview: "Review Teams reply",
    teamsSend: "Send this Teams reply",
    teamsChanged: "Check the latest Teams conversation and connected account, then review the reply again.",
    larkCallback: "Feishu or Lark callback",
    larkReview: "Review Feishu or Lark reply",
    larkSend: "Send this reply",
    larkChanged: "The conversation changed. Check it and review the reply again.",
  },
  hi: {
    reply: "जवाब दें",
    edit: "जवाब बदलें",
    teamsOn: "Teams इनबॉक्स सिंक चालू है।",
    teamsOff: "Teams इनबॉक्स सिंक बंद है।",
    stopTeams: "Teams इनबॉक्स सिंक बंद करें",
    teamsAccount: "जवाब देने से पहले कनेक्शन में Teams इनबॉक्स सिंक जाँचें।",
    teamsReview: "Teams का जवाब जाँचें",
    teamsSend: "Teams पर यह जवाब भेजें",
    teamsChanged: "Teams की ताज़ा बातचीत और जुड़ा हुआ खाता देखें, फिर जवाब दोबारा जाँचें।",
    larkCallback: "Feishu या Lark का कॉलबैक",
    larkReview: "Feishu या Lark का जवाब जाँचें",
    larkSend: "यह जवाब भेजें",
    larkChanged: "बातचीत बदल गई है। उसे देखें और जवाब फिर जाँचें।",
  },
} as const;

type Words = (typeof copy)[keyof typeof copy];
type ReviewInput = { thread_id: string; reply_revision: string; text: string };
type Review = ReviewInput & { from: string; to: string };
type Connector = "teams" | "lark";

function button(page: Page, name: string) {
  return page.getByRole("button", { name, exact: true });
}

function reply(page: Page, words: Words) {
  return page.getByRole("textbox", { name: words.reply, exact: true });
}

function language(page: Page, code: keyof typeof copy) {
  return page.evaluate((lang) => {
    const prefs = JSON.parse(localStorage.getItem("chausar.prefs") ?? "{}");
    localStorage.setItem("chausar.prefs", JSON.stringify({ ...prefs, language: lang }));
  }, code);
}

async function exactReview(
  page: Page,
  words: Words,
  labels: { review: string; send: string; from: string; to: string },
) {
  const review = page.getByRole("region", { name: labels.review });
  const editor = reply(page, words);
  await expect(button(page, labels.send)).toHaveCount(0);
  await editor.fill(original);
  await button(page, labels.review).click();
  await expect(review.locator("p")).toHaveJSProperty("textContent", original);
  await button(page, words.edit).click();
  await editor.fill(revised);
  await expect(button(page, labels.send)).toHaveCount(0);
  await button(page, labels.review).click();
  await expect(review).toContainText(labels.from);
  await expect(review).toContainText(labels.to);
  await expect(review.locator("p")).toHaveJSProperty("textContent", revised);
  await expect(button(page, labels.send)).toBeEnabled();
}

async function reviewInEngine(engine: World, workspace: string, connector: Connector, thread: string) {
  const view = (await engine.call("inbox.thread", { id: thread }, workspace)) as { reply_revision: string };
  const input = { thread_id: thread, reply_revision: view.reply_revision, text: revised };
  const review = (await engine.call(`inbox.${connector}_review`, input, workspace)) as Review;
  expect(review).toMatchObject(input);
  return { input, review };
}

async function checkInboxAuthority(
  engine: World,
  page: Page,
  workspace: string,
  connector: Connector,
  input: ReviewInput,
  review: Review,
  reviewLabel: string,
  sendLabel: string,
) {
  const member = await pairMember(engine, workspace);
  const reviewOp = `inbox.${connector}_review`;
  const sendOp = `inbox.${connector}_reply`;
  await expect(
    engine.call(
      "inbox.send",
      { thread_id: input.thread_id, text: revised, key: "fixture-bypass" },
      workspace,
    ),
  ).rejects.toThrow(/review.*Inbox/i);
  await expect(engine.call(sendOp, { ...review, text: original }, workspace)).rejects.toThrow(
    /review.*again/i,
  );
  await expect(member.call(reviewOp, input, workspace)).rejects.toThrow(
    /owner|does not allow|access|permission/i,
  );
  await expect(member.call(sendOp, review, workspace)).rejects.toThrow(
    /owner|does not allow|access|permission/i,
  );

  const memberPage = await page.context().browser()!.newPage();
  try {
    await desktop(memberPage, engine, workspace, member.token);
    await memberPage.goto(engine.url + `/inbox?t=${input.thread_id}`);
    await expect(memberPage.locator("ol").getByText(first, { exact: true })).toBeVisible();
    await expect(reply(memberPage, copy.en)).toHaveCount(0);
    await expect(button(memberPage, reviewLabel)).toHaveCount(0);
    await expect(button(memberPage, sendLabel)).toHaveCount(0);
  } finally {
    await memberPage.context().close();
  }
}

async function nothingSent(engine: World, workspace: string, thread: string) {
  const view = (await engine.call("inbox.thread", { id: thread }, workspace)) as {
    messages: { direction: string }[];
  };
  expect(view.messages.map(({ direction }) => direction)).toEqual(["in", "in"]);
  await expect(engine.call("receipts.list", {}, workspace)).resolves.toEqual([]);
}

for (const code of ["en", "hi"] as const) {
  const words = copy[code];

  test(`Teams Inbox requires owner sync and a fresh, exact reply review (${code})`, async ({
    engine,
    page,
  }) => {
    const { id: workspace } = (await engine.call("workspaces.create", work)) as { id: string };
    const id = await readyTeams(engine, workspace);
    const settings = "/connections?panel=connector:teams";
    await desktop(page, engine, workspace);
    await page.goto(engine.url + settings);
    await expect(page.getByText(copy.en.teamsOff, { exact: true })).toBeVisible();
    await button(page, "Switch on Teams inbox sync").click();
    await expect(page.getByText("Microsoft Teams is missing a credential.", { exact: true })).toBeVisible();
    await expect(engine.call("connections.teams_sync_status", { id }, workspace)).resolves.toMatchObject({
      enabled: false,
    });
    await expect(engine.call("inbox.threads", { channel: "teams" }, workspace)).resolves.toEqual([]);

    // Beyond verification the fixture starts where the real Graph poll leaves its rows.
    enrollTeams(engine.home, id);
    fileTeams(engine.home, workspace, id, 1, first);
    await language(page, code);
    await page.goto(engine.url + settings);
    await expect(page.getByText(words.teamsOn)).toBeVisible();
    await page.goto(engine.url + `/inbox?t=${teams.thread}`);
    await expect(page.locator("ol").getByText(first, { exact: true })).toBeVisible();
    await exactReview(page, words, {
      review: words.teamsReview,
      send: words.teamsSend,
      from: teams.email,
      to: `${teams.name} · ${teams.peer}`,
    });
    const { input, review } = await reviewInEngine(engine, workspace, "teams", teams.thread);
    await checkInboxAuthority(
      engine,
      page,
      workspace,
      "teams",
      input,
      review,
      copy.en.teamsReview,
      copy.en.teamsSend,
    );

    // SQLite provides the newer poll state without a live UI event. Send itself must recheck.
    fileTeams(engine.home, workspace, id, 2, later);
    await button(page, words.teamsSend).click();
    await expect(page.getByRole("alert").filter({ hasText: words.teamsChanged })).toBeVisible();
    await expect(page.locator("ol").getByText(later, { exact: true })).toBeVisible();
    await expect(reply(page, words)).toHaveValue(revised);
    await expect(button(page, words.teamsSend)).toHaveCount(0);
    await expect(engine.call("inbox.teams_reply", review, workspace)).rejects.toThrow(/review.*again/i);
    await button(page, words.teamsReview).click();
    await expect(page.getByRole("region", { name: words.teamsReview }).locator("p")).toHaveJSProperty(
      "textContent",
      revised,
    );

    const member = await pairMember(engine, workspace);
    await expect(
      member.call("connections.teams_sync_set", { id, account_id: teams.account, enabled: false }, workspace),
    ).rejects.toThrow(/owner|does not allow|access|permission/i);
    await page.goto(engine.url + settings);
    await button(page, words.stopTeams).click();
    await expect(page.getByText(words.teamsOff, { exact: true })).toBeVisible();
    await page.goto(engine.url + `/inbox?t=${teams.thread}`);
    await expect(page.getByText(words.teamsAccount, { exact: true })).toBeVisible();
    await expect(reply(page, words)).toHaveCount(0);
    await nothingSent(engine, workspace, teams.thread);
  });

  test(`Feishu/Lark Inbox uses the owner-selected direct chat and invalidates its review (${code})`, async ({
    engine,
    page,
  }) => {
    const { id: workspace } = (await engine.call("workspaces.create", work)) as { id: string };
    const settings = "/connections?panel=connector:lark";
    await desktop(page, engine, workspace);
    const member = await pairMember(engine, workspace);
    await expect(member.call("connections.start", { connector: "lark" }, workspace)).rejects.toThrow(
      /owner|does not allow|access|permission/i,
    );
    await expect(engine.call("connections.list", { connector: "lark" }, workspace)).resolves.toEqual([]);
    expect((await larkMessage(engine, "con_fixture_missing", 0, first)).status).toBe(404);
    await page.goto(engine.url + settings);
    await page.getByRole("button", { name: /^(Other email provider|Connect Feishu \/ Lark)$/ }).click();
    const dialog = page.getByRole("dialog", { name: "Connect Feishu / Lark" });
    await dialog.locator('input[name="region"]').fill("lark");
    await dialog.locator('input[name="app_id"]').fill(lark.app);
    await dialog.locator('input[name="peer_open_id"]').fill(lark.peer);
    await dialog.locator('input[name="app_secret"]').fill(lark.secret);
    await dialog.locator('input[name="verification_token"]').fill(lark.verification);
    await dialog.getByRole("button", { name: "Connect", exact: true }).click();
    await expect(dialog.getByRole("alert")).toBeVisible();
    const [pending] = (await engine.call("connections.list", { connector: "lark" }, workspace)) as {
      id: string;
      state: string;
    }[];
    expect(pending?.state).toBe("needs_attention");
    const id = pending!.id;
    expect((await larkMessage(engine, id, 0, first)).status).toBe(404);

    readyLark(engine.home, id);
    await language(page, code);
    await page.goto(engine.url + settings);
    await expect(page.getByRole("textbox", { name: words.larkCallback })).toHaveValue(
      `/hooks/connect/lark/${id}`,
    );
    expect((await larkMessage(engine, id, 1, "Wrong token", { token: "wrong" })).status).toBe(403);
    expect((await larkMessage(engine, id, 2, "Other person", { peer: "ou_unknown" })).status).toBe(200);
    expect((await larkMessage(engine, id, 3, "Group message", { chatType: "group" })).status).toBe(200);
    await expect(engine.call("inbox.threads", { channel: "lark" }, workspace)).resolves.toEqual([]);
    expect((await larkMessage(engine, id, 4, first)).status).toBe(200);
    const threads = (await engine.call("inbox.threads", { channel: "lark" }, workspace)) as { id: string }[];
    expect(threads).toHaveLength(1);
    const thread = threads[0]!.id;
    await page.goto(engine.url + `/inbox?t=${thread}`);
    await expect(page.locator("ol").getByText(first, { exact: true })).toBeVisible();
    await exactReview(page, words, {
      review: words.larkReview,
      send: words.larkSend,
      from: `${lark.name} (lark:${lark.app}:${lark.bot})`,
      to: lark.peer,
    });
    const { input, review } = await reviewInEngine(engine, workspace, "lark", thread);
    await checkInboxAuthority(
      engine,
      page,
      workspace,
      "lark",
      input,
      review,
      copy.en.larkReview,
      copy.en.larkSend,
    );

    expect((await larkMessage(engine, id, 5, later)).status).toBe(200);
    await expect(page.locator("ol").getByText(later, { exact: true })).toBeVisible();
    await expect(page.getByRole("status").filter({ hasText: words.larkChanged })).toBeVisible();
    await expect(button(page, words.larkSend)).toHaveCount(0);
    await expect(reply(page, words)).toHaveValue(revised);
    await expect(engine.call("inbox.lark_reply", review, workspace)).rejects.toThrow(/review.*again/i);
    await button(page, words.larkReview).click();
    await expect(page.getByRole("region", { name: words.larkReview }).locator("p")).toHaveJSProperty(
      "textContent",
      revised,
    );
    await nothingSent(engine, workspace, thread);
  });
}
