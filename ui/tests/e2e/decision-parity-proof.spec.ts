import { createServer } from "node:http";
import type { Agent, Approval, ChatHandoff, Conversation, Message, Tab } from "../../src/contracts";
import { expect, test } from "./fixtures";
import { closeLocal, listenLocal } from "./loopback";

test("a stale file review in Hindi leaves the owner's separate multi-choice question open after reload", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("नमूना दुकान");
  const call = (name: string, input: object = {}) => app.call(name, input, ws);
  const agent = (await call("agents.lead")) as Agent;
  await call("agents.update", { id: agent.id, autonomy: "suggest" });
  const chat = (await call("conversations.create", {
    title: "दुकान की सूची",
    agent_ids: [agent.id],
  })) as Conversation;
  const thread = { conversation_id: chat.id };
  const path = "stock.txt";
  const original = "चाय के दस डिब्बे";
  const proposed = "चाय के बीस डिब्बे";
  const revised = "चाय के बारह डिब्बे";
  await call("files.write", { path, text: original });
  const when = "सूची की जाँच करें और पैकिंग के बारे में पूछें";
  const question = "किन चीज़ों को अलग पैक करें?";
  const options = ["चाय", "चीनी", "कॉफ़ी"];
  app.ai.turns = [
    {
      when,
      steps: [
        () => ({
          tool: { name: "messages.ask", input: { question, options, multiple: true, person_only: true } },
        }),
        () => ({ tool: { name: "files.write", input: { path, text: proposed } } }),
        () => ({ text: "पैकिंग का जवाब और सूची की मंज़ूरी बाकी हैं।" }),
      ],
    },
  ];
  await call("messages.send", { ...thread, text: when });
  const pending = () => call("approvals.list", { state: "pending" }) as Promise<Approval[]>;
  await expect.poll(pending).toMatchObject([{ tool: "files.write", input: { path, text: proposed } }]);
  const [approval] = await pending();
  const answers = async () =>
    ((await call("messages.list", thread)) as Message[])
      .flatMap((m) => m.parts)
      .flatMap((p) => (p.type === "question" && p.text === question ? [p.answer ?? null] : []));
  await page.addInitScript(() => localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi" })));
  await app.open(page, "/chat/" + chat.id, ws);
  const form = page.getByRole("region", { name: question, exact: true });
  const card = page.getByRole("article", { name: /stock\.txt/ });
  const yes = card.getByRole("button", { name: "हाँ, करें", exact: true });
  await expect(form.getByRole("checkbox")).toHaveCount(3);
  await expect(yes).toBeEnabled();
  await page.reload();
  await expect(form.getByRole("checkbox")).toHaveCount(3);
  await expect(card.getByText(path, { exact: true })).toBeVisible();
  await expect(card).toContainText(original);
  await expect(card).toContainText(proposed);
  await expect(yes).toBeEnabled();
  // Another edit between review and consent invalidates this exact comparison.
  await call("files.write", { path, text: revised });
  await yes.click();
  await expect(card).toContainText(revised);
  await expect(card).toContainText(proposed);
  expect(await pending()).toMatchObject([{ id: approval!.id }]);
  expect(await call("files.read", { path })).toMatchObject({ text: revised });
  expect(await answers()).toEqual([null]);
  await card.getByRole("button", { name: "नहीं", exact: true }).click();
  await expect.poll(() => call("approvals.get", { id: approval!.id })).toMatchObject({ state: "declined" });
  await page.reload();
  await expect(form.getByRole("checkbox")).toHaveCount(3);
  for (const name of options) await form.getByRole("checkbox", { name, exact: true }).check();
  await form.getByRole("checkbox", { name: "चीनी" }).uncheck();
  await form.getByRole("textbox", { name: "आपका जवाब" }).fill("छोटे पैकेट में");
  expect(await answers()).toEqual([null]);
  await form.getByRole("button", { name: "जवाब दें", exact: true }).click();
  const answer = "चाय, कॉफ़ी, छोटे पैकेट में";
  await expect.poll(answers).toEqual([answer]);
  await page.reload();
  await expect(form).toContainText(answer);
  await expect(form.getByRole("checkbox")).toHaveCount(0);
  await expect(yes).toHaveCount(0);
  expect(await call("files.read", { path })).toMatchObject({ text: revised });
  expect(await call("permissions.list")).toEqual([]);
});

test("an agent-requested private tab stays with the owner across closing and reopening chat until explicit hand-back", async ({
  app,
  page,
}) => {
  const clicks: string[] = [];
  const site = createServer((req, res) => {
    if (req.method === "POST" && req.url === "/checked") clicks.push(req.url);
    res.setHeader("content-type", "text/html; charset=utf-8");
    res.end(`<!doctype html><title>Sample collection desk</title>
      <button style="position:fixed;inset:0" onclick="fetch('/checked',{method:'POST'})">Check sample</button>`);
  });
  const port = await listenLocal(site, 0);
  try {
    await page.setViewportSize({ width: 1440, height: 900 });
    const ws = await app.workspace("Collection desk");
    const call = (name: string, input: object) => app.call(name, input, ws);
    const chat = (await call("conversations.create", { title: "Review collection" })) as Conversation;
    const thread = { conversation_id: chat.id };
    const { id: tab } = (await call("browser.open", { url: `http://127.0.0.1:${port}/sample` })) as Tab;
    const when = "Ask me to check the collection page";
    app.ai.turns = [
      {
        when,
        steps: [
          () => ({
            tool: { name: "browser.ask_person", input: { tab, reason: "Check the collection page" } },
          }),
          () => ({ text: "Please check the page." }),
        ],
      },
    ];
    await call("messages.send", { ...thread, text: when });
    const handoffs = () => call("browser.chat_handoffs", thread) as Promise<ChatHandoff[]>;
    await expect.poll(handoffs).toMatchObject([{ tab, state: "asked", live: true }]);
    const request = (await handoffs())[0]!.request;
    await app.open(page, "/chat/" + chat.id, ws);
    const card = page.getByRole("region", { name: "Browser handoff", exact: true });
    const live = page.getByRole("img", { name: "Live view of Private entry", exact: true });
    await card.getByRole("button", { name: "Take over and open tab" }).click();
    await expect(live).toBeVisible({ timeout: 20000 });
    await page.getByRole("button", { name: "Close panel", exact: true }).click();
    await expect(live).toHaveCount(0);
    await page.reload();
    await expect(card.getByRole("status")).toContainText("You have control");
    expect(await handoffs()).toMatchObject([{ tab, request, state: "person", live: true }]);
    await card.getByRole("button", { name: "Open tab", exact: true }).click();
    await expect(live).toBeVisible({ timeout: 20000 });
    expect(new URL(page.url()).searchParams.get("panel")).toBe("browser-tab:" + tab);
    await expect.poll(() => live.evaluate((el) => (el as HTMLImageElement).naturalWidth)).toBeGreaterThan(0);
    expect(clicks).toEqual([]);
    await live.click();
    await expect.poll(() => clicks).toEqual(["/checked"]);
    await page.getByRole("button", { name: "Close panel", exact: true }).click();
    await expect(live).toHaveCount(0);
    await expect(call("browser.snapshot", { tab })).rejects.toThrow(/owner has this tab/i);
    expect(await handoffs()).toMatchObject([{ tab, request, state: "person" }]);
    await card.getByRole("button", { name: "Hand back", exact: true }).click();
    await expect.poll(handoffs).toEqual([]);
    await expect
      .poll(() => call("browser.tab", { tab }))
      .toMatchObject({ state: "agent", url: "about:blank" });
    await page.reload();
    await expect(page.getByText(when, { exact: true }).first()).toBeVisible();
    await expect(card).toHaveCount(0);
    expect(clicks).toEqual(["/checked"]);
  } finally {
    await closeLocal(site);
  }
});
