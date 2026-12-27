import type { Page } from "@playwright/test";
import type { Agent, Conversation, Message } from "../../src/contracts";
import { expect, test, type Stage } from "./fixtures";

type Sound = {
  frames: (loud: number, quiet: number) => void;
  next: (error?: boolean) => void;
  speaking: string[];
  stops: number;
  open: number;
};

// Clock the real speech gate with generated 100 ms frames. No system mic,
// speech synthesis, transcription service or saved recording is involved.
async function studio(page: Page, app: Stage, hindi = false) {
  const ws = await app.workspace("Guide rehearsal");
  const first = (await app.call("agents.create", { name: "Nila" }, ws)) as Agent;
  const second = (await app.call("agents.create", { name: hindi ? "सरिता" : "Mira" }, ws)) as Agent;
  const room = (await app.call(
    "conversations.create",
    { kind: "group", agent_ids: [first.id, second.id] },
    ws,
  )) as Conversation;
  await page.addInitScript((hi) => {
    if (hi) localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi" }));
    let word: SpeechSynthesisUtterance | undefined;
    let processor: ScriptProcessorNode;
    const sound: Sound = {
      speaking: [],
      stops: 0,
      open: 0,
      next: (error) => {
        const last = word;
        word = undefined;
        if (error) last?.onerror?.({} as SpeechSynthesisErrorEvent);
        else last?.onend?.({} as SpeechSynthesisEvent);
      },
      frames: (loud, quiet) => {
        for (let i = 0; i < loud + quiet; i++) {
          const samples = new Float32Array(1600).fill(i < loud ? 0.16 : 0);
          processor.onaudioprocess?.({
            inputBuffer: { getChannelData: () => samples },
          } as unknown as AudioProcessingEvent);
        }
      },
    };
    Object.assign(window, { sound });
    navigator.mediaDevices.enumerateDevices = async () => [];
    navigator.mediaDevices.getUserMedia = async () => {
      sound.open++;
      const track = { stop: () => sound.open-- };
      return { getTracks: () => [track], getAudioTracks: () => [track] } as unknown as MediaStream;
    };
    Object.defineProperty(window, "AudioContext", {
      value: class {
        sampleRate = 16000;
        createMediaStreamSource = () => ({ connect() {} });
        createGain = () => ({ gain: {}, connect() {} });
        createScriptProcessor = () => {
          processor = { connect() {}, disconnect() {} } as unknown as ScriptProcessorNode;
          return processor;
        };
        close() {}
      },
    });
    Object.defineProperty(window, "SpeechSynthesisUtterance", {
      value: class {
        constructor(public text: string) {}
      },
    });
    Object.defineProperty(window, "speechSynthesis", {
      value: {
        getVoices: () =>
          ["en-IN", "hi-IN"].map((lang) => ({ lang, name: "Test", voiceURI: lang, localService: true })),
        speak: (u: SpeechSynthesisUtterance) => {
          word = u;
          sound.speaking.push(u.text);
          u.onstart?.({} as SpeechSynthesisEvent);
        },
        cancel: () => {
          if (!word) return;
          sound.stops++;
          const old = word;
          word = undefined;
          // Even a stale completion must not move a resumed bookmark.
          setTimeout(() => old.onend?.({} as SpeechSynthesisEvent), 15);
        },
        addEventListener() {},
        removeEventListener() {},
      },
    });
  }, hindi);
  const requests: { text: string; to: string[] }[] = [];
  const heard: { id: string; upto: number }[] = [];
  const operations: string[] = [];
  let pending: { text: string; delay: boolean } | undefined;
  let release: (() => void) | undefined;
  await page.routeWebSocket("**/rpc", (socket) => {
    const server = socket.connectToServer();
    socket.onMessage((raw) => {
      const req = JSON.parse(String(raw));
      const reply = (ok: unknown) => socket.send(JSON.stringify({ id: req.id, ok }));
      if (req.op === "voice.local_status" || req.op === "voice.status")
        return reply({
          ready: true,
          listen: "this_computer",
          hindi: true,
          missing: [],
          keep: false,
          kept: 0,
        });
      if (req.op === "voice.hear_local") {
        const input = pending!;
        pending = undefined;
        const wav = Buffer.from(req.input.audio, "base64");
        expect(wav.subarray(0, 4).toString()).toBe("RIFF");
        expect(wav.readUInt32LE(24)).toBe(16000);
        const done = () => reply({ text: input.text, listen: "this_computer", seconds: 1, ms: 10 });
        if (input.delay) release = done;
        else done();
        return;
      }
      if (req.op === "messages.heard") heard.push(req.input);
      if (req.op === "messages.send") requests.push(req.input);
      if (["messages.heard", "messages.send", "runs.stop", "approvals.answer"].includes(req.op))
        operations.push(req.op);
      server.send(raw);
    });
  });
  const frames = (loud = 5, quiet = 11) =>
    page.evaluate(([on, off]) => (window as unknown as { sound: Sound }).sound.frames(on, off), [
      loud,
      quiet,
    ] as const);
  const speak = async (text: string, delay = false) => {
    pending = { text, delay };
    await frames();
    await expect.poll(() => pending).toBeUndefined();
  };
  const next = (error = false) =>
    page.evaluate((fail) => (window as unknown as { sound: Sound }).sound.next(fail), error);
  const state = () =>
    page.evaluate(() => {
      const { stops, open, speaking } = (window as unknown as { sound: Sound }).sound;
      return { stops, open, speaking };
    });
  const history = () => app.call("messages.list", { conversation_id: room.id }, ws) as Promise<Message[]>;
  await app.open(page, "/chat/" + room.id, ws);
  const box = page.locator("textarea[data-message]").first();
  await box.fill("Private outline");
  await page.getByRole("button", { name: hindi ? "वॉइस मोड" : "Voice mode" }).click();
  const dialog = page.getByRole("dialog", { name: hindi ? "वॉइस मोड" : "Voice mode" });
  const button = (name: string) => dialog.getByRole("button", { name, exact: true });
  await dialog.getByRole("radio", { name: hindi ? "पहले नाम लें" : "Name first" }).click();
  await expect(dialog).toContainText(hindi ? "सारी बातचीत" : "All speech is transcribed");
  await button(hindi ? "बात शुरू करें" : "Start talking").click();
  await expect(dialog.getByRole("status")).toHaveText(hindi ? "नाम सुन रहे हैं" : "Listening for a name");
  return {
    button,
    box,
    dialog,
    requests,
    heard,
    operations,
    history,
    speak,
    next,
    state,
    frames,
    release: () => release!(),
    first,
    second,
    ws,
  };
}

test("local barge-in pauses immediately, ignores side speech and resumes at a whole sentence", async ({
  app,
  page,
}) => {
  const firstLine = "Trail 🏔️ begins.";
  const secondLine = "Hey Mira, walk to the lake.";
  const lastLine = "Return before dark.";
  app.ai.turns.push({
    when: "trail",
    steps: [() => ({ text: [firstLine, secondLine, lastLine].join(" ") })],
  });
  const s = await studio(page, app);
  await s.speak("Hey Mira, describe the trail.");
  await expect.poll(s.state).toMatchObject({ speaking: [firstLine] });
  expect(s.requests).toMatchObject([{ to: [s.second.id] }]);
  const answer = (await s.history()).find((m) => m.sender.kind === "agent");
  expect(answer?.sender).toMatchObject({ agent_id: s.second.id });
  await s.next();
  await expect(s.dialog.locator("mark")).toHaveText(secondLine);
  await s.frames(1, 4);
  expect((await s.state()).stops).toBe(0);
  await s.speak("We left the tent outside.", true);
  expect(await s.state()).toMatchObject({ stops: 1, speaking: [firstLine, secondLine] });
  s.release();
  await expect.poll(s.state).toMatchObject({ speaking: [firstLine, secondLine, secondLine] });
  await expect(s.dialog).not.toContainText("tent outside");
  await s.speak(secondLine);
  await expect(s.dialog).toContainText("Try headphones");
  await s.button("Resume reading").click();
  await expect(s.button("Interrupt")).toBeVisible();
  await s.speak("Pause reading.");
  await expect(s.button("Resume reading")).toBeVisible();
  await s.speak("Resume reading.");
  await expect
    .poll(s.state)
    .toMatchObject({ speaking: [firstLine, secondLine, secondLine, secondLine, secondLine] });
  await s.next();
  await expect(s.dialog.locator("mark")).toHaveText(lastLine);
  await s.button("Interrupt").click();
  await s.button("Resume reading").click();
  await expect.poll(s.state).toMatchObject({
    speaking: [firstLine, secondLine, secondLine, secondLine, secondLine, lastLine, lastLine],
  });
  expect(s.operations).toEqual(["messages.send"]);
  await s.speak("Hey Nila, change the route.");
  await expect.poll(() => s.operations).toEqual(["messages.send", "messages.heard", "messages.send"]);
  expect(s.heard).toEqual([{ id: answer?.id, upto: [firstLine, secondLine].join(" ").length }]);
  expect(s.requests[1]).toMatchObject({ to: [s.first.id], text: "Hey Nila, change the route." });
  await s.button("End").click();
  expect((await s.state()).open).toBe(0);
  await expect(s.box).toHaveValue("Private outline");
});

test("a failed sentence waits for deliberate recovery and a late resume cannot reopen a muted mic", async ({
  app,
  page,
}) => {
  app.ai.turns.push({ when: "forecast", steps: [() => ({ text: "Expect rain. Bring a coat." })] });
  const s = await studio(page, app);
  await s.speak("Hey Mira, read the forecast.");
  await expect.poll(s.state).toMatchObject({ speaking: ["Expect rain."] });
  await s.next();
  await s.next(true);
  await expect(s.dialog).toContainText("Playback stopped");
  await s.speak("Resume reading.", true);
  await s.button("Mute").click();
  s.release();
  await expect(s.button("Resume reading")).toBeVisible();
  expect(await s.state()).toMatchObject({ open: 0, speaking: ["Expect rain.", "Bring a coat."] });
  await s.button("Resume reading").click();
  await expect
    .poll(s.state)
    .toMatchObject({ open: 0, speaking: ["Expect rain.", "Bring a coat.", "Bring a coat."] });
  await s.next();
  await s.button("End").click();
  expect(s.operations).toEqual(["messages.send"]);
  await expect(s.box).toHaveValue("Private outline");
});

test("an agent renamed during transcription cannot silently receive a turn, even on retry", async ({
  app,
  page,
}) => {
  const s = await studio(page, app);
  await s.speak("Hey Mira, check the map.", true);
  await app.call("agents.update", { id: s.second.id, name: "Vera" }, s.ws);
  s.release();
  await expect(s.dialog).toContainText("This agent is unavailable");
  await expect(s.dialog).toContainText("Check Saved drafts");
  expect((await s.state()).open).toBe(0);
  await s.button("Unmute").click();
  await expect(s.dialog.getByRole("status")).toHaveText("Listening for a name");
  await s.speak("Hey Mira, another question.", true);
  await s.button("Mute").click();
  s.release();
  await expect(s.button("Type and listen")).toBeEnabled();
  await s.button("End").click();
  expect(s.operations).toEqual([]);
  await expect(s.box).toHaveValue("Private outline");
  await page.getByRole("button", { name: "Saved drafts (1)" }).click();
  await expect(page.getByRole("dialog")).toContainText("Hey Mira, check the map.");
  await expect(page.getByRole("dialog")).not.toContainText("another question");
});

test("Hindi address, pause, resume and mute work on a narrow screen", async ({ app, page }) => {
  await page.setViewportSize({ width: 375, height: 790 });
  app.ai.turns.push({ when: "नक्शा", steps: [() => ({ text: "यहाँ से चलें। फिर बाएँ मुड़ें।" })] });
  const s = await studio(page, app, true);
  await s.speak("सुनो सरिता।");
  await expect(s.dialog).toContainText("पूरा वाक्य");
  await s.speak("नक्शा दिखाओ।");
  await expect(s.dialog).toContainText("कुछ नहीं भेजा गया। पहले");
  expect(s.operations).toEqual([]);
  await s.speak("सुनो सरिता, नक्शा दिखाओ।");
  await expect.poll(s.state).toMatchObject({ speaking: ["यहाँ से चलें।"] });
  await s.next();
  await s.speak("पढ़ना रोको।");
  await expect(s.button("आगे पढ़ें")).toBeVisible();
  expect(await s.dialog.evaluate((el) => el.scrollWidth <= el.clientWidth)).toBe(true);
  await s.speak("आगे पढ़ो।");
  await expect.poll(s.state).toMatchObject({ speaking: ["यहाँ से चलें।", "फिर बाएँ मुड़ें।", "फिर बाएँ मुड़ें।"] });
  await s.next();
  await s.speak("माइक बंद करो।");
  await expect(s.button("माइक चालू करें")).toBeVisible();
  expect((await s.state()).open).toBe(0);
  expect(s.operations).toEqual(["messages.send"]);
  expect(s.requests[0]?.to).toEqual([s.second.id]);
  await page.keyboard.press("Escape");
  await expect(s.box).toHaveValue("Private outline");
});
