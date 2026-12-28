import { randomUUID } from "node:crypto";
import type { Locator, Page } from "@playwright/test";
import type { Conversation, Pairing } from "../../src/contracts";
import { contrast } from "../../src/kit/palette";
import { type Stage, expect, KEYS, test } from "./fixtures";
import { caller } from "./seed";

const settings = "/settings/workspace?show=chat-colour";

async function pair(app: Stage, ws: string, name: string, role: "member" | "viewer") {
  const { code } = (await app.call("devices.pair_start", { role, workspaces: [ws] })) as Pairing;
  const response = await fetch(app.url + "/api/pair", {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ code, name }),
  });
  const { ok } = (await response.json()) as { ok: { token: string } };
  return {
    call: caller(app.url, ok.token),
    async open(page: Page, path: string) {
      await page.addInitScript(
        ([host, id]) => {
          localStorage.setItem("chausar.workspace", JSON.stringify({ [host]: id }));
          sessionStorage.setItem("chausar.window-workspace." + host, id);
        },
        [new URL(app.url).host, ws] as const,
      );
      await page.goto(app.url + "/#token=" + ok.token);
      await expect(page.locator("main").first()).toBeVisible();
      await page.goto(app.url + path);
    },
  };
}

async function post(call: Stage["call"], ws: string, chat: Conversation, message: string) {
  const rooms = (await call("people.audiences", { for_post: true }, ws)) as {
    workspace_id: string;
    review?: { revision: string };
  }[];
  await call(
    "messages.post_to_team",
    {
      conversation_id: chat.id,
      text: message,
      request_id: randomUUID(),
      expected_agents: [...chat.agent_ids].sort(),
      expected_access: rooms.find((room) => room.workspace_id === ws)?.review?.revision,
    },
    ws,
  );
}

async function checkContrast(element: Locator, background?: string) {
  const colours = await element.evaluate((el, base) => {
    const canvas = document.createElement("canvas").getContext("2d")!;
    const css = getComputedStyle(el);
    return [base ? css.getPropertyValue(base) : css.backgroundColor, css.color].map((value) => {
      canvas.fillStyle = value;
      canvas.fillRect(0, 0, 1, 1);
      return (
        "#" +
        Array.from(canvas.getImageData(0, 0, 1, 1).data.slice(0, 3), (x) =>
          x.toString(16).padStart(2, "0"),
        ).join("")
      );
    });
  }, background);
  expect(contrast(colours[0]!, colours[1]!)).toBeGreaterThanOrEqual(4.5);
}

const languages = [
  {
    locale: "en",
    title: "Your chat colour",
    code: "Colour code",
    save: "Save colour",
    default: "Default",
    cancel: "Cancel",
    preview: "I’ll bring the notes to our next meeting.",
    member: "Anika",
    said: "Anika said",
    ownerSaid: "Workspace owner said",
    ownerMessage: "The draft is ready.",
    memberMessage: "I’ll bring the checklist.",
  },
  {
    locale: "hi",
    title: "आपकी चैट का रंग",
    code: "रंग का कोड",
    save: "रंग सहेजें",
    default: "मूल",
    cancel: "रद्द करें",
    preview: "मैं अगली बैठक में नोट्स लाऊँगा।",
    member: "अनिका",
    said: "अनिका ने कहा",
    ownerSaid: "वर्कस्पेस का मालिक ने कहा",
    ownerMessage: "मसौदा तैयार है।",
    memberMessage: "मैं सूची लाऊँगी।",
  },
] as const;

for (const words of languages) {
  test(`shared chat colours keep sender attribution in ${words.locale}`, async ({
    fresh: app,
    page,
    browser,
  }) => {
    await app.call("providers.connect", { id: "openai", key: KEYS.good, base_url: app.ai.url });
    const ws = await app.workspace("River workshop");
    const lead = (await app.call("agents.lead", {}, ws)) as { id: string };
    const helper = (await app.call("agents.create", { name: "Workshop helper" }, ws)) as { id: string };
    const chat = (await app.call(
      "conversations.create",
      { title: "Workshop planning", kind: "group", agent_ids: [lead.id, helper.id] },
      ws,
    )) as Conversation;
    const member = await pair(app, ws, words.member, "member");
    const context = await browser.newContext();
    try {
      const joined = await context.newPage();
      for (const screen of [page, joined]) {
        await screen.addInitScript((language) => {
          localStorage.setItem("chausar.prefs", JSON.stringify({ language }));
        }, words.locale);
      }
      const editor = (screen: Page) => {
        const entry = screen.getByRole("button", { name: new RegExp(words.title) });
        const dialog = screen.getByRole("dialog", { name: words.title });
        return {
          entry,
          dialog,
          code: dialog.getByRole("textbox", { name: words.code }),
          save: dialog.getByRole("button", { name: words.save }),
        };
      };
      const owner = editor(page);
      const self = editor(joined);
      const path = "/chat/" + chat.id;
      await app.open(page, settings, ws);
      await owner.entry.click();
      await owner.code.fill("#1F6FEB");
      await owner.save.click();
      await expect(owner.entry).toContainText("#1F6FEB");
      await page.goto(app.url + path);
      await member.open(joined, path);
      await post(app.call, ws, chat, words.ownerMessage);
      await post(member.call, ws, chat, words.memberMessage);

      const memberRow = page.getByRole("article", { name: words.said });
      const ownerRow = joined.getByRole("article", { name: words.ownerSaid });
      const tinted = (row: Locator) => row.locator("[style*='border-inline-start-color']");
      await expect(memberRow.getByText(words.memberMessage)).toBeVisible();
      await expect(tinted(memberRow)).toHaveCount(0);
      await expect(tinted(ownerRow)).toContainText(words.ownerMessage);

      await joined.goto(app.url + settings);
      await self.entry.click();
      await self.code.fill("red");
      await expect(self.save).toBeDisabled();
      await self.code.fill("#bd4279");
      await expect(self.dialog.getByText(words.preview)).toHaveCSS("border-inline-start-width", "3px");
      await self.dialog.getByRole("button", { name: words.cancel }).click();
      await expect(self.entry).toContainText(words.default);
      await expect(tinted(memberRow)).toHaveCount(0);

      await self.entry.click();
      await self.code.fill("#BD4279");
      await self.save.click();
      await expect(self.entry).toContainText("#BD4279");
      await expect(tinted(memberRow)).toContainText(words.memberMessage);
      for (const scheme of ["light", "dark"] as const) {
        await page.emulateMedia({ colorScheme: scheme });
        await expect(page.locator("html")).toHaveAttribute("data-theme", scheme);
        await expect(memberRow.getByText(words.member, { exact: true })).toBeVisible();
        await checkContrast(tinted(memberRow));
        await checkContrast(memberRow.getByText(words.member, { exact: true }), "--bg");
      }

      await joined.reload();
      await expect(self.entry).toContainText("#BD4279");
      await self.entry.click();
      await self.dialog.getByRole("button", { name: words.default }).click();
      await self.save.click();
      await expect(self.entry).toContainText(words.default);
      await expect(tinted(memberRow)).toHaveCount(0);
      await joined.goto(app.url + path);
      await expect(tinted(ownerRow)).toContainText(words.ownerMessage);

      if (words.locale === "hi") {
        const viewer = await pair(app, ws, "समीक्षक", "viewer");
        const reader = await browser.newContext();
        try {
          const screen = await reader.newPage();
          await screen.addInitScript(() => {
            localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi" }));
          });
          await viewer.open(screen, settings);
          await expect(screen.getByRole("alert")).toContainText("यह सेटिंग यहाँ उपलब्ध नहीं है।");
          await expect(editor(screen).entry).toHaveCount(0);
        } finally {
          await reader.close();
        }
      }
    } finally {
      await context.close();
    }
  });
}
