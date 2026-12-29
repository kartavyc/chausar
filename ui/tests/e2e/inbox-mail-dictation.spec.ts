import type { Page } from "@playwright/test";
import type { File, InboxMessage, ThreadView } from "../../src/contracts";
import { expect, test } from "./fixtures";
import { filedEmail, organizationMailbox } from "./mail-organization-fixture";

// Feed the real speech gate generated samples. No device, recording or speech
// service is used. Hold each result until the test has checked the draft.
async function microphone(page: Page, workspace: string, language: "en" | "hi") {
  await page.addInitScript((language) => {
    localStorage.setItem("chausar.prefs", JSON.stringify({ language }));
    navigator.mediaDevices.enumerateDevices = async () => [];
    navigator.mediaDevices.getUserMedia = async () => {
      const track = { stop() {} };
      return { getTracks: () => [track], getAudioTracks: () => [track] } as unknown as MediaStream;
    };
    Object.defineProperty(window, "AudioContext", {
      value: class {
        sampleRate = 16000;
        createMediaStreamSource = () => ({ connect() {} });
        createGain = () => ({ gain: {}, connect() {} });
        createScriptProcessor() {
          const node = { connect() {}, disconnect() {} } as unknown as ScriptProcessorNode;
          Object.assign(window, {
            speak() {
              const samples = new Float32Array(1600).fill(0.16);
              for (let i = 0; i < 5; i++)
                node.onaudioprocess?.({
                  inputBuffer: { getChannelData: () => samples },
                } as unknown as AudioProcessingEvent);
            },
          });
          return node;
        }
        close() {}
      },
    });
  }, language);
  const sends: string[] = [];
  let release: ((text: string) => void) | undefined;
  await page.routeWebSocket("**/rpc", (socket) => {
    const server = socket.connectToServer();
    socket.onMessage((raw) => {
      const req = JSON.parse(String(raw));
      const reply = (ok: unknown) => socket.send(JSON.stringify({ id: req.id, ok }));
      if (req.op === "voice.status")
        return reply({ listen: "this_computer", ready: true, hindi: true, keep: false });
      if (req.op === "voice.hear") {
        expect(req).toMatchObject({
          workspace,
          input: { language, expected_keep: false, expected_listen: "this_computer" },
        });
        expect(Buffer.from(req.input.audio, "base64").subarray(0, 4).toString()).toBe("RIFF");
        release = (text) => reply({ text, listen: "this_computer", seconds: 0.5, ms: 10 });
        return;
      }
      if (["inbox.send", "mail.send", "gmail.send", "outlook.send"].includes(req.op)) {
        sends.push(req.op);
        return;
      }
      server.send(raw);
    });
  });
  const button = (name: string) => page.getByRole("button", { name, exact: true });
  const dictate = async () => {
    const hi = language === "hi";
    const start = button(hi ? "बोलकर लिखें" : "Dictate");
    await expect(start).toBeEnabled();
    await start.press("Enter");
    await expect(button(hi ? "सुनना बंद करें" : "Stop listening")).toBeVisible();
    await page.evaluate(() => (window as unknown as { speak: () => void }).speak());
    await button(hi ? "सुनना बंद करें" : "Stop listening").click();
    await expect.poll(() => !!release).toBe(true);
    return (text: string) => {
      release!(text);
      release = undefined;
    };
  };
  return { button, dictate, sends };
}

test("review an inbound IMAP reply, attach, dictate, suggest and save a separate unsent copy", async ({
  app,
  page,
}) => {
  test.setTimeout(65_000);
  const ws = await app.workspace("Fictional quote desk");
  const desk = await organizationMailbox("desk@example.invalid");
  try {
    const connection = await desk.connect(app, ws);
    const arrival = desk.receive("Friday order");
    const { thread, message } = await filedEmail(app, ws, connection, "Friday order");
    const read = () => app.call("inbox.thread", { id: thread.id }, ws) as Promise<ThreadView>;
    const { route, reply_revision, reply_to } = await read();
    expect(reply_to).toBe("orders@sender.example.invalid");
    const subject = "Re: Updated quote for Friday";
    const original = "Dear Orders team,";
    const draft = (await app.call(
      "inbox.draft",
      {
        key: "original",
        route,
        thread_id: thread.id,
        reply_revision,
        reply_to_message_id: message.id,
        subject,
        text: original,
      },
      ws,
    )) as InboxMessage;
    const path = "Work/Estimate.txt";
    const file = (await app.call("files.write", { path, text: "Private cost details" }, ws)) as File;
    const { button, dictate, sends } = await microphone(page, ws, "en");
    await app.open(page, "/inbox", ws);
    await button(thread.person_name ?? thread.subject!).click();
    await expect(page.getByText("Details for Friday order", { exact: true })).toBeVisible();
    await button("Review draft").click();
    const review = page.getByRole("dialog", { name: "Review draft" });
    for (const value of [desk.address, reply_to!, subject, original])
      await expect(review).toContainText(value);
    await button("Edit a copy").click();
    const reply = page.getByRole("textbox", { name: "Reply", exact: true });
    await expect(reply).toBeFocused();
    await expect(reply).toHaveValue(original);
    await button("Attach a file").click();
    const picker = page.getByRole("dialog", { name: "Attach a file" });
    await expect(picker).toContainText(reply_to!);
    await picker.getByLabel("Search by name or contents").fill("Estimate");
    await picker.getByRole("button", { name: /Estimate.txt/ }).click();
    await expect(picker).toContainText("Private cost details");
    await button("Attach this version").click();
    const check = async (text: string) => {
      await expect(reply).toHaveValue(text);
      await expect(page.getByText(`From ${desk.address} to ${reply_to}`, { exact: true })).toBeVisible();
      await expect(page.getByText(subject, { exact: true })).toBeVisible();
      await expect(button("Remove Estimate.txt from reply")).toBeVisible();
      await expect(page.getByText(/Version 1 .*Work\/Estimate.txt/)).toBeVisible();
      expect(sends).toEqual([]);
    };
    await check(original);
    const finish = await dictate();
    await expect(button("Save as draft")).toBeDisabled();
    await expect(button("Send")).toBeDisabled();
    await check(original);
    const words = "Please review the estimate.";
    finish(words);
    const full = original + " " + words;
    await check(full);
    const suggestion = "Would you like a revised quote?";
    app.ai.asked = [];
    app.ai.turns.push({
      when: "Prepare a short, editable reply",
      steps: [
        () => ({
          text: JSON.stringify({ summary: "Friday order", question: "", reply: suggestion }),
        }),
      ],
    });
    await button("Ask for a draft").click();
    await button("Suggest a reply").click();
    await expect(page.getByText(suggestion, { exact: true })).toBeVisible({ timeout: 15000 });
    const input = JSON.stringify(app.ai.asked);
    expect(input).toContain("Details for Friday order");
    for (const privateText of [original, words, "Private cost details", "Estimate.txt"])
      expect(input).not.toContain(privateText);
    await check(full);
    await button("Replace my draft").click();
    await check(suggestion);
    await button("Undo suggestion").click();
    await check(full);
    const final = full + " Friday is available.";
    await reply.fill(final);
    await check(final);
    expect((await read()).messages.filter((m) => m.direction === "out")).toEqual([draft]);
    await button("Save as draft").click();
    await expect(reply).toHaveValue("");
    await page.reload();
    await button("Review files").click();
    const copy = page.getByRole("dialog", { name: "Review files" });
    for (const value of [desk.address, reply_to!, subject, final, file.name, "Version 1"])
      await expect(copy).toContainText(value);
    const result = await read();
    expect(result).toMatchObject({ route, reply_to, thread: { id: thread.id, connection_id: connection } });
    const drafts = result.messages.filter((m) => m.direction === "out");
    expect(drafts).toHaveLength(2);
    expect(drafts).toContainEqual(draft);
    expect(drafts.find((m) => m.id !== draft.id)).toMatchObject({
      delivery: "draft",
      thread_id: thread.id,
      subject,
      text: final,
      meta: {
        reply_route: route,
        reply_revision,
        mail_reply: { message_id: message.id, parent: arrival.id },
        files: [file.id],
        expect: [{ id: file.id, name: file.name, path, version: file.version, sha256: file.sha256 }],
      },
    });
    expect(sends).toEqual([]);
  } finally {
    await desk.stop();
  }
});

test("Hindi new email drops a late transcript after a recipient change", async ({ app, page }) => {
  const ws = await app.workspace("Fictional letters");
  const desk = await organizationMailbox("desk@example.invalid");
  try {
    const connection = await desk.connect(app, ws);
    const { button, dictate, sends } = await microphone(page, ws, "hi");
    await app.open(page, "/inbox", ws);
    await button("चैनल और सेटिंग").click();
    const dialog = page.getByRole("dialog", { name: "इनबॉक्स की सेटिंग" });
    await dialog.getByRole("button", { name: "नया ईमेल ड्राफ़्ट" }).click();
    const compose = page.getByRole("dialog", { name: "नया ईमेल ड्राफ़्ट" });
    await compose.getByRole("combobox").click();
    await page.getByRole("option", { name: desk.address }).click();
    const to = compose.getByLabel("प्राप्तकर्ता", { exact: true });
    const message = compose.getByLabel("संदेश", { exact: true });
    await to.fill("meera@example.invalid");
    await compose.getByLabel("विषय", { exact: true }).fill("शुक्रवार");
    await message.fill("नमस्ते");
    const late = await dictate();
    const save = button("सहेजें और इनबॉक्स में जाँचें");
    await expect(save).toBeDisabled();
    await to.fill("asha@example.invalid");
    late("मीरा के लिए");
    const finish = await dictate();
    finish("आशा जी।");
    await expect(message).toHaveValue("नमस्ते आशा जी।");
    await save.click();
    await expect(page).toHaveURL(/\/inbox\?t=/);
    const id = new URL(page.url()).searchParams.get("t");
    expect(await app.call("inbox.thread", { id }, ws)).toMatchObject({
      thread: { connection_id: connection },
      reply_to: "asha@example.invalid",
      messages: [{ delivery: "draft", subject: "शुक्रवार", text: "नमस्ते आशा जी।" }],
    });
    expect(sends).toEqual([]);
  } finally {
    await desk.stop();
  }
});
