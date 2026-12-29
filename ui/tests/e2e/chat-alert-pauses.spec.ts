import type { Locator } from "@playwright/test";
import type { Conversation } from "../../src/contracts";
import { expect, test } from "./fixtures";
import { pairMember } from "./pair-member";

const HOUR = 3_600_000;
const readPause = "conversations.alert_pause";
type AlertPause = { paused_until: number | null; revision: string };

const words = {
  en: {
    discussions: "Discussions",
    close: "Close",
    alerts: "Chat alerts",
    muted: "Chat alerts muted",
    snoozed: "Chat alerts snoozed",
    usual: "Following your usual alert settings",
    mutedUntil: "Muted until you resume",
    snoozedUntil: "Snoozed until {time}",
    mute: "Mute until resumed",
    hour: "Snooze for 1 hour",
    day: "Snooze for 24 hours",
    resume: "Resume chat alerts",
    locale: "en-IN",
  },
  hi: {
    discussions: "चर्चाएँ",
    close: "बंद करें",
    alerts: "चैट की सूचनाएँ",
    muted: "चैट की सूचनाएँ बंद हैं",
    snoozed: "चैट की सूचनाएँ कुछ समय के लिए बंद हैं",
    usual: "सूचनाएँ आपकी सामान्य सेटिंग के अनुसार आएँगी",
    mutedUntil: "आपके फिर से चालू करने तक सूचनाएँ बंद हैं",
    snoozedUntil: "{time} तक सूचनाएँ बंद हैं",
    mute: "फिर से चालू करने तक बंद रखें",
    hour: "1 घंटे के लिए रोकें",
    day: "24 घंटे के लिए रोकें",
    resume: "चैट की सूचनाएँ फिर चालू करें",
    locale: "hi-IN-u-nu-latn",
  },
};

test.use({ viewport: { width: 1440, height: 900 }, serviceWorkers: "block" });

for (const [language, copy] of Object.entries(words)) {
  test(`a member mutes, snoozes and resumes individual chats (${language})`, async ({ app, page }) => {
    const workspace = await app.workspace("Paper workshop");
    const { id: lead } = (await app.call("agents.lead", {}, workspace)) as { id: string };
    const create = (title: string, kind: "direct" | "group") =>
      app.call(
        "conversations.create",
        { title, kind, agent_ids: [lead] },
        workspace,
      ) as Promise<Conversation>;
    const direct = await create("Proof notes", "direct");
    const main = await create("Print planning", "group");
    const discussion = (await app.call(
      "conversations.discuss",
      { channel_id: main.id, title: "Paper stock" },
      workspace,
    )) as Conversation;

    const member = await pairMember(app, workspace);
    const read = (chat: Conversation) =>
      member.call(readPause, { id: chat.id }, workspace) as Promise<AlertPause>;
    const readOwner = () =>
      Promise.all([direct, main, discussion].map(({ id }) => app.call(readPause, { id }, workspace)));
    const [usualDirect, usualMain, usualDiscussion] = await Promise.all([
      read(direct),
      read(main),
      read(discussion),
    ]);
    for (const preference of [usualDirect, usualMain, usualDiscussion]) {
      expect(preference).toMatchObject({ paused_until: null, revision: expect.any(String) });
    }
    const ownerBefore = await readOwner();
    const channelAlerts = () => member.call("conversations.channel_alerts", { id: main.id }, workspace);
    const channelBefore = await channelAlerts();

    await page.route("**/*", (route) =>
      new URL(route.request().url()).origin === app.url ? route.continue() : route.abort(),
    );
    await page.addInitScript(
      ({ host, workspace, language }) => {
        localStorage.setItem("chausar.prefs", JSON.stringify({ language }));
        localStorage.setItem("chausar.workspace", JSON.stringify({ [host]: workspace }));
        sessionStorage.setItem("chausar.window-workspace." + host, workspace);
      },
      { host: new URL(app.url).host, workspace, language },
    );
    await page.goto(`${app.url}/#token=${member.token}`);
    await expect(page.locator("main").first()).toBeVisible();
    await page.goto(`${app.url}/chat/${main.id}`);

    const history = page.getByRole("button", {
      name: language === "hi" ? "बातचीत" : "Conversations",
      exact: true,
    });
    await history.click();
    const discussions = page.getByRole("dialog", { name: copy.discussions, exact: true });
    const dialog = page.getByRole("dialog", { name: copy.alerts, exact: true });
    const status = dialog.getByRole("status");
    const action = (name: string) => dialog.getByRole("button", { name, exact: true });
    const alertButton = (scope: Locator, chat: Conversation, label: string) =>
      scope.getByRole("button", { name: `${label} · ${chat.title}`, exact: true });
    const chatList = page.getByRole("complementary").filter({
      has: page.getByRole("link", { name: direct.title, exact: true }),
    });
    const open = async (scope: Locator, chat: Conversation, label: string) => {
      await alertButton(scope, chat, label).click();
      await expect(dialog).toHaveAccessibleDescription(chat.title);
    };
    const openDiscussions = () => page.getByRole("button", { name: copy.discussions, exact: true }).click();
    const save = async (chat: Conversation, name: string, previous: AlertPause) => {
      await action(name).click();
      await expect(dialog).toBeHidden();
      const saved = await read(chat);
      expect(saved.revision).toEqual(expect.any(String));
      expect(saved.revision).not.toBe(previous.revision);
      return saved;
    };
    const snooze = async (chat: Conversation, name: string, hours: number, previous: AlertPause) => {
      await expect(action(name)).toBeEnabled();
      const before = Date.now();
      const saved = await save(chat, name, previous);
      expect(saved.paused_until).toBeGreaterThanOrEqual(before + hours * HOUR);
      expect(saved.paused_until).toBeLessThanOrEqual(Date.now() + hours * HOUR);
      return saved;
    };
    const snoozedStatus = async ({ paused_until }: AlertPause) => {
      const time = await page.evaluate(
        ({ until, locale }) =>
          new Date(until).toLocaleString(locale, { dateStyle: "medium", timeStyle: "short" }),
        { until: paused_until!, locale: copy.locale },
      );
      return copy.snoozedUntil.replace("{time}", time);
    };

    await open(chatList, direct, copy.alerts);
    await expect(status).toHaveText(copy.usual);
    await expect(action(copy.resume)).toHaveCount(0);
    const muted = await save(direct, copy.mute, usualDirect);
    expect(muted.paused_until).toBe(0);
    await expect(alertButton(chatList, direct, copy.muted)).toBeVisible();

    // Muting a chat suppresses its alerts without discarding new messages.
    const unread = async () =>
      ((await member.call("conversations.get", { id: direct.id }, workspace)) as Conversation).unread;
    expect(await unread()).toBe(0);
    const when = "Is the new proof ready?";
    app.ai.turns.push({ when, steps: [() => ({ text: "The proof has arrived." })] });
    await app.call("messages.send", { conversation_id: direct.id, text: when }, workspace);
    await expect.poll(unread).toBeGreaterThan(0);
    expect(await read(direct)).toEqual(muted);

    await openDiscussions();
    await open(discussions, main, copy.alerts);
    await expect(status).toHaveText(copy.usual);
    const hour = await snooze(main, copy.hour, 1, usualMain);
    expect(await read(discussion)).toEqual(usualDiscussion);

    await open(discussions, discussion, copy.alerts);
    await expect(status).toHaveText(copy.usual);
    const day = await snooze(discussion, copy.day, 24, usualDiscussion);
    expect(await read(main)).toEqual(hour);
    expect(await read(direct)).toEqual(muted);
    expect(await readOwner()).toEqual(ownerBefore);
    expect(await channelAlerts()).toEqual(channelBefore);

    await page.reload();
    await history.click();
    await open(chatList, direct, copy.muted);
    await expect(status).toHaveText(copy.mutedUntil);
    expect((await save(direct, copy.resume, muted)).paused_until).toBeNull();
    await expect(alertButton(chatList, direct, copy.alerts)).toBeVisible();
    expect(await unread()).toBeGreaterThan(0);

    await openDiscussions();
    await open(discussions, main, copy.snoozed);
    await expect(status).toHaveText(await snoozedStatus(hour));
    await action(copy.close).click();
    await expect(dialog).toBeHidden();

    await open(discussions, discussion, copy.snoozed);
    await expect(status).toHaveText(await snoozedStatus(day));
    expect((await save(discussion, copy.resume, day)).paused_until).toBeNull();
    expect(await read(main)).toEqual(hour);
    await expect(alertButton(discussions, main, copy.snoozed)).toBeVisible();
    await open(discussions, discussion, copy.alerts);
    await expect(status).toHaveText(copy.usual);
    await expect(action(copy.resume)).toHaveCount(0);
  });
}
