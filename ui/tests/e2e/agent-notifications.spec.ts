import type { Approval, Conversation, NoticesNow, Notify } from "../../src/contracts";
import { expect, test } from "./fixtures";

const wording = {
  en: {
    group: "When it may tell you",
    never: /^Never/,
    all: /^Whenever it finishes or needs me/,
    save: "Save notification level",
    load: "Load saved choice",
    stale: "The notification level changed elsewhere. Load the saved choice before editing again.",
    failure: "That is not in this workspace.",
  },
  hi: {
    group: "यह आपको कब बताए",
    never: /^कभी नहीं/,
    all: /^जब भी काम पूरा हो या मेरी ज़रूरत हो/,
    save: "सूचना स्तर सहेजें",
    load: "सहेजा गया विकल्प लोड करें",
    stale: "सूचना स्तर कहीं और बदला गया है। फिर से बदलाव करने से पहले सहेजा गया विकल्प लोड करें।",
    failure: "वह इस वर्कस्पेस में नहीं है।",
  },
} as const;

for (const language of ["en", "hi"] as const) {
  test(`a failed or stale notification edit can be reviewed and saved in ${language}`, async ({
    app,
    page,
  }) => {
    const words = wording[language];
    const ws = await app.workspace("Fixture notices");
    const { id } = (await app.call("agents.create", { name: "Kiran", notify: "needs_you" }, ws)) as {
      id: string;
    };
    await page.addInitScript((language) => {
      localStorage.setItem("chausar.prefs", JSON.stringify({ language }));
    }, language);
    const sent: { notify: Notify; expected_notify: Notify }[] = [];
    const heldReads = new Set<number>();
    const releaseReads = Promise.withResolvers<void>();
    let holdReads = false;
    await page.routeWebSocket("**/rpc", (socket) => {
      const host = socket.connectToServer();
      host.onMessage(async (raw) => {
        const reply = JSON.parse(String(raw));
        if (heldReads.has(reply.id)) await releaseReads.promise;
        socket.send(raw);
      });
      socket.onMessage(async (raw) => {
        const request = JSON.parse(String(raw));
        if (holdReads && request.op === "agents.get" && request.workspace === ws && request.input.id === id) {
          heldReads.add(request.id);
        }
        if (request.op === "agents.update" && request.workspace === ws && request.input.id === id) {
          sent.push(request.input);
          if (sent.length === 1) {
            socket.send(
              JSON.stringify({
                id: request.id,
                error: { code: "not_found", message: wording.en.failure },
              }),
            );
            return;
          }
          if (sent.length === 2) {
            // Keep the other writer's event-driven refresh in flight when the owner reloads.
            holdReads = true;
            await app.call("agents.update", { id, notify: "everything" }, ws);
          }
        }
        host.send(raw);
      });
    });
    const read = () => app.call("agents.get", { id }, ws);
    await app.open(page, `/agents/${id}?tab=preferences`, ws);
    const group = page.getByRole("radiogroup", { name: words.group });
    const never = group.getByRole("radio", { name: words.never });
    const save = page.getByRole("button", { name: words.save, exact: true });
    await never.click();
    await save.click();
    await expect(page.getByRole("alert").filter({ hasText: words.failure })).toBeVisible();
    expect(await read()).toMatchObject({ notify: "needs_you" });
    await expect(never).toBeChecked();
    const stale = page.getByRole("alert").filter({ hasText: words.stale });
    const load = page.getByRole("button", { name: words.load, exact: true });
    const all = group.getByRole("radio", { name: words.all });
    try {
      await save.click();
      await expect(stale).toBeVisible();
      expect(await read()).toMatchObject({ notify: "everything" });
      await expect.poll(() => heldReads.size).toBeGreaterThan(0);
      await expect(never).toBeDisabled();
      await expect(load).toBeEnabled();
      holdReads = false;
      await load.click();
      await expect(all).toBeChecked();
      await expect(all).toBeEnabled();
      await expect(stale).toHaveCount(0);
    } finally {
      releaseReads.resolve();
    }
    await never.click();
    await save.click();
    await expect.poll(read).toMatchObject({ notify: "nothing" });
    expect(sent.map(({ notify, expected_notify }) => [notify, expected_notify])).toEqual([
      ["nothing", "needs_you"],
      ["nothing", "needs_you"],
      ["nothing", "everything"],
    ]);
  });
}

test("a muted agent's pending approval stays in Home and Approvals", async ({ app, page }) => {
  const ws = await app.workspace("Fixture approvals");
  const { id } = (await app.call(
    "agents.create",
    { name: "Kiran", autonomy: "suggest", notify: "nothing" },
    ws,
  )) as { id: string };
  const chat = (await app.call("conversations.create", { agent_ids: [id] }, ws)) as Conversation;
  const request = "Prepare the fixture stock note";
  app.ai.turns.push({
    when: request,
    steps: [
      () => ({ tool: { name: "files.write", input: { path: "fixture-stock.txt", text: "Sample notes" } } }),
      () => ({ text: "I asked for approval." }),
    ],
  });
  await app.call("messages.send", { conversation_id: chat.id, text: request }, ws);
  const pending = async () => (await app.call("approvals.list", { state: "pending" }, ws)) as Approval[];
  await expect.poll(pending).toContainEqual(expect.objectContaining({ tool: "files.write", agents: [id] }));
  const approval = (await pending()).find((item) => item.tool === "files.write")!;
  const notice = async (language: "en" | "hi") =>
    ((await app.call("notices.list", { language }, ws)) as NoticesNow).list.find((item) =>
      item.things.includes(approval.id),
    );
  expect(await notice("en")).toBeUndefined();
  expect(await notice("hi")).toBeUndefined();

  await app.open(page, "/", ws);
  await expect(page.getByRole("region", { name: "Needs you" }).getByText(approval.summary)).toBeVisible();
  await page.goto(app.url + `/agents/${id}?tab=preferences`);
  await page.getByRole("link", { name: "Open Approvals", exact: true }).click();
  await expect(page).toHaveURL(app.url + "/approvals");
  await expect(page.getByRole("main").getByText(approval.summary).first()).toBeVisible();
  expect(await pending()).toContainEqual(approval);

  await app.call("agents.update", { id, notify: "needs_you", expected_notify: "nothing" }, ws);
  expect(await notice("en")).toMatchObject({ kind: "needs_you", title: "This needs you" });
  expect(await notice("hi")).toMatchObject({ kind: "needs_you", title: "यह आपकी हाँ का इंतज़ार कर रहा है" });
});
