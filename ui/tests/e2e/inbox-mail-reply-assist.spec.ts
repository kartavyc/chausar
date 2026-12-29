import type { Page } from "@playwright/test";
import type { ThreadView } from "../../src/contracts";
import { expect, test, type Stage } from "./fixtures";
import { filedEmail, organizationMailbox } from "./mail-organization-fixture";

function suggest(app: Stage, reply: string, wait?: Promise<void>) {
  app.ai.turns.push({
    when: "Prepare a short, editable reply",
    steps: [
      async () => {
        await wait;
        return { text: JSON.stringify({ summary: "Print order", question: "", reply }) };
      },
    ],
  });
}

// As in voice-hold, feed a generated signal into the app's recorder. Hold the
// transcript at the RPC boundary so edits always happen before it arrives.
async function mailRecorder(page: Page, workspace: string, language: "en" | "hi") {
  await page.addInitScript((language) => {
    localStorage.setItem("chausar.prefs", JSON.stringify({ language }));
    navigator.mediaDevices.enumerateDevices = async () => [];
    navigator.mediaDevices.getUserMedia = async () => {
      const context = new AudioContext();
      const input = context.createMediaStreamDestination();
      const source = context.createOscillator();
      source.connect(input);
      source.start();
      source.stop(context.currentTime + 1);
      return input.stream;
    };
  }, language);
  const sends: string[] = [];
  const transcript = Promise.withResolvers<(text: string) => void>();
  await page.routeWebSocket("**/rpc", (socket) => {
    const server = socket.connectToServer();
    socket.onMessage((raw) => {
      const req = JSON.parse(String(raw));
      const respond = (ok: unknown) => socket.send(JSON.stringify({ id: req.id, ok }));
      if (req.op === "voice.status")
        return respond({ listen: "this_computer", ready: true, hindi: true, keep: false });
      if (req.op === "voice.hear") {
        expect(req).toMatchObject({
          workspace,
          input: { language, expected_keep: false, expected_listen: "this_computer" },
        });
        expect(Buffer.from(req.input.audio, "base64").subarray(0, 4).toString()).toBe("RIFF");
        transcript.resolve((text) => respond({ text, listen: "this_computer", seconds: 1, ms: 10 }));
        return;
      }
      if (["inbox.send", "mail.send", "gmail.send", "outlook.send"].includes(req.op)) {
        sends.push(req.op);
        return;
      }
      server.send(raw);
    });
  });
  return { transcript: transcript.promise, sends };
}

for (const language of ["en", "hi"] as const) {
  test(`IMAP reply keeps owner edits during dictation and a late suggestion (${language})`, async ({
    app,
    page,
  }) => {
    const hi = language === "hi";
    const ws = await app.workspace("Print desk");
    const desk = await organizationMailbox("print@example.invalid");
    const pending = Promise.withResolvers<void>();
    try {
      const connection = await desk.connect(app, ws);
      desk.receive("Print order");
      const { thread } = await filedEmail(app, ws, connection, "Print order");
      const read = () => app.call("inbox.thread", { id: thread.id }, ws) as Promise<ThreadView>;
      const { route, reply_revision, reply_to } = await read();
      expect(reply_to).toBe("orders@sender.example.invalid");
      const { transcript, sends } = await mailRecorder(page, ws, language);
      await app.open(page, "/inbox?t=" + thread.id, ws);
      const button = (name: string) => page.getByRole("button", { name, exact: true });
      const reply = page.getByRole("textbox", { name: hi ? "जवाब दें" : "Reply", exact: true });
      const ask = button(hi ? "मसौदा माँगें" : "Ask for a draft");
      const propose = button(hi ? "जवाब सुझाएँ" : "Suggest a reply");
      const apply = button(hi ? "इसे लेकर संपादित करें" : "Use and edit");
      const save = button(hi ? "मसौदे में रखें" : "Save as draft");
      const send = button(hi ? "भेजें" : "Send");
      const start = hi ? "धन्यवाद।\nकितनी प्रतियाँ चाहिए?" : "Thank you.\nHow many copies do you need?";
      const typed = hi ? "रंगीन या सादी?" : "Colour or plain?";
      const spoken = hi ? "कृपया आकार भी बताएँ।" : "Please include the size.";
      const newer = hi ? "आज ही बता दें।" : "Please confirm today.";
      app.ai.asked = [];
      suggest(app, start);
      await ask.click();
      await propose.click();
      await expect(page.getByText(start, { exact: true })).toBeVisible({ timeout: 15_000 });
      await expect(reply).toHaveValue("");
      await apply.click();
      await expect(reply).toHaveValue(start);

      await button(hi ? "बोलकर लिखें" : "Dictate").press("Enter");
      await expect(page.getByText(hi ? "आपको सुन रहे हैं" : "Hearing you", { exact: true })).toBeVisible();
      await button(hi ? "सुनना बंद करें" : "Stop listening").click();
      const finish = await transcript;
      const edited = start + "\n" + typed;
      await reply.fill(edited);
      for (const action of [send, save, ask]) await expect(action).toBeDisabled();
      finish(spoken);
      const dictated = edited + " " + spoken;
      await expect(reply).toHaveValue(dictated);
      await expect(button(hi ? "पुराना मसौदा वापस लाएँ" : "Undo suggestion")).toHaveCount(0);

      const late = hi ? "क्या सोमवार ठीक रहेगा?" : "Would Monday work?";
      suggest(app, late, pending.promise);
      await ask.click();
      await propose.click();
      await expect.poll(() => app.ai.asked?.length).toBe(2);
      const final = dictated + "\n" + newer;
      await reply.fill(final);
      pending.resolve();
      await expect(page.getByText(late, { exact: true })).toBeVisible({ timeout: 15_000 });
      await expect(page.getByText(hi ? /आपका जवाब बदल गया है/ : /Your reply changed/)).toBeVisible();
      await expect(button(hi ? "मेरा मसौदा बदलें" : "Replace my draft")).toHaveCount(0);
      await expect(apply).toHaveCount(0);
      await button(hi ? "सुझाव हटाएँ" : "Discard suggestion").click();
      await expect(reply).toHaveValue(final);
      const prompts = JSON.stringify(app.ai.asked);
      expect(prompts).toContain("Details for Print order");
      for (const privateText of [typed, spoken, newer]) expect(prompts).not.toContain(privateText);

      await save.click();
      await expect(reply).toHaveValue("");
      await page.reload();
      const review = hi ? "मसौदा देखें" : "Review draft";
      await button(review).click();
      const dialog = page.getByRole("dialog", { name: review });
      for (const value of [desk.address, reply_to!, "Re: Print order", final])
        await expect(dialog).toContainText(value);
      const result = await read();
      expect(result.thread.connection_id).toBe(connection);
      expect(result.messages.filter((m) => m.direction === "out")).toMatchObject([
        {
          thread_id: thread.id,
          delivery: "draft",
          text: final,
          subject: "Re: Print order",
          meta: { reply_route: route, reply_revision },
        },
      ]);
      expect(sends).toEqual([]);
      expect(await app.call("receipts.list", {}, ws)).toEqual([]);
    } finally {
      pending.resolve();
      await desk.stop();
    }
  });
}

test("IMAP rejects the wrong sender and retires the suggestion when the customer follows up", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("Two print desks");
  const desk = await organizationMailbox("print@example.invalid");
  const other = await organizationMailbox("billing@example.invalid");
  try {
    const [connection, alternate] = await Promise.all([desk.connect(app, ws), other.connect(app, ws)]);
    const order = desk.receive("Print order");
    other.receive("Billing question");
    const [{ thread }, billing] = await Promise.all([
      filedEmail(app, ws, connection, "Print order"),
      filedEmail(app, ws, alternate, "Billing question"),
    ]);
    const read = (id = thread.id) => app.call("inbox.thread", { id }, ws) as Promise<ThreadView>;
    const original = await read();
    const { id: agent_id } = (await app.call("agents.lead", {}, ws)) as { id: string };
    const request = { agent_id, reply_revision: original.reply_revision, thread_id: thread.id };
    app.ai.asked = [];
    // Both accounts heard from the same customer. A revision from one cannot
    // authorize reading the other conversation or filing under another sender.
    await expect(app.call("inbox.suggest", { ...request, thread_id: billing.thread.id }, ws)).rejects.toThrow(
      /conversation changed/,
    );
    expect(app.ai.asked).toHaveLength(0);

    const { sends } = await mailRecorder(page, ws, "en");
    await app.open(page, "/inbox?t=" + thread.id, ws);
    const button = (name: string) => page.getByRole("button", { name, exact: true });
    const reply = page.getByRole("textbox", { name: "Reply", exact: true });
    const own = "My private estimate";
    const old = "Should I quote for one copy?";
    await expect(
      page.getByText("From print@example.invalid to orders@sender.example.invalid", { exact: true }),
    ).toBeVisible();
    await reply.fill(own);
    const preview = async (text: string) => {
      suggest(app, text);
      await button("Ask for a draft").click();
      await button("Suggest a reply").click();
      await expect(page.getByText(text, { exact: true })).toBeVisible({ timeout: 15_000 });
      await expect(button("Replace my draft")).toBeEnabled();
      await expect(reply).toHaveValue(own);
    };
    await preview(old);
    await expect(
      app.call(
        "inbox.draft",
        {
          thread_id: thread.id,
          route: original.route,
          reply_revision: original.reply_revision,
          key: "wrong-sender",
          from: { connection_id: alternate },
          text: old,
        },
        ws,
      ),
    ).rejects.toThrow(/account the conversation came in on/);

    desk.receive("We need twelve copies", order.id);
    await expect(
      page
        .getByRole("list", { name: "Messages" })
        .getByText("Details for We need twelve copies", { exact: true }),
    ).toBeVisible({
      timeout: 16_000,
    });
    await expect(page.getByText(/The conversation or agent changed/)).toBeVisible();
    await expect(button("Replace my draft")).toHaveCount(0);
    await expect(page.getByText(old, { exact: true })).toHaveCount(0);
    await expect(app.call("inbox.suggest", request, ws)).rejects.toThrow(/conversation changed/);
    expect(app.ai.asked).toHaveLength(1);
    await button("Discard suggestion").click();
    await expect(reply).toHaveValue(own);
    for (const action of ["Ask for a draft", "Send", "Save as draft"])
      await expect(button(action)).toBeDisabled();

    await button("I reviewed the changes").click();
    const latest = await read();
    expect(latest.reply_revision).not.toBe(original.reply_revision);
    const fresh = "We can prepare an estimate for twelve copies.";
    await preview(fresh);
    expect(JSON.stringify(app.ai.asked.at(-1))).toContain("Details for We need twelve copies");
    for (const excluded of [own, "Billing question"])
      expect(JSON.stringify(app.ai.asked)).not.toContain(excluded);
    await button("Replace my draft").click();
    await expect(reply).toHaveValue(fresh);
    await button("Save as draft").click();
    await expect(reply).toHaveValue("");
    const outgoing = async (id: string) => (await read(id)).messages.filter((m) => m.direction === "out");
    expect(await outgoing(thread.id)).toMatchObject([
      {
        delivery: "draft",
        text: fresh,
        meta: { reply_route: latest.route, reply_revision: latest.reply_revision },
      },
    ]);
    expect(await outgoing(billing.thread.id)).toEqual([]);
    expect(sends).toEqual([]);
    expect(await app.call("receipts.list", {}, ws)).toEqual([]);
  } finally {
    await Promise.all([desk.stop(), other.stop()]);
  }
});
