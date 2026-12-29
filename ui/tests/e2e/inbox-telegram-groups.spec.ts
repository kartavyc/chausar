import type { Page } from "@playwright/test";
import type { Agent, Ops, SenderPairingCode, ThreadRow, ThreadView } from "../../src/contracts";
import { expect, KEYS, test } from "./fixtures";
import { pairMember } from "./pair-member";
import { telegramStandIn } from "./telegram-stand-in";

type Membership = Ops["inbox.telegram_groups"]["output"][number];
const group = { chat: -501, group: true, title: "Paper workshop" };

const people = [
  { from: 7001, name: "Asha", desk: "Poster desk" },
  { from: 7002, name: "Ravi", desk: "Print desk" },
  { from: 7003, name: "Mina", desk: "Supply desk" },
] as const;

function onlyEngine(page: Page, origin: string) {
  return page.route("**/*", (route) =>
    new URL(route.request().url()).origin === origin ? route.continue() : route.abort(),
  );
}

test("owner decisions control each paired Telegram member’s group access", async ({
  fresh: app,
  page,
  browser,
}) => {
  test.setTimeout(90_000);
  await onlyEngine(page, app.url);
  await app.call("providers.connect", { id: "openai", key: KEYS.good, base_url: app.ai.url });
  const ws = await app.workspace("Telegram group review");
  const agents = await Promise.all(
    people.map(
      async ({ desk }) =>
        (await app.call(
          "agents.create",
          {
            name: desk,
            provider_id: "openai",
            wait_for_ai: true,
            plan_first: false,
            skills: ["@none"],
            tools: ["@none"],
          },
          ws,
        )) as Agent,
    ),
  );
  const [poster, print, supply] = agents;
  const bot = await telegramStandIn();
  const list = () => app.call("inbox.telegram_groups", {}, ws) as Promise<Membership[]>;
  const threads = () => app.call("inbox.threads", { channel: "telegram" }, ws) as Promise<ThreadRow[]>;
  const view = (id: string) => app.call("inbox.thread", { id }, ws) as Promise<ThreadView>;
  app.ai.asked = [];
  const review = "Review this Telegram group message for the owner.";
  app.ai.turns.push({ when: review, steps: [() => ({ text: "Group message reviewed." })] });
  async function checkRoutes(expected: Agent[], phrases: string[], quotes: string[] = []) {
    // Check the real background reviews. No group-wide read tool should be available.
    const reviews = async () => {
      const runs = (await app.call("runs.list", {}, ws)) as Ops["runs.list"]["output"];
      return runs.filter((r) => r.title === "Review a Telegram group message");
    };
    await expect
      .poll(async () => (await reviews()).filter((r) => r.state === "done").length, { timeout: 15_000 })
      .toBe(expected.length);
    const rows = await reviews();
    expect(rows.map((r) => r.agent_id).sort()).toEqual(expected.map((a) => a.id).sort());
    for (const row of rows) {
      expect(row.tools).toEqual([]);
      expect(await app.call("runs.calls", { id: row.id }, ws)).toEqual([]);
    }
    const requests = app.ai.asked!.filter((r) => JSON.stringify(r.input).includes(review));
    expect(requests).toHaveLength(phrases.length);
    for (const request of requests) expect(request.tools ?? []).toHaveLength(0);
    const all = [...phrases, ...quotes];
    for (const text of new Set(all)) {
      expect(requests.filter((r) => JSON.stringify(r.input).includes(text))).toHaveLength(
        all.filter((p) => p === text).length,
      );
    }
  }
  const post = (person: { from: number; name: string }, text: string) =>
    bot.push({ ...group, ...person, text });
  try {
    for (const person of people)
      bot.push({ ...person, chat: person.from, text: "Hello from my direct chat." });
    post(people[0], "@studio_bot From Asha before pairing.");
    const { connection_id } = (await app.call(
      "connections.start",
      {
        connector: "telegram",
        config: { base_url: bot.url, long_poll_seconds: 0, poll_seconds: 5, timeout_seconds: 2 },
      },
      ws,
    )) as { connection_id: string };
    await app.call("connections.finish", { connection_id, values: { token: "123:fictional" } }, ws);
    await expect.poll(async () => (await threads()).length).toBe(4);
    const initial = await threads();
    const room = initial.find((thread) => thread.group_chat)!;
    await app.open(page, `/inbox?t=${room.id}`, ws);
    await page.getByRole("button", { name: "Channels & settings" }).click();
    await page.getByRole("button", { name: "Telegram groups", exact: true }).click();
    const panel = page.getByRole("dialog", { name: "Telegram groups", exact: true });
    await expect(panel.getByText("No Telegram group requests")).toBeVisible();

    // Real polling and one-time direct pairing, with the group still waiting for a decision.
    for (const [index, person] of people.entries()) {
      const { id } = initial.find((thread) => thread.external_thread === String(person.from))!;
      const { reply_revision } = await view(id);
      const { code } = (await app.call(
        "inbox.pair_start",
        {
          thread_id: id,
          reply_revision,
          agent_id: agents[index]!.id,
        },
        ws,
      )) as SenderPairingCode;
      const replyTo = bot.push({ ...person, chat: person.from, text: `/start ${code}` });
      bot.push({ ...person, chat: person.from, text: "Confirm pairing", replyTo });
      await expect.poll(async () => (await view(id)).thread.assigned_agent).toBe(agents[index]!.id);
    }
    for (const person of people) post(person, `@studio_bot Pending message from ${person.name}.`);
    const row = (name: string) => panel.getByRole("listitem").filter({ hasText: name });
    await expect(row("Asha").getByText("Awaiting group approval")).toBeVisible({ timeout: 15_000 });
    await expect(row("Ravi").getByText("Awaiting group approval")).toBeVisible();
    await expect(row("Mina").getByText("Awaiting group approval")).toBeVisible();
    const pending = await list();
    expect(pending).toHaveLength(3);
    expect(await app.call("runs.list", {}, ws)).toEqual([]);

    const ravi = pending.find((entry) => entry.member_id === "7002")!;
    const member = await pairMember(app, ws);
    await expect(member.call("inbox.telegram_groups", {}, ws)).rejects.toThrow();
    await expect(
      member.call(
        "inbox.telegram_group_decide",
        { id: ravi.id, revision: ravi.revision, action: "approve" },
        ws,
      ),
    ).rejects.toThrow();
    const memberPage = await browser.newPage();
    try {
      await onlyEngine(memberPage, app.url);
      await memberPage.addInitScript(
        ([host, workspace]) => {
          localStorage.setItem("chausar.workspace", JSON.stringify({ [host]: workspace }));
          sessionStorage.setItem(`chausar.window-workspace.${host}`, workspace);
        },
        [new URL(app.url).host, ws] as const,
      );
      await memberPage.goto(`${app.url}/#token=${member.token}`);
      await expect(memberPage.locator("main").first()).toBeVisible();
      await memberPage.goto(`${app.url}/inbox?t=${room.id}`);
      await expect(
        memberPage.getByText("@studio_bot Pending message from Ravi.", { exact: true }),
      ).toBeVisible();
      await memberPage.getByRole("button", { name: "Channels & settings" }).click();
      await expect(memberPage.getByRole("dialog", { name: "Inbox settings" })).toBeVisible();
      await expect(memberPage.getByRole("button", { name: "Telegram groups" })).toHaveCount(0);
    } finally {
      await memberPage.context().close();
    }

    await row("Asha").getByRole("button", { name: "Approve", exact: true }).click();
    const approve = page.getByRole("dialog", { name: "Approve group access" });
    await expect(approve.getByText("Asha · 7001", { exact: true })).toBeVisible();
    await expect(approve.getByText("Paper workshop · -501", { exact: true })).toBeVisible();
    await expect(approve.getByText(`Poster desk · ${poster!.id}`, { exact: true })).toBeVisible();
    await expect(approve.getByText(/applies only to future messages/)).toBeVisible();
    await approve.getByRole("button", { name: "Approve group access" }).click();
    await expect(row("Asha").getByText("Group access approved")).toBeVisible();

    await expect(row("Asha").getByText("Current message only")).toBeVisible();
    await expect(row("Ravi").getByRole("button", { name: "Include recent messages" })).toHaveCount(0);
    await row("Asha").getByRole("button", { name: "Include recent messages" }).click();
    const history = page.getByRole("dialog", { name: "Include recent messages" });
    await expect(history.getByText("Asha · 7001", { exact: true })).toBeVisible();
    await expect(history.getByText(/10 earlier texts/)).toBeVisible();
    await history.getByRole("button", { name: "Include recent messages" }).click();
    await expect(row("Asha").getByText("Recent messages included")).toBeVisible();

    // A second owner decision wins while Ravi’s earlier review stays open.
    await row("Ravi").getByRole("button", { name: "Decline", exact: true }).click();
    const stale = page.getByRole("dialog", { name: "Decline group access" });
    await expect(stale.getByText(`Print desk · ${print!.id}`, { exact: true })).toBeVisible();
    await app.call(
      "inbox.telegram_group_decide",
      { id: ravi.id, revision: ravi.revision, action: "approve" },
      ws,
    );
    await stale.getByRole("button", { name: "Decline group access" }).click();
    await expect(panel.getByRole("alert")).toContainText("This group request changed.");
    await expect(row("Ravi").getByText("Group access approved")).toBeVisible();
    expect(await app.call("runs.list", {}, ws)).toEqual([]);

    await page.evaluate(() => localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi" })));
    await page.reload();
    await page.getByRole("button", { name: "चैनल और सेटिंग" }).click();
    await page.getByRole("button", { name: "Telegram समूह", exact: true }).click();
    const hindi = page.getByRole("dialog", { name: "Telegram समूह", exact: true });
    const mine = (name: string) => hindi.getByRole("listitem").filter({ hasText: name });
    await expect(mine("Asha").getByText("हाल के संदेश शामिल हैं")).toBeVisible();
    await expect(mine("Ravi").getByText("सिर्फ़ मौजूदा संदेश")).toBeVisible();
    await mine("Mina").getByRole("button", { name: "अस्वीकार करें", exact: true }).click();
    const decline = page.getByRole("dialog", { name: "समूह की पहुँच अस्वीकार करें" });
    await expect(decline.getByText(`Supply desk · ${supply!.id}`, { exact: true })).toBeVisible();
    await decline.getByRole("button", { name: "समूह की पहुँच अस्वीकार करें" }).click();
    await expect(mine("Mina").getByText("समूह की पहुँच अस्वीकार की गई")).toBeVisible();

    // Each approved agent can read the new post once. The earlier posts stay in the human inbox.
    const approvedText = "@studio_bot Please review the next print layout.";
    post(people[0], approvedText);
    const inboxTexts = async () => (await view(room.id)).messages.map((message) => message.text);
    await expect.poll(inboxTexts, { timeout: 15_000 }).toContain(approvedText);
    await checkRoutes([poster!, print!], [approvedText, approvedText]);

    await mine("Ravi").getByRole("button", { name: "इस सदस्य के लिए समूह छोड़ें" }).click();
    const leave = page.getByRole("dialog", { name: "इस सदस्य के लिए समूह छोड़ें" });
    await expect(leave.getByText("Ravi · 7002", { exact: true })).toBeVisible();
    await leave.getByRole("button", { name: "इस सदस्य के लिए समूह छोड़ें" }).click();
    await expect(mine("Ravi").getByText("समूह छोड़ दिया")).toBeVisible();
    await expect(mine("Asha").getByText("समूह की पहुँच मंज़ूर है")).toBeVisible();

    const blocked = [
      "@studio_bot From a member who left.",
      "@studio_bot From a declined member.",
      "Asha’s unaddressed post.",
      "@studio_bot From someone without direct pairing.",
    ];
    post(people[1], blocked[0]!);
    post(people[2], blocked[1]!);
    post(people[0], blocked[2]!);
    post({ from: 7004, name: "Noor" }, blocked[3]!);
    const last = "@studio_bot Please check the workshop date.";
    post(people[0], last);
    await expect.poll(inboxTexts, { timeout: 15_000 }).toEqual(expect.arrayContaining([...blocked, last]));
    await checkRoutes([poster!, print!, poster!], [approvedText, approvedText, last], [approvedText]);
    const stop = "हाल के संदेश शामिल करना बंद करें";
    await mine("Asha").getByRole("button", { name: stop }).click();
    await page.getByRole("dialog", { name: stop }).getByRole("button", { name: stop }).click();
    await expect(mine("Asha").getByText("सिर्फ़ मौजूदा संदेश")).toBeVisible();
    for (const text of blocked) expect(JSON.stringify(app.ai.asked)).not.toContain(text);
    expect(await list()).toHaveLength(3);
    expect(bot.sent).toEqual([]);
  } finally {
    await bot.stop();
  }
});
