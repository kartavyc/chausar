import type { Conversation, NoticesNow } from "../../src/contracts";
import { expect, test } from "./fixtures";

const replies = [
  {
    language: "html",
    title: "Stage & seating",
    source: [
      "<!doctype html><head><!-- <title>Hidden title</title> -->",
      "<title>Stage &amp; seating</title></head>",
      '<script>window.fixtureRan = true</script><img src="https://rich-reply.invalid/pixel">',
      '<iframe src="https://rich-reply.invalid/frame"></iframe>',
    ].join("\n"),
  },
  { language: "poster", title: "Workshop Saturday", source: '[{"headline":"Workshop Saturday"}]' },
  { language: "chart", title: "Weekly seats", source: "type: bar\ntitle: Weekly seats\nDay,Seats\nFri,12" },
] as const;

for (const { language, title, source } of replies) {
  test(`a standalone ${language} reply supplies the card, chat excerpt and opted-in notice title`, async ({
    app,
    page,
  }) => {
    const ws = await app.workspace("Fixture workshop");
    await app.call(
      "briefings.settings_save",
      {
        morning: false,
        morning_at: "08:00",
        evening: false,
        evening_at: "18:00",
        quiet_from: "00:00",
        quiet_to: "00:00",
      },
      ws,
    );
    const agent = (await app.call("agents.create", { name: "Nila", notify: "everything" }, ws)) as {
      id: string;
    };
    const chat = (await app.call(
      "conversations.create",
      { title: "Review the workshop", agent_ids: [agent.id] },
      ws,
    )) as Conversation;
    const path = "/chat/" + chat.id;
    const request = "Prepare the fixture " + language;
    const text = "```" + language + "\n" + source + "\n```";
    app.ai.turns.push({ when: request, steps: [() => ({ text })] });
    await app.call("messages.send", { conversation_id: chat.id, text: request }, ws);

    const notice = async (reply_titles: boolean, language: "en" | "hi" = "en") =>
      (
        (await app.call(
          "notices.list",
          { language, ...(reply_titles && { reply_titles }) },
          ws,
        )) as NoticesNow
      ).list.find((item) => item.kind === "agent_done" && item.path === path);
    await expect.poll(() => notice(true)).toMatchObject({ body: title });
    expect(await notice(true, "hi")).toMatchObject({ title: "काम पूरा हुआ", body: title });
    expect(await notice(false)).toMatchObject({ body: "Open the chat to see the result." });
    await app.call("agents.update", { id: agent.id, notify: "nothing", expected_notify: "everything" }, ws);
    expect(await notice(true)).toBeUndefined();

    const outside: string[] = [];
    await page.route("https://rich-reply.invalid/**", async (route) => {
      outside.push(route.request().url());
      await route.abort();
    });
    await app.open(page, path, ws);
    const card = page.getByRole("heading", { name: title, exact: true });
    await expect(card).toBeVisible();
    await page.getByRole("button", { name: "Conversations", exact: true }).click();
    const row = page.locator("li", { has: page.getByRole("link", { name: chat.title, exact: true }) });
    await expect(row).toContainText(title);
    await expect(row).not.toContainText("```");
    const expand = card.locator("..").getByRole("button", { name: "Expand interactive reply" });
    await expand.click();
    const dialog = page.getByRole("dialog", { name: title });
    await expect(dialog).toBeVisible();
    if (language === "html") {
      await expect(dialog.locator("script, img, iframe, [src], [onerror]")).toHaveCount(0);
      expect(await page.evaluate(() => Reflect.get(window, "fixtureRan"))).toBeUndefined();
      expect(outside).toEqual([]);
      await page.keyboard.press("Escape");
      await page.getByText("Source", { exact: true }).click();
      await expect(
        page.locator("pre").filter({ hasText: "<title>Stage &amp; seating</title>" }),
      ).toBeVisible();
    }
  });
}
