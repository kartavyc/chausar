import { expect, type Page } from "@playwright/test";
import type { MessageSend } from "../../src/contracts";

type Sound = {
  frames: (loud: number, quiet: number) => void;
  next: (error?: boolean) => void;
  speaking: string[];
  stops: number;
  starts: number;
  open: number;
};

// Clock the real speech gate with generated 100 ms frames. No system mic,
// speech synthesis, transcription service or saved recording is involved.
export async function syntheticSpeech(
  page: Page,
  { hindi = false, onAnswer }: { hindi?: boolean; onAnswer?: (id: string, send: () => void) => void } = {},
) {
  await page.addInitScript((hi) => {
    if (hi) localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi" }));
    let word: SpeechSynthesisUtterance | undefined;
    let processor: ScriptProcessorNode;
    const sound: Sound = {
      speaking: [],
      stops: 0,
      starts: 0,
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
      sound.starts++;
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
  const requests: MessageSend[] = [];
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
      if (req.op === "voice.answer_call" && onAnswer) return onAnswer(req.input.id, () => server.send(raw));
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
      const { starts, stops, open, speaking } = (window as unknown as { sound: Sound }).sound;
      return { starts, stops, open, speaking };
    });
  return { requests, heard, operations, speak, next, state, frames, release: () => release!() };
}
