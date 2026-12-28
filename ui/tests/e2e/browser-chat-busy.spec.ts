import { createServer } from "node:http";
import type { AddressInfo } from "node:net";
import type { Agent, Conversation, MessageSend, RecentTabUse, Tab } from "../../src/contracts";
import { expect, test } from "./fixtures";

// No password or payment fields: those would hand the tab to the owner when an agent reads it.
const site = createServer((_req, res) => {
  res.setHeader("content-type", "text/html; charset=utf-8");
  res.end(`<!doctype html><title>Unshared tab title</title>
    <style>body{font:18px sans-serif;margin:24px}button{font:inherit}</style>
    <section>
      <p>Public catalogue notes<span hidden>Hidden note</span></p>
      <button>Review the widget</button>
      <p>${"Delivery details ".repeat(20)}Tail past the preview</p>
    </section>
    <section data-private><p>Restricted record</p></section>`);
});
test.beforeAll(async () => {
  await new Promise<void>((ok) => site.listen(0, "127.0.0.1", ok));
});
test.afterAll(() => site.close());

test("see another chat busy on a tab, then share that exact tab and a reviewed excerpt with this chat only", async ({
  page,
  app,
}, info) => {
  test.setTimeout(100_000);
  const ws = await app.workspace("Supplier desk");
  const main = (await app.call("conversations.create", { title: "Launch review" }, ws)) as Conversation;
  const lead = main.agent_ids[0]!;
  // Another agent's tab is out of this chat's reach until the owner shares it.
  const kavi = (await app.call(
    "agents.create",
    { name: "Kavi", provider_id: "openai", autonomy: "autonomous" },
    ws,
  )) as Agent;
  const supplier = (await app.call(
    "conversations.create",
    { title: "Supplier follow-up", agent_ids: [kavi.id] },
    ws,
  )) as Conversation;
  const unshared = (await app.call("conversations.create", { title: "Unshared check" }, ws)) as Conversation;
  const url = "http://127.0.0.1:" + (site.address() as AddressInfo).port + "/supplier-notes";

  let tab = "";
  let holding = false;
  let release!: () => void;
  const held = new Promise<void>((done) => (release = done));
  let read: unknown, refused: unknown;
  const opening = "Open the supplier notes";
  const question = "Which detail beside this widget needs a reply?";
  const elsewhere = "Try the supplier tab from this other chat";
  const snapshot = () => ({ tool: { name: "browser.snapshot", input: { tab } } });
  app.ai.asked = [];
  app.ai.turns = [
    {
      when: opening,
      steps: [
        () => ({ tool: { name: "browser.open", input: { url, keep: true } } }),
        // The run stays open after its browser call, as a model still thinking does.
        async () => {
          holding = true;
          await held;
          return { text: "The supplier notes are open." };
        },
      ],
    },
    {
      when: question,
      steps: [
        snapshot,
        (out) => {
          read = out[0];
          return { text: "The widget is ready to review." };
        },
      ],
    },
    {
      when: elsewhere,
      steps: [
        snapshot,
        (out) => {
          refused = out[0];
          return { text: "This chat cannot read that tab." };
        },
      ],
    },
  ];
  const replies = async (chat: string) =>
    JSON.stringify(await app.call("messages.list", { conversation_id: chat }, ws));
  const recent = () =>
    app.call("browser.recent_use", { conversation_id: main.id }, ws) as Promise<RecentTabUse[]>;

  const sent: MessageSend[] = [];
  page.on("websocket", (socket) =>
    socket.on("framesent", ({ payload }) => {
      const frame = JSON.parse(String(payload));
      if (frame.op === "messages.send") sent.push(frame.input);
    }),
  );
  const button = (name: string) => page.getByRole("button", { name, exact: true });
  const beside = page.getByRole("dialog", { name: "Browse beside chat" });
  const hint = (where: string) => `Kavi (agent) used this tab ${where}in the last 2 minutes`;

  try {
    await app.call("messages.send", { conversation_id: supplier.id, text: opening + " at " + url }, ws);
    await expect.poll(() => holding, { timeout: 25_000 }).toBe(true);
    const tabs = (await app.call("browser.tabs", {}, ws)) as Tab[];
    expect(tabs).toEqual([expect.objectContaining({ agent_id: kavi.id, state: "agent", live: true })]);
    tab = tabs[0]!.id;

    // The same use reads differently from the chat doing the work and from any other chat.
    await app.open(page, "/chat/" + supplier.id, ws);
    await button("Browse beside chat").click();
    await expect(beside).toContainText(hint("from this chat "));
    await expect(beside).not.toContainText("from another chat");

    await page.goto(app.url + "/chat/" + main.id);
    const box = page.locator("textarea[data-message]").last();
    await box.fill(question);
    await button("Browse beside chat").click();
    await expect(beside).toContainText(hint("from another chat "));
    await expect(beside).not.toContainText(
      /Supplier follow-up|supplier-notes|Unshared tab title|Restricted record/,
    );
    // Age zero is the open run itself, not merely a recent browser call.
    expect(await recent()).toEqual([{ tab, agent_id: kavi.id, age_ms: 0, chat: "other" }]);
    await page.screenshot({ path: info.outputPath("busy-elsewhere.png") });

    await beside.getByRole("button", { name: /127\.0\.0\.1/ }).click();
    await expect(button("Pick element")).toBeEnabled({ timeout: 20_000 });
    await button("Pick element").click();
    const picker = page.getByRole("dialog", { name: "Pick element" });
    await picker.getByRole("button", { name: /Button · Review the widget/ }).click();
    await button("Preview page text").click();
    const include = picker.getByRole("checkbox", { name: "Include this text when I send" });
    await expect(include).not.toBeChecked();
    const nearbyText = picker.getByText(/^Delivery details.*…$/);
    await expect(nearbyText).toBeVisible();
    const nearby = await nearbyText.innerText();
    await include.check();
    await button("Add to draft").click();
    await expect(picker).toHaveCount(0);
    await expect(box).toHaveValue(question);
    expect(sent).toEqual([]);

    await button("Send").click();
    await expect.poll(() => sent.length).toBe(1);
    expect(sent[0]).toMatchObject({
      conversation_id: main.id,
      to: [lead],
      browser_tab: tab,
      page_excerpt: `Element 1 · Button\nReview the widget\n${nearby}`,
    });
    expect(sent[0]?.text).toContain("Use only browser tab " + tab);
    await expect(page.getByText("The widget is ready to review.", { exact: true }).first()).toBeVisible({
      timeout: 20_000,
    });

    // What reached the model before it used any tool: the reviewed excerpt, marked as outside text.
    const first = app.ai.asked.find((x) => x.tools?.length && JSON.stringify(x.input).includes(question));
    const given = JSON.stringify(first?.input);
    expect(given).toContain("browser excerpt");
    expect(given).toContain(nearby);
    expect(given).not.toMatch(
      /Public catalogue notes|Hidden note|Restricted record|Tail past the preview|function_call_output/,
    );
    // The real engine then let this chat read the other agent's tab.
    expect(read).toEqual(expect.stringContaining("Review the widget"));
    expect(read).toEqual(expect.stringContaining("<outside"));

    // The share names one chat. The same agent in another chat is still refused.
    await app.call("messages.send", { conversation_id: unshared.id, text: elsewhere }, ws);
    await expect.poll(() => replies(unshared.id), { timeout: 20_000 }).toContain("cannot read that tab");
    expect(refused).toMatchObject({ error: { code: "denied" } });
    expect(JSON.stringify(refused)).not.toMatch(/Review the widget|Restricted record|supplier-notes/);

    // This chat's own read does not hide that another chat is still at work on the tab.
    await button("Browse beside chat").click();
    await expect(beside).toContainText(hint("from another chat "));
    expect(await recent()).toEqual([{ tab, agent_id: kavi.id, age_ms: 0, chat: "other" }]);

    release();
    await expect.poll(() => replies(supplier.id), { timeout: 20_000 }).toContain("supplier notes are open");
    // A finished run is no longer busy, but its use stays on show while it is recent.
    await expect.poll(async () => (await recent())[0]?.age_ms).toBeGreaterThan(0);
    expect(await recent()).toEqual([expect.objectContaining({ tab, agent_id: kavi.id, chat: "other" })]);
    await expect(beside).toContainText(hint("from another chat "));
  } finally {
    release();
  }
});
