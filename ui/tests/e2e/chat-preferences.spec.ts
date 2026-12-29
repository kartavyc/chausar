import { DatabaseSync } from "node:sqlite";
import { join } from "node:path";
import type { BrowserContext, Page } from "@playwright/test";
import type { Agent, Conversation, Part } from "../../src/contracts";
import { expect, type Stage, test } from "./fixtures";
import { png } from "./pictures";

const origin = "https://notes.example";
const href = origin + "/swatches?edition=2#paper";
const risky = "http://notes.example/swatches";
const summary = "Checked paper swatches";
const reply = `[Paper notes](${href}) · [Older notes](${risky}) · [Local file](http://127.0.0.1/private)`;
const frame = { url: href, width: 32, height: 24, document: "fixture", data: png(32, 24) };
const fixtureTab = { tab: "private-fixture" };

declare global {
  interface Window {
    fixtureChatOpens: string[][];
    fixtureChatCopies: string[];
  }
}

async function seedReply(app: Stage, workspace: string) {
  const agent = (await app.call("agents.lead", {}, workspace)) as Agent;
  const chat = (await app.call(
    "conversations.create",
    { title: "Paper workshop", kind: "group", agent_ids: [agent.id] },
    workspace,
  )) as Conversation;
  const id = "msg_preferences_" + chat.id;
  const db = new DatabaseSync(join(app.home, "chausar.sqlite"));
  try {
    const now = Date.now();
    db.exec("PRAGMA busy_timeout=4000; BEGIN IMMEDIATE");
    db.prepare(
      `INSERT INTO messages(id, workspace_id, conversation_id, sender, agent_id, state, text, created_at, updated_at)
       VALUES (?, ?, ?, 'agent', ?, 'complete', ?, ?, ?)`,
    ).run(id, workspace, chat.id, agent.id, reply, now, now);
    const parts: Part[] = [
      {
        type: "tool",
        call: "fixture-swatches",
        name: "files.read",
        title: "Read file",
        summary,
        state: "done",
      },
      { type: "text", text: reply },
    ];
    const insert = db.prepare("INSERT INTO message_parts(message_id, idx, body) VALUES (?, ?, ?)");
    parts.forEach((part, index) => insert.run(id, index, JSON.stringify(part)));
    db.exec("COMMIT");
  } finally {
    db.close();
  }
  return { chat, id };
}

async function fixtureDesktop(context: BrowserContext, app: Stage, workspace: string, language: string) {
  const outside: string[] = [];
  const opened: { input: unknown; workspace?: string }[] = [];
  const closed: unknown[] = [];
  const support = { available: true, failOpen: false, statusGate: null as Promise<void> | null };
  await context.addInitScript(
    ({ server, workspace, language }) => {
      if (location.origin !== server.url) return;
      window.__CHAUSAR__ = server;
      sessionStorage.setItem("chausar.window-workspace." + new URL(server.url).host, workspace);
      if (!localStorage.getItem("chausar.prefs"))
        localStorage.setItem("chausar.prefs", JSON.stringify({ language }));
      window.fixtureChatOpens = [];
      window.fixtureChatCopies = [];
      window.open = (url, target, features) => {
        window.fixtureChatOpens.push([String(url), String(target), String(features)]);
        return null;
      };
      Object.defineProperty(navigator.clipboard, "writeText", {
        value: async (text: string) => {
          window.fixtureChatCopies.push(text);
        },
      });
    },
    {
      server: { url: app.url, token: app.token, platform: "desktop", chatTrustHome: [7, 2, 9] },
      workspace,
      language,
    },
  );
  await context.route("**/*", (route) => {
    const address = new URL(route.request().url());
    if (address.origin === app.url) return route.continue();
    outside.push(address.href);
    return route.abort();
  });
  await context.routeWebSocket("**/rpc", (socket) => {
    const engine = socket.connectToServer();
    socket.onMessage((raw) => {
      const { id, op, input, workspace } = JSON.parse(String(raw));
      const respond = (ok: unknown) => socket.send(JSON.stringify({ id, ok }));
      // Stub only the existing browser operations so no browser can leave the fixture.
      switch (op) {
        case "browser.status": {
          const report = () => respond({ private_available: support.available });
          if (support.statusGate) return void support.statusGate.then(report);
          return report();
        }
        case "browser.private_open":
          opened.push({ input, workspace });
          if (support.failOpen)
            return socket.send(
              JSON.stringify({ id, error: { code: "unavailable", message: "Fixture tab unavailable." } }),
            );
          return respond(fixtureTab);
        case "browser.private_frame":
          return respond(frame);
        case "browser.private_close":
          closed.push(input);
          return respond({ ok: true });
        default:
          return engine.send(raw);
      }
    });
  });
  return { support, outside, opened, closed };
}

const defaultOpens = (page: Page) => page.evaluate(() => window.fixtureChatOpens);
const outsideOpen = (url: string) => [url, "_blank", "noopener,noreferrer"];

const variants = [
  {
    language: "en",
    steps: "Show agent steps",
    compact: "Compact message actions",
    target: "Open external chat links in",
    privateOption: "Chausar private tab",
    defaultOption: "Default browser",
    more: "More for this message",
    copy: "Copy",
    copyMenu: "Copy message",
    blocked: "Link blocked",
    review: "Open link from chat?",
    cancel: "Cancel",
    trust: "Trust and open",
    openDefault: "Open in default browser",
    openPrivate: "Open in Chausar private tab",
    privateViewer: "Private tab",
    closePrivate: "Close private tab",
    checking: "Checking whether Chausar private tabs are available.",
    fallback: "Chausar private tabs are unavailable here.",
    privateRequirement:
      "Chausar private tabs require the desktop app on the host computer with private browsing available.",
  },
  {
    language: "hi",
    steps: "एजेंट के चरण दिखाएँ",
    compact: "संदेश की कार्रवाइयाँ मेनू में रखें",
    target: "चैट के बाहरी लिंक कहाँ खोलें",
    privateOption: "Chausar का निजी टैब",
    defaultOption: "डिफ़ॉल्ट ब्राउज़र",
    more: "इस संदेश के लिए और",
    copy: "कॉपी करें",
    copyMenu: "संदेश कॉपी करें",
    blocked: "लिंक रोक दिया गया",
    review: "चैट का लिंक खोलें?",
    cancel: "रद्द करें",
    trust: "भरोसा करें और खोलें",
    openDefault: "डिफ़ॉल्ट ब्राउज़र में खोलें",
    openPrivate: "Chausar के निजी टैब में खोलें",
    privateViewer: "निजी टैब",
    closePrivate: "निजी टैब बंद करें",
    checking: "जाँच रहे हैं कि Chausar के निजी टैब उपलब्ध हैं या नहीं।",
    fallback: "यहाँ Chausar के निजी टैब उपलब्ध नहीं हैं।",
    privateRequirement: "Chausar के निजी टैब के लिए होस्ट कंप्यूटर पर डेस्कटॉप ऐप और निजी ब्राउज़िंग की सुविधा चाहिए।",
  },
];

const viewports = [
  { width: 1260, height: 900 },
  { width: 360, height: 740 },
];

for (const { copy, viewport } of variants.flatMap((copy) =>
  viewports.map((viewport) => ({ copy, viewport })),
)) {
  test.describe(`desktop chat choices in ${copy.language} at ${viewport.width}px`, () => {
    test.use({ viewport });

    test("changes steps and actions in an open chat and remembers the choices after reload", async ({
      app,
      context,
      page,
    }) => {
      const workspace = await app.workspace("Paper presentation");
      const { chat, id } = await seedReply(app, workspace);
      await fixtureDesktop(context, app, workspace, copy.language);
      await page.goto(app.url + "/chat/" + chat.id);
      const message = page.locator(`article[id="${id}"]`);
      const step = message.getByRole("button", { name: summary, exact: true }).first();
      const directCopy = message.getByRole("button", { name: copy.copy, exact: true });
      await expect(step).toHaveAttribute("aria-expanded", "false");
      await expect(directCopy).toBeVisible();

      const settings = await context.newPage();
      await settings.goto(app.url + "/settings/this-device?show=show-agent-steps");
      await expect(settings.getByRole("group", { name: copy.steps })).toBeFocused();
      const stepChoice = settings.getByRole("switch", { name: copy.steps });
      await expect(stepChoice).toBeEnabled();
      await settings.keyboard.press("Tab");
      await expect(stepChoice).toBeFocused();
      await stepChoice.press("Space");
      await settings.getByRole("switch", { name: copy.compact }).press("Space");

      await expect(step).toHaveAttribute("aria-expanded", "true");
      await expect(directCopy).toHaveCount(0);
      const more = message.getByRole("button", { name: copy.more });
      await more.press("Enter");
      await page.getByRole("menuitem", { name: copy.copyMenu, exact: true }).press("Enter");
      await expect.poll(() => page.evaluate(() => window.fixtureChatCopies)).toEqual([reply]);
      await expect(more).toBeFocused();
      await step.press("Enter");
      await expect(step).toHaveAttribute("aria-expanded", "false");
      await page.reload();
      await expect(step).toHaveAttribute("aria-expanded", "true");
      await expect(directCopy).toHaveCount(0);
      await settings.reload();
      await expect(stepChoice).toBeChecked();
      await expect(settings.getByRole("switch", { name: copy.compact })).toBeChecked();
      expect(
        await settings.locator("#page-scroll").evaluate((el) => el.scrollWidth <= el.clientWidth + 1),
      ).toBe(true);

      // A local toggle must not mask a subsequent change from another window.
      await step.press("Enter");
      await expect(step).toHaveAttribute("aria-expanded", "false");
      await stepChoice.press("Space");
      await settings.getByRole("switch", { name: copy.compact }).press("Space");
      await expect(directCopy).toBeVisible();
      await expect(step).toHaveAttribute("aria-expanded", "false");
      await stepChoice.press("Space");
      await expect(step).toHaveAttribute("aria-expanded", "true");
    });

    test("reviews both targets, keeps explicit gestures, and recovers when private tabs become unavailable", async ({
      app,
      context,
      page,
    }) => {
      const workspace = await app.workspace("Paper links");
      const { chat, id } = await seedReply(app, workspace);
      const fixture = await fixtureDesktop(context, app, workspace, copy.language);
      await page.goto(app.url + "/chat/" + chat.id);
      const message = page.locator(`article[id="${id}"]`);
      const link = message.getByRole("button", { name: `Paper notes (${origin})`, exact: true });
      const dialog = page.getByRole("dialog", { name: copy.review });
      await expect(message.getByText(`(${copy.blocked})`, { exact: true })).toBeVisible();
      await expect(message.getByRole("button", { name: /Local file/ })).toHaveCount(0);
      await expect(link).toBeEnabled();
      await link.dispatchEvent("click");
      await expect(dialog).toHaveCount(0);
      await link.press("Enter");
      await expect(dialog.getByRole("button", { name: copy.cancel })).toBeFocused();
      await expect(dialog).toContainText(href);
      expect(await defaultOpens(page)).toEqual([]);
      await dialog.getByRole("button", { name: copy.trust }).press("Enter");
      expect(await defaultOpens(page)).toEqual([outsideOpen(href)]);

      const settings = await context.newPage();
      const settingPath = app.url + "/settings/this-device?show=chat-link-target";
      await settings.goto(settingPath);
      const target = settings.getByRole("combobox", { name: copy.target });
      await expect(target).toContainText(copy.defaultOption);
      await expect(target).toBeEnabled();
      await target.press("Enter");
      const defaultChoice = settings.getByRole("option", { name: copy.defaultOption, exact: true });
      const privateChoice = settings.getByRole("option", { name: copy.privateOption, exact: true });
      await expect(defaultChoice).toBeFocused();
      await expect(privateChoice).toBeEnabled();
      await settings.keyboard.press("ArrowDown");
      await expect(privateChoice).toBeFocused();
      await settings.keyboard.press("Enter");
      await expect(target).toContainText(copy.privateOption);
      await settings.reload();
      await expect(target).toContainText(copy.privateOption);

      await page.bringToFront();
      await link.press("Enter");
      await expect(dialog).toContainText(href);
      await expect(dialog.getByRole("button", { name: copy.trust })).toHaveCount(0);
      const openPrivate = dialog.getByRole("button", { name: copy.openPrivate });
      await openPrivate.dispatchEvent("click");
      expect(fixture.opened).toEqual([]);
      fixture.support.failOpen = true;
      await openPrivate.press("Enter");
      await expect(dialog.getByText("Fixture tab unavailable.", { exact: true })).toBeVisible();
      expect(await defaultOpens(page)).toEqual([outsideOpen(href)]);
      fixture.support.failOpen = false;
      await openPrivate.press("Enter");
      const viewer = page.getByRole("dialog", { name: copy.privateViewer, exact: true });
      await expect(viewer.getByRole("img")).toBeVisible();
      await expect(viewer.getByRole("textbox")).toHaveValue(href);
      expect(fixture.opened).toEqual([
        { input: { url: href }, workspace },
        { input: { url: href }, workspace },
      ]);
      await viewer.getByRole("button", { name: copy.closePrivate }).press("Enter");
      await expect(link).toBeFocused();
      await expect.poll(() => fixture.closed).toEqual([fixtureTab]);

      fixture.support.available = false;
      const status = Promise.withResolvers<void>();
      fixture.support.statusGate = status.promise;
      try {
        await page.reload();
        const riskyLink = message.getByRole("button", { name: "Older notes (http://notes.example)" });
        await expect(riskyLink).toBeEnabled();
        await riskyLink.press("Enter");
        await expect(dialog).toContainText(risky);
        await expect(dialog.getByRole("status")).toHaveText(copy.checking);
        expect(await defaultOpens(page)).toEqual([]);
      } finally {
        fixture.support.statusGate = null;
        status.resolve();
      }
      await expect(dialog.getByRole("status")).toContainText(copy.fallback);
      await expect(dialog.getByRole("button", { name: copy.openPrivate })).toHaveCount(0);
      expect(await defaultOpens(page)).toEqual([]);
      const openDefault = dialog.getByRole("button", { name: copy.openDefault });
      await openDefault.dispatchEvent("click");
      expect(await defaultOpens(page)).toEqual([]);
      await openDefault.press("Enter");
      expect(await defaultOpens(page)).toEqual([outsideOpen(risky)]);
      expect(fixture.opened).toHaveLength(2);

      await settings.bringToFront();
      await settings.reload();
      await expect(target).toContainText(copy.privateOption);
      await expect(target).toBeEnabled();
      await expect(target).toHaveAccessibleDescription(copy.privateRequirement);
      await target.press("Enter");
      await expect(privateChoice).toBeDisabled();
      await settings.keyboard.press("Escape");
      expect(fixture.outside).toEqual([]);
    });
  });
}
