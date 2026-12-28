import type {
  Agent,
  Conversation,
  Dashboard,
  Message,
  MessageSent,
  PageQuestionReview,
  Run,
} from "../../src/contracts";
import { expect, KEYS, test } from "./fixtures";

for (const group of [false, true]) {
  test(`page questions reach the author in the original ${group ? "discussion" : "private chat"} only`, async ({
    fresh: app,
    page,
  }) => {
    test.setTimeout(60_000);
    await app.call("providers.connect", { id: "openai", key: KEYS.good, base_url: app.ai.url });
    const ws = await app.workspace("Sample workshop");
    const call = <T>(op: string, input: unknown = {}) => app.call(op, input, ws) as Promise<T>;
    const author = await call<Agent>("agents.create", { name: "Ira", plan_first: false, skills: ["@none"] });
    const other = await call<Conversation>("conversations.create", {
      title: "Unrelated notes",
      agent_ids: [author.id],
    });
    const lead = await call<Conversation>("conversations.create", { title: "Lead chat" });
    const room = await call<Conversation>("conversations.create", {
      title: "Workshop planning",
      agent_ids: group ? [lead.agent_ids[0], author.id] : [author.id],
    });
    const chat = group
      ? await call<Conversation>("conversations.discuss", { channel_id: room.id, title: "Paper supplies" })
      : room;
    const send = async (id: string, text: string) => {
      const sent = await call<MessageSent>("messages.send", { conversation_id: id, text, to: [author.id] });
      await expect
        .poll(() => call("runs.get", { id: sent.run_id }), { timeout: 15000 })
        .toMatchObject({ state: "done" });
    };
    const make = "Prepare the workshop count.";
    const question = "What should we check first?";
    const answer = "Start with the paper stock.";
    app.ai.turns.push(
      {
        when: make,
        steps: [
          () => ({
            tool: {
              name: "dashboards.save",
              input: {
                title: "Workshop counts",
                pages: [
                  {
                    title: "This week",
                    widgets: [
                      { kind: "stat", title: "Sample total", query: { type: "lead" } },
                      { kind: "text", title: "Reminder", options: { text: "Do not send this private note" } },
                    ],
                  },
                ],
              },
            },
          }),
          () => ({ text: "Count saved." }),
        ],
      },
      { when: question, steps: [() => ({ text: answer })] },
    );
    await send(other.id, "Only in the other private chat.");
    await send(chat.id, make);
    const boards = await call<Dashboard[]>("dashboards.list");
    expect(boards).toMatchObject([{ created_by: "agent:" + author.id }]);
    const board = boards[0]!;
    const target = { id: board.id, page: board.pages[0]!.id, version: board.version };
    const review = await call<PageQuestionReview>("dashboards.page_question", target);
    expect(review).toMatchObject({ agent_id: author.id, conversation_id: chat.id, group });
    app.ai.asked = [];
    let submitted: unknown;
    page.on("websocket", (socket) =>
      socket.on("framesent", ({ payload }) => {
        if (String(payload).includes('"op":"dashboards.page_ask"')) {
          submitted = (JSON.parse(String(payload)) as { input: unknown }).input;
        }
      }),
    );
    await app.open(page, "/dashboards/" + board.id, ws);
    await page.getByRole("button", { name: "Ask about this page" }).click();
    const dialog = page.getByRole("dialog", { name: "Ask about this page" });
    await expect(dialog).toContainText(
      group ? "group chat “Paper supplies”" : "private chat “Workshop planning”",
    );
    await expect(dialog.getByRole("link", { name: "Open original chat" })).toHaveAttribute(
      "href",
      "/chat/" + chat.id,
    );
    await expect(dialog.getByRole("checkbox")).not.toBeChecked();
    await dialog.getByLabel("Your question").fill(question);
    await dialog.getByRole("button", { name: "Ask", exact: true }).click();
    await expect(dialog.getByRole("status")).toContainText(answer, { timeout: 15000 });
    expect(submitted).toMatchObject({ target, question, figures: null });
    // Replaying a lost response must find this same ask, including in a busy room.
    await expect(call("dashboards.page_ask", submitted)).resolves.toMatchObject({ text: answer });
    const prompts = app.ai.asked.filter((x) => JSON.stringify(x.input).includes(question));
    expect(prompts).toHaveLength(1);
    expect(prompts[0]?.tools ?? []).toEqual([]);
    expect(JSON.stringify(prompts[0]?.input)).toContain("This week");
    expect(JSON.stringify(prompts[0]?.input)).not.toMatch(
      /Only in the other private chat|Do not send this private note|Sample total/,
    );
    const messages = (id: string) => call<Message[]>("messages.list", { conversation_id: id });
    expect(
      (await messages(chat.id)).filter((m) => m.parts.some((p) => p.type === "text" && p.text === answer)),
    ).toMatchObject([{ sender: { kind: "agent", agent_id: author.id } }]);
    for (const id of [other.id, lead.id, ...(group ? [room.id] : [])]) {
      expect(JSON.stringify(await messages(id))).not.toContain(answer);
    }
    expect(
      (await call<Run[]>("runs.list", { conversation_id: chat.id })).filter((r) => r.kind === "ask"),
    ).toMatchObject([{ agent_id: author.id, state: "done" }]);
    const request = { target, binding: review.binding, key: "stale", question };
    // A direct chat can become a group without losing its original agent.
    // A discussion has no seats of its own once its author leaves the channel.
    await call("conversations.update", {
      id: room.id,
      agent_ids: group ? [lead.agent_ids[0]] : [author.id, lead.agent_ids[0]],
    });
    await expect(call("dashboards.page_ask", request)).rejects.toThrow();
    await expect(call("dashboards.page_question", target)).rejects.toThrow();
    expect(app.ai.asked.filter((x) => JSON.stringify(x.input).includes(question))).toHaveLength(1);
  });
}
