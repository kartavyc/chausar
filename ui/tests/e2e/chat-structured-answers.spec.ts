import type { Page } from "@playwright/test";
import type { Connection, Conversation, Message, Run } from "../../src/contracts";
import { expect, KEYS, test, type Stage } from "./fixtures";

async function desktop(page: Page, app: Stage, language: string) {
  await page.route("**/*", (route) =>
    new URL(route.request().url()).origin === app.url ? route.continue() : route.abort(),
  );
  await page.addInitScript(
    ({ url, token, language }) => {
      if (location.origin !== url) return;
      Object.assign(window, { __CHAUSAR__: { url, token, platform: "desktop" } });
      localStorage.setItem("chausar.prefs", JSON.stringify({ language }));
    },
    { url: app.url, token: app.token, language },
  );
}

for (const language of ["en", "hi"] as const) {
  test(`a form reply, option list and private connection return to the same chat once (${language})`, async ({
    app,
    page,
  }, info) => {
    const hi = language === "hi";
    await desktop(page, app, language);
    const ws = await app.workspace("Paper studio");
    const chat = (await app.call("conversations.create", { title: "Sample poster" }, ws)) as Conversation;
    const path = "/chat/" + chat.id;
    const history = () => app.call("messages.list", { conversation_id: chat.id }, ws) as Promise<Message[]>;
    const prompt = hi ? "पोस्टर के बारे में पूछें" : "Collect the poster details";
    const title = hi ? "पोस्टर" : "Poster";
    const field = hi ? "विषय" : "Subject";
    const subject = hi ? "पतंगें" : "Kites";
    const question = hi ? "कौन सा रंग रखें?" : "Which colour should we use?";
    const choose = hi ? "रंग चुनें।" : "Choose a colour.";
    const connect = hi ? "पोस्टर बनाने के लिए OpenAI जोड़ें।" : "Connect OpenAI to make the poster.";
    const colour = hi ? "नीला" : "Blue";
    const note = hi ? "हल्का" : "Pale";
    const answer = colour + ", " + note;
    const result = hi ? "खाता जुड़ गया। कोई तस्वीर नहीं बनाई गई।" : "Account connected. No image was made.";
    const form = {
      title,
      fields: [
        { id: "subject", label: field, kind: "text", required: true },
        { id: "size", label: hi ? "आकार" : "Size", kind: "choice", options: ["A3", "A4"], required: true },
      ],
    };
    const quote = `> ${title}\n> ${field}: ${subject}\n> ${hi ? "आकार" : "Size"}: A4`;
    app.ai.asked = [];
    app.ai.turns = [
      {
        when: prompt,
        steps: [() => ({ text: "\x60\x60\x60form\n" + JSON.stringify(form) + "\n\x60\x60\x60" })],
      },
      {
        when: subject,
        steps: [
          () => ({
            tool: {
              name: "messages.ask",
              input: {
                question,
                multiple: true,
                person_only: true,
                options: [colour, hi ? "पीला" : "Yellow"],
              },
            },
          }),
          () => ({ text: choose }),
        ],
      },
      {
        when: "The owner answers: " + answer,
        steps: [
          () => ({ tool: { name: "connections.request", input: { connector: "openai" } } }),
          () => ({ text: connect }),
        ],
      },
      { when: "openai is connected now", steps: [() => ({ text: result })] },
    ];

    const calls: string[] = [];
    let release: (() => void) | undefined;
    let localId: string | undefined;
    await page.routeWebSocket("**/rpc", (socket) => {
      const host = socket.connectToServer();
      socket.onMessage((msg) => {
        const { op, input } = JSON.parse(String(msg));
        if (op === "messages.answer") {
          calls.push(op);
          release = () => host.send(msg);
          return;
        }
        if (op === "connections.finish") {
          calls.push(op);
          // Never pass a form to an account other than our throwaway loopback fixture.
          if (!localId || input.connection_id !== localId || input.use_settings_key)
            throw new Error("Unexpected destination");
        }
        host.send(msg);
      });
      host.onMessage((msg) => socket.send(msg));
    });
    await app.open(page, path, ws);
    const composer = page.locator("textarea[data-message]");
    await composer.fill(prompt);
    await composer.press("Enter");
    const subjectInput = page.getByLabel(field, { exact: true });
    await subjectInput.fill(subject);
    await page.getByRole("radio", { name: "A4" }).click();
    const reply = page.getByRole("button", { name: hi ? "ड्राफ़्ट में इसका जवाब दें" : "Reply to this in draft" });
    const original = (await history()).find((m) => m.sender.kind === "agent")!;
    await reply.click();
    await expect(reply).toBeDisabled();
    await subjectInput.press("Control+Enter");
    await expect(composer).toHaveValue(quote + "\n\n");
    await composer.fill("");
    await expect(reply).toBeEnabled();
    await reply.click();
    await composer.press("Enter");

    const list = page.getByRole("region", { name: question, exact: true });
    await expect(list).toBeVisible();
    await expect(page.getByText(choose, { exact: true })).toBeVisible();
    const sent = hi ? "आपने इस चैट में ये जवाब भेज दिए हैं।" : "You sent these answers in this chat.";
    await expect(page.getByText(sent, { exact: true })).toBeVisible();
    await expect(reply).toBeDisabled();
    const replies = async () => (await history()).filter((m) => m.reply_to === original.id);
    expect(await replies()).toMatchObject([
      { sender: { kind: "owner" }, parts: [{ type: "text", text: quote }] },
    ]);

    await list.getByRole("checkbox", { name: colour }).check();
    const own = list.getByRole("textbox");
    const submit = list.getByRole("button", { name: hi ? "जवाब दें" : "Answer", exact: true });
    const invalid = hi ? "पासवर्ड: काल्पनिक" : "password: fictional";
    await own.fill(invalid);
    await expect(list.getByRole("alert")).toContainText(hi ? "पासवर्ड हटाएँ" : "passwords from your answer");
    await expect(submit).toBeDisabled();
    await own.press("Enter");
    expect(calls).toEqual([]);
    await own.fill(note);
    await submit.click();
    await expect(submit).toBeDisabled();
    await expect.poll(() => !!release).toBe(true);
    release!();
    await expect(list).toContainText(answer);
    const log = page.getByRole("log");
    await expect(
      log.getByText(hi ? "Paper studio के लिए OpenAI जोड़ें।" : "Connect OpenAI for Paper studio."),
    ).toBeVisible();
    await expect(log.getByText(hi ? /अपनी OpenAI कुंजी/ : /Make images, speech and transcripts/)).toBeVisible();
    await expect(log.getByText(hi ? /निजी जानकारी केवल/ : /Enter private details only/)).toBeVisible();
    await expect(log.locator("input[type=password]")).toHaveCount(0);
    await expect(log.getByText(connect, { exact: true })).toBeVisible();
    const card = (await history()).find((m) =>
      m.parts.some((p) => p.type === "card" && p.kind === "connection"),
    )!;
    const run = () => app.call("runs.get", { id: card.run_id }, ws) as Promise<Run>;
    await expect.poll(run).toMatchObject({ state: "waiting", waiting: [{ key: "connection:openai" }] });

    // Start an incomplete, keyless account with the only permitted service address.
    const local = (await app.call(
      "connections.start",
      { connector: "openai", config: { base_url: app.ai.url } },
      ws,
    )) as { connection_id: string };
    localId = local.connection_id;
    const account = () => app.call("connections.get", { id: localId }, ws) as Promise<Connection>;
    expect(await account()).toMatchObject({ state: "signing_in", config: { base_url: app.ai.url } });
    const review = log.getByRole("button", { name: hi ? "साइन इन जाँचें" : "Review sign-in" });
    const resume = page.getByRole("button", { name: hi ? "सेटअप जारी रखें" : "Continue setup" });
    const back = page.getByRole("button", { name: hi ? "काम पर लौटें" : "Back to task" });
    const dialog = page.getByRole("dialog", { name: hi ? "OpenAI जोड़ें" : "Connect OpenAI" });
    const key = dialog.locator("input[type=password]");
    await composer.fill(note);
    await review.click();
    await resume.click();
    const dismissed = "discarded-fixture-input";
    await key.fill(dismissed);
    await page.keyboard.press("Escape");
    await back.click();
    await expect(composer).toHaveValue(note);
    expect(calls).toEqual(["messages.answer"]);
    await page.reload();
    await expect(composer).toHaveValue(note);
    await expect(list).toContainText(answer);
    await expect(list.getByRole("textbox")).toHaveCount(0);
    await expect(
      log.getByText(hi ? /आप इस संदेश का जवाब दे चुके हैं/ : /You replied to this message/),
    ).toBeVisible();
    await subjectInput.fill(subject);
    await page.getByRole("radio", { name: "A4" }).click();
    await expect(page.getByText(sent, { exact: true })).toBeVisible();
    await expect(reply).toBeDisabled();
    await review.click();
    await resume.click();
    await expect(key).toHaveValue("");
    await expect(dialog.getByRole("button", { name: /saved in Settings|सेटिंग में रखी/ })).toHaveCount(0);
    expect((await account()).config).toEqual({ base_url: app.ai.url });
    await key.fill(KEYS.noCredit);
    await dialog.getByRole("button", { name: hi ? "जोड़ें" : "Connect", exact: true }).click();
    await expect.poll(account).toMatchObject({ state: "ready" });
    // The engine can be ready while the dialog is still submitting and ignores Escape.
    await expect(dialog.getByRole("button", { name: hi ? "हो गया" : "Done", exact: true })).toBeVisible();
    await page.keyboard.press("Escape");
    await back.click();
    await expect.poll(run).toMatchObject({ state: "done", waiting: [], result });
    await expect(log.getByText(result, { exact: true })).toBeVisible();
    await page.reload();
    await expect(log.getByText(hi ? "खाता सीधे जुड़ा है" : "Direct account connected")).toBeVisible();
    await expect(composer).toHaveValue(note);
    await expect(review).toHaveCount(0);
    await expect(list.getByText(hi ? "आपने जवाब दिया" : "You answered")).toBeVisible();
    await expect(list.getByText(answer, { exact: true })).toBeVisible();
    await expect(log.getByRole("button", { name: hi ? "खाता जाँचें" : "Review account" })).toBeVisible();
    const questionHistory = log.getByText(hi ? "पहले का संदेश" : "Earlier message");
    const connectionHistory = log.getByText(hi ? "खाता जोड़ने का पिछला अनुरोध" : "Earlier connection request");
    const toolCount = hi ? "साधन का 1 बार उपयोग" : "1 tool call";
    await expect(log.getByText(choose, { exact: true })).toBeHidden();
    await expect(log.getByText(connect, { exact: true })).toBeHidden();
    await expect(log.getByText(toolCount, { exact: true })).toBeHidden();
    await expect(log.getByText(hi ? "1 नहीं हुआ" : "1 did not work")).toHaveCount(0);
    expect(calls).toEqual(["messages.answer", "connections.finish"]);
    expect(await replies()).toHaveLength(1);
    const storage = await page.evaluate(() => JSON.stringify([localStorage, sessionStorage]));
    const retained = JSON.stringify([storage, await history(), app.ai.asked, await run()]);
    for (const marker of [dismissed, invalid, KEYS.noCredit]) expect(retained).not.toContain(marker);
    const originalForm = log.getByRole("button", { name: (hi ? "फ़ॉर्म · " : "Form · ") + title, exact: true });
    await expect(originalForm).toBeVisible();
    await expect(questionHistory).toBeVisible();
    await expect(connectionHistory).toBeVisible();
    await page.screenshot({ path: info.outputPath("completed.png"), animations: "disabled" });
    await page.setViewportSize({ width: 360, height: 800 });
    await expect(log.getByText(result, { exact: true })).toBeVisible();
    await expect.poll(() => log.evaluate((el) => el.scrollWidth <= el.clientWidth)).toBe(true);
    await page.screenshot({ path: info.outputPath("completed-narrow.png"), animations: "disabled" });
    await questionHistory.press("Enter");
    await expect(log.getByText(choose, { exact: true })).toBeVisible();
    await questionHistory.press("Space");
    await expect(log.getByText(choose, { exact: true })).toBeHidden();
    await connectionHistory.press("Space");
    await expect(log.getByText(connect, { exact: true })).toBeVisible();
    const activity = log.getByRole("button", {
      name: hi ? /एजेंट ने आपसे खाता जोड़ने को कहा था/ : /The agent asked you to connect an account/,
    });
    await expect(activity).toBeVisible();
    await expect(activity).not.toContainText(toolCount);
    await activity.press("Enter");
    await expect(activity).toContainText(toolCount);
    await expect(
      log.getByText(hi ? "उस समय माँगा गया खाता उपलब्ध नहीं था।" : "The requested account was unavailable."),
    ).toBeVisible();
    await connectionHistory.press("Enter");
    await expect(log.getByText(connect, { exact: true })).toBeHidden();
    await expect(composer).toHaveValue(note);
    await originalForm.press("Enter");
    await expect(subjectInput).toBeInViewport();
    expect(calls).toEqual(["messages.answer", "connections.finish"]);
  });
}

test("a saved-key review sends only its reference and a stopped turn retires the private request", async ({
  app,
  page,
}, info) => {
  await desktop(page, app, "en");
  const ws = await app.workspace("Paper studio");
  const chat = (await app.call("conversations.create", { title: "Saved key review" }, ws)) as Conversation;
  const prompt = "Check what is needed to create an image.";
  app.ai.turns = [
    {
      when: prompt,
      steps: [
        () => ({ tool: { name: "connections.request", input: { connector: "openai" } } }),
        () => ({ text: "I need the image connection to continue." }),
      ],
    },
  ];
  await app.call("messages.send", { conversation_id: chat.id, text: prompt }, ws);
  const history = () => app.call("messages.list", { conversation_id: chat.id }, ws) as Promise<Message[]>;

  // Settings reuse requires a fixed external host. Supply only a fictional
  // offer at the UI boundary and refuse every finish before it leaves the page.
  const choice = "ab".repeat(32);
  const attempts: unknown[] = [];
  await page.routeWebSocket("**/rpc", (socket) => {
    const host = socket.connectToServer();
    let start: string | undefined;
    socket.onMessage((msg) => {
      const { op, input, id } = JSON.parse(String(msg));
      if (op === "connections.start") start = id;
      if (op === "connections.finish") {
        attempts.push(input);
        return socket.send(JSON.stringify({ id, error: { code: "conflict", message: "Stale fixture" } }));
      }
      host.send(msg);
    });
    host.onMessage((msg) => {
      const { id, ok } = JSON.parse(String(msg));
      if (start !== undefined && id === start && ok?.step === "form") {
        start = undefined;
        return socket.send(JSON.stringify({ id, ok: { ...ok, reuse: "fixture", settings_choice: choice } }));
      }
      socket.send(msg);
    });
  });
  await app.open(page, "/chat/" + chat.id, ws);
  const log = page.getByRole("log");
  await expect(log.getByText("Connect OpenAI for Paper studio.")).toBeVisible();
  await expect(log.getByText(/Make images, speech and transcripts/)).toBeVisible();
  await log.getByRole("button", { name: "Connect OpenAI" }).click();
  await page.getByRole("button", { name: "Set up a direct account" }).click();
  const dialog = page.getByRole("dialog", { name: "Connect OpenAI" });
  const useSaved = dialog.getByRole("button", { name: "Use the key saved in Settings" });
  await expect(useSaved).toBeVisible();
  await expect(dialog).toContainText("api.openai.com");
  await expect(dialog).toContainText("separate copy for Paper studio");
  await expect(dialog).not.toContainText(choice);
  await page.screenshot({ path: info.outputPath("private-review.png"), animations: "disabled" });
  expect(attempts).toEqual([]);
  const discarded = "never-copy-this-fixture";
  const input = dialog.locator("input[type=password]");
  await input.fill(discarded);
  await useSaved.click();
  await expect(input).toHaveValue("");
  await expect(dialog.getByRole("alert")).toContainText("The connection changed");
  const accounts = (await app.call("connections.list", {}, ws)) as Connection[];
  expect(accounts).toMatchObject([{ connector: "openai", state: "signing_in" }]);
  expect(attempts).toEqual([
    { connection_id: accounts[0]!.id, use_settings_key: true, settings_choice: choice },
  ]);
  await page.keyboard.press("Escape");
  await page.getByRole("button", { name: "Back to task" }).click();
  await expect(log.getByText("Setup incomplete")).toBeVisible();
  const card = (await history()).find((m) =>
    m.parts.some((p) => p.type === "card" && p.kind === "connection"),
  )!;
  await app.call("runs.stop", { id: card.run_id }, ws);
  const closed = log.getByText("This task is no longer waiting for a connection.");
  await expect(closed).toBeVisible();
  await page.reload();
  await expect(closed).toBeVisible();
  await expect(log.getByText("Earlier connection request")).toBeVisible();
  await expect(log.getByText("I need the image connection to continue.")).toBeHidden();
  await expect(log.getByRole("button", { name: /Connect OpenAI|Review sign-in/ })).toHaveCount(0);
  const retained = JSON.stringify([
    await history(),
    await page.evaluate(() => [JSON.stringify(localStorage), JSON.stringify(sessionStorage)]),
  ]);
  expect(retained).not.toContain(choice);
  expect(retained).not.toContain(discarded);
  expect(attempts).toHaveLength(1);
});
