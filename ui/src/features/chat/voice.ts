/**
 * Speaking and listening.
 *
 * Listening: this screen records (the microphone is asked for only when the person presses the
 * button), and the engine writes it down (`voice.hear`): on this computer with whisper.cpp, or with
 * OpenAI only when the owner chose that. The browser's own recognition is not used, because Chrome,
 * Edge and Safari send the voice to Google, Microsoft or Apple without saying so.
 *
 * Speaking: the system's own voices through the browser, using only voices reported to run on this
 * computer. An answer is read one sentence at a time, so it can stop at once and Chausar knows how
 * much was said aloud.
 */
import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { locale } from "@/i18n";
import { prefs, store, useStore } from "@/kit";

/* Recording ------------------------------------------------------------------------------------ */

export const RATE = 16_000;
/** Longest recording the engine takes, in seconds. */
export const LONGEST = 120;

/** A number for how loud the room is now, 0 to 1, for the level line. */
export type Level = number;

type Capture = {
  stream: MediaStream;
  ctx: AudioContext;
  node: ScriptProcessorNode;
  chunks: Float32Array[];
};

/** Timings, in milliseconds, kept on this screen only, for measuring. Numbers, never words. */
export const timings: { heard: number[]; spoke: number[] } = { heard: [], spoke: [] };
if (typeof window !== "undefined")
  (window as { chausarVoiceTimes?: typeof timings }).chausarVoiceTimes = timings;

/** Whether this screen can record at all. */
export const canRecord =
  typeof navigator !== "undefined" &&
  Boolean(navigator.mediaDevices?.getUserMedia) &&
  typeof window !== "undefined" &&
  "AudioContext" in window;

/**
 * Listens to the microphone and says when someone speaks and when they stop. `utterance` gets each
 * stretch of speech that ended in silence, as 16 kHz mono WAV; `level` the loudness, often.
 */
const activeInputs = new Set<MediaStream>();
let requesting = 0;
export const recording = () => requesting > 0 || activeInputs.size > 0;
// A message player and a microphone must never run together. A paused
// message is discarded as well, before asking the OS for the microphone.
let player: (() => void) | undefined;
export function stopMessagePlayback() {
  player?.();
}
export function ownPlayback(stop: () => void) {
  stopMessagePlayback();
  player = stop;
  return () => {
    if (player === stop) player = undefined;
  };
}
export function audioActive() {
  return activeInputs.size > 0 || (canSpeak && speechSynthesis.speaking);
}

export class Ear {
  private c: Capture | null = null;
  /** Speech in the current stretch, with a little from just before it began. */
  private taking: Float32Array[] = [];
  private before: Float32Array[] = [];
  private floor = 0.004;
  private loud = 0;
  private quiet = 0;
  private inSpeech = false;
  /** While Chausar speaks, only a voice clearly louder than its own counts. */
  playing: () => boolean = () => false;
  private overFloor = 0;
  onLevel: (l: Level) => void = () => {};
  onStart: () => void = () => {};
  onUtterance: (wav: Blob, endedAt: number) => void = () => {};
  /** Realtime turns send just the speech and its short lead-in as it arrives. */
  onSpeech?: (samples: Float32Array) => void;
  /** Meetings retain pauses and soft speech as well, bypassing dictation's speech gate. */
  onFrame?: (samples: Float32Array) => void;
  onEnded?: () => void;
  /** How long a pause ends what was said, in milliseconds. */
  pause = 900;
  /** In hold mode, only an explicit release may submit a turn. */
  onLimit?: () => void;
  /** The local input test must never assemble a recording. */
  meterOnly = false;

  get on() {
    return this.c !== null;
  }

  get inputLabel() {
    return this.c?.stream.getAudioTracks()[0]?.label?.trim();
  }

  async start(deviceId = "") {
    if (this.c) return;
    // Asked here, when the person pressed the button, and nowhere else.
    stopMessagePlayback();
    requesting++;
    let stream: MediaStream;
    try {
      stream = await navigator.mediaDevices.getUserMedia({
        audio: {
          ...(deviceId ? { deviceId: { exact: deviceId } } : {}),
          echoCancellation: true,
          noiseSuppression: true,
          autoGainControl: true,
          channelCount: 1,
        },
      });
    } finally {
      requesting--;
    }
    let audio: AudioContext | undefined;
    try {
      const ctx = (audio = new AudioContext());
      const src = ctx.createMediaStreamSource(stream);
      const node = ctx.createScriptProcessor(2048, 1, 1);
      const sink = ctx.createGain();
      sink.gain.value = 0;
      src.connect(node);
      node.connect(sink);
      sink.connect(ctx.destination);
      this.c = { stream, ctx, node, chunks: [] };
      activeInputs.add(stream);
      for (const track of stream.getAudioTracks()) {
        track.onended = () => {
          if (this.c?.stream === stream) this.onEnded?.();
        };
      }
      node.onaudioprocess = (e) =>
        this.frame(new Float32Array(e.inputBuffer.getChannelData(0)), ctx.sampleRate);
    } catch (error) {
      this.c = null;
      activeInputs.delete(stream);
      for (const track of stream.getTracks()) track.stop();
      if (audio) void audio.close();
      throw error;
    }
  }

  private frame(x: Float32Array, rate: number) {
    let sum = 0;
    for (const v of x) sum += v * v;
    const rms = Math.sqrt(sum / x.length);
    const ms = (x.length / rate) * 1000;
    this.onLevel(Math.min(1, rms * 12));
    // The dictation deadline can stop capture in the level callback.
    if (!this.c || this.meterOnly) return;
    if (this.onFrame) return this.onFrame(this.down(x, rate));
    if (!this.inSpeech) this.floor = this.floor * 0.95 + Math.min(rms, 0.05) * 0.05;
    // While Chausar speaks, what the microphone still hears of it sets the bar; a voice must be well above it.
    const over = this.playing();
    const gate = over ? Math.max(0.03, this.overFloor * 2.5) : Math.max(0.012, this.floor * 3);
    if (over && rms < gate) this.overFloor = this.overFloor * 0.97 + rms * 0.03;
    const speaking = rms > gate;
    if (speaking) {
      this.loud += ms;
      this.quiet = 0;
    } else {
      this.quiet += ms;
      if (!this.inSpeech) this.loud = Math.max(0, this.loud - ms);
    }
    if (!this.inSpeech) {
      this.before.push(this.down(x, rate));
      if (this.before.length > 6) this.before.shift();
      // Two tenths of a second of voice, so a cough or a click does not start anything.
      if (this.loud >= (over ? 300 : 200)) {
        this.inSpeech = true;
        this.taking = [...this.before];
        this.before = [];
        this.onStart();
        for (const part of this.taking) this.onSpeech?.(part);
      }
      return;
    }
    const samples = this.down(x, rate);
    this.taking.push(samples);
    this.onSpeech?.(samples);
    const length = this.taking.reduce((n, c) => n + c.length, 0) / RATE;
    if (length >= LONGEST && this.onLimit) return this.onLimit();
    if (this.quiet >= this.pause || length >= LONGEST)
      this.cut(performance.now() - (length >= LONGEST ? 0 : this.quiet));
  }

  /** End the stretch being heard now, if any, and hand it over. */
  cut(endedAt = performance.now()) {
    if (!this.inSpeech) return;
    this.inSpeech = false;
    this.loud = 0;
    this.quiet = 0;
    const all = this.taking;
    this.taking = [];
    this.onUtterance(wav(all), endedAt);
  }

  /** Drop what is being heard, without handing it over. */
  drop() {
    this.inSpeech = false;
    this.taking = [];
    this.loud = 0;
  }

  get hearing() {
    return this.inSpeech;
  }

  stop() {
    const c = this.c;
    this.c = null;
    this.drop();
    if (!c) return;
    activeInputs.delete(c.stream);
    c.node.onaudioprocess = null;
    c.node.disconnect();
    for (const t of c.stream.getTracks()) t.stop();
    void c.ctx.close();
  }

  private down(x: Float32Array, rate: number): Float32Array {
    if (rate === RATE) return x;
    const ratio = rate / RATE;
    const out = new Float32Array(Math.floor(x.length / ratio));
    for (let i = 0; i < out.length; i++) {
      const at = i * ratio;
      const a = Math.floor(at);
      const b = Math.min(a + 1, x.length - 1);
      out[i] = (x[a] ?? 0) + ((x[b] ?? 0) - (x[a] ?? 0)) * (at - a);
    }
    return out;
  }
}

/** 16-bit mono WAV, the one shape the engine takes. */
export function wav(chunks: Float32Array[]): Blob {
  const n = chunks.reduce((s, c) => s + c.length, 0);
  const b = new DataView(new ArrayBuffer(n * 2));
  let at = 0;
  for (const c of chunks)
    for (const v of c) {
      b.setInt16(at, Math.max(-1, Math.min(1, v)) * 0x7fff, true);
      at += 2;
    }
  return waveFromPCM(new Blob([b.buffer]));
}

/** Wrap existing PCM parts without decoding a whole meeting into memory again. */
export function waveFromPCM(pcm: Blob): Blob {
  const n = pcm.size / 2;
  const b = new DataView(new ArrayBuffer(44));
  const text = (at: number, s: string) => [...s].forEach((ch, i) => b.setUint8(at + i, ch.charCodeAt(0)));
  text(0, "RIFF");
  b.setUint32(4, 36 + n * 2, true);
  text(8, "WAVEfmt ");
  b.setUint32(16, 16, true);
  b.setUint16(20, 1, true);
  b.setUint16(22, 1, true);
  b.setUint32(24, RATE, true);
  b.setUint32(28, RATE * 2, true);
  b.setUint16(32, 2, true);
  b.setUint16(34, 16, true);
  text(36, "data");
  b.setUint32(40, n * 2, true);
  return new Blob([b.buffer, pcm], { type: "audio/wav" });
}

export async function base64(blob: Blob): Promise<string> {
  const bytes = new Uint8Array(await blob.arrayBuffer());
  let s = "";
  for (let i = 0; i < bytes.length; i += 0x8000) s += String.fromCharCode(...bytes.subarray(i, i + 0x8000));
  return btoa(s);
}

/** Dictation may use a different language from the screen. Only the preference is saved. */
export type SpeechLanguage = "app" | "hi" | "en";
export const speechLanguage = store<{ value: SpeechLanguage }>("chausar.dictation.language", {
  value: "app",
});
export const listenIn = (pref: SpeechLanguage = "app") =>
  pref === "en" || pref === "hi" ? pref : prefs.get().language === "hi" ? "hi" : "en";

/** Whether speech in that language can be written down now. */
export const canHear = (s?: { ready: boolean; hindi: boolean }, language?: SpeechLanguage) =>
  Boolean(s?.ready && (s.hindi || listenIn(language) !== "hi"));

/** Why recording could not start, in words for the person. */
export function micProblem(e: unknown): "blocked" | "none" | "other" {
  const name = (e as { name?: string })?.name;
  if (name === "NotAllowedError" || name === "SecurityError") return "blocked";
  if (name === "NotFoundError" || name === "OverconstrainedError") return "none";
  return "other";
}

/* Speaking ------------------------------------------------------------------------------------- */

export const canSpeak = typeof window !== "undefined" && "speechSynthesis" in window;
const speaking = store<{ id: string | null }>(null, { id: null });
export const useSpeaking = () => useStore(speaking, (s) => s.id);

/** The language an answer is in: Hindi when it is written in Devanagari. */
export const languageOf = (text: string) => (/[ऀ-ॿ]/.test(text) ? "hi-IN" : locale().slice(0, 5));

/** Only a voice declared to run on this computer. Null when there is none. */
export function voiceFor(lang: string): SpeechSynthesisVoice | null {
  if (!canSpeak) return null;
  const all = window.speechSynthesis.getVoices();
  const base = lang.slice(0, 2);
  const fits = (v: SpeechSynthesisVoice) => v.lang.replace("_", "-").toLowerCase().startsWith(base);
  const exact = (v: SpeechSynthesisVoice) => v.lang.replace("_", "-").toLowerCase() === lang.toLowerCase();
  return all.find((v) => exact(v) && v.localService) ?? all.find((v) => fits(v) && v.localService) ?? null;
}

/** Voices arrive late in some browsers. */
export function useVoices() {
  const [voices, setVoices] = useState(() => (canSpeak ? window.speechSynthesis.getVoices() : []));
  useEffect(() => {
    if (!canSpeak) return;
    const s = window.speechSynthesis;
    const on = () => setVoices([...s.getVoices()]);
    s.addEventListener("voiceschanged", on);
    on();
    return () => s.removeEventListener("voiceschanged", on);
  }, []);
  return voices;
}

/** Sentences with where each ends in the text, so a cut can be told exactly. */
export function sentences(text: string): { say: string; end: number }[] {
  const out: { say: string; end: number }[] = [];
  const re = /[^.!?।॥\n]+(?:[.!?।॥]+|\n+|$)/g;
  // Code is not read aloud, but where it sits still counts.
  const masked = text.replace(/```[\s\S]*?```/g, (m) => " ".repeat(m.length));
  for (const m of masked.matchAll(re)) {
    const say = plain(m[0]);
    if (say) out.push({ say, end: (m.index ?? 0) + m[0].length });
  }
  return out;
}
/** What a person would say for a line of Markdown. */
const plain = (s: string) =>
  s
    .replace(/\[([^\]]*)\]\([^)]*\)/g, "$1")
    .replace(/https?:\/\/\S+/g, "")
    .replace(/\[\^?\d+\]/g, "")
    .replace(/[*_`#>|~]/g, "")
    .replace(/\s+/g, " ")
    .trim();

type Reading = {
  id: string;
  /** Where the last sentence said in full ends in the text. */
  said: number;
  stopped: boolean;
  finish?: () => void;
};
let now: Reading | null = null;

/**
 * Read text aloud, sentence by sentence. Resolves with how much was said in full, in UTF-16 units of
 * `text`, when it ends or is stopped. `started` is called as the first word is spoken.
 */
export function speak(
  id: string,
  text: string,
  on: {
    started?: () => void;
    progress?: (said: number) => void;
    rate?: number;
    voice?: SpeechSynthesisVoice;
  } = {},
): Promise<{ said: number; all: boolean }> {
  stopSpeaking();
  const lang = languageOf(text);
  const requested = on.voice ?? voiceFor(lang);
  const voice =
    requested?.localService &&
    window.speechSynthesis
      .getVoices()
      .find(
        (v) =>
          v.localService &&
          v.voiceURI === requested.voiceURI &&
          v.name === requested.name &&
          v.lang === requested.lang,
      );
  if (!voice) return Promise.resolve({ said: 0, all: false });
  const parts = sentences(text);
  const me: Reading = { id, said: 0, stopped: false };
  now = me;
  speaking.set({ id });
  return new Promise((done) => {
    let i = 0;
    let first = true;
    const finish = () => {
      if (now === me) {
        now = null;
        speaking.set((s) => (s.id === id ? { id: null } : s));
      }
      done({ said: me.said, all: i >= parts.length });
    };
    me.finish = finish;
    const next = () => {
      const p = parts[i];
      if (me.stopped || !p) return finish();
      const u = new SpeechSynthesisUtterance(p.say);
      u.lang = voice?.lang ?? lang;
      u.voice = voice;
      if (on.rate) u.rate = on.rate;
      u.onstart = () => {
        if (me.stopped || now !== me) return;
        if (first) on.started?.();
        first = false;
      };
      const at = i;
      u.onend = () => {
        if (me.stopped || now !== me || i !== at) return;
        me.said = p.end;
        on.progress?.(p.end);
        i++;
        next();
      };
      u.onerror = () => {
        if (me.stopped || now !== me || i !== at) return;
        me.stopped = true;
        finish();
      };
      try {
        window.speechSynthesis.speak(u);
      } catch {
        me.stopped = true;
        finish();
      }
    };
    next();
  });
}
/** Stop at once. */
export function stopSpeaking() {
  if (now) {
    now.stopped = true;
    // Safari may omit onend after cancellation. Settle the current
    // promise ourselves and ignore any late events from this utterance.
    now.finish?.();
  }
  if (canSpeak) window.speechSynthesis.cancel();
}

/* Hooks ---------------------------------------------------------------------------------------- */

export type Stage = "off" | "listening" | "hearing" | "writing" | "waiting" | "speaking";

/** Keep the latest of something for callbacks that outlive a render. */
export function useLatest<T>(v: T) {
  const r = useRef(v);
  useLayoutEffect(() => {
    r.current = v;
  });
  return r;
}
