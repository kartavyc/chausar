/**
 * A paid turn is one non-repeatable call. PCM chunks go through its private
 * mailbox, in order, never through the shared conversation event feed.
 */
import type { LivePlayback, LiveReading } from "@/contracts";
import type { useCall } from "@/engine";
import { t } from "@/i18n";
import { RATE, sentences } from "./voice";

type Call = ReturnType<typeof useCall>;
const pcmRate = 24_000;
const delay = (ms: number) => new Promise<void>((done) => setTimeout(done, ms));
const lost = () => new Error(t("Live audio stopped. Try the local voice."));
const aborted = () => new DOMException("Stopped", "AbortError");

function encode(frames: Float32Array[]) {
  // Ear supplies 16 kHz mono. OpenAI takes 24 kHz signed little-endian PCM.
  let bytes = "";
  for (const x of frames) {
    const n = Math.floor((x.length * pcmRate) / RATE);
    for (let i = 0; i < n; i++) {
      const at = (i * RATE) / pcmRate;
      const a = Math.floor(at);
      const v = x[a] ?? 0;
      const y = v + ((x[a + 1] ?? v) - v) * (at - a);
      const z = Math.round(Math.max(-1, Math.min(1, y)) * 32767);
      bytes += String.fromCharCode(z & 255, (z >> 8) & 255);
    }
  }
  return btoa(bytes);
}

export function liveTurn(
  call: Call,
  signal: AbortSignal,
  receive: (piece: LivePlayback) => void,
  read?: LiveReading,
) {
  const id = crypto.randomUUID();
  const audio: Float32Array[] = [];
  let commit = false;
  const exchange = async () => {
    if (signal.aborted) throw aborted();
    let done = false;
    let error: unknown, reply: LivePlayback | undefined;
    const ctl = new AbortController();
    const operation = call("voice.live", { id, agree_outside: true, read }, ctl.signal).then(
      (answer) => {
        reply = answer;
        done = true;
      },
      (e: unknown) => {
        error = e;
        done = true;
      },
    );
    const stop = () => {
      if (done) return;
      // Drop the local speaker synchronously. Close the remote socket even if
      // the initial call and an immediate Stop crossed in flight.
      void call("voice.live_frames", { id, stop: true }).then(
        (p) => {
          if (!p.stopped) ctl.abort();
        },
        () => ctl.abort(),
      );
    };
    signal.addEventListener("abort", stop, { once: true });
    try {
      while (!done) {
        await Promise.race([operation, delay(85)]);
        if (signal.aborted) throw aborted();
        if (done) break;
        let n = 0;
        let samples = 0;
        while (n < audio.length && samples + audio[n]!.length <= RATE) samples += audio[n++]!.length;
        const finish = commit && n === audio.length;
        const frame = await call("voice.live_frames", {
          id,
          audio: n ? encode(audio.slice(0, n)) : undefined,
          commit: finish,
        });
        if (signal.aborted) throw aborted();
        if (frame.ready) {
          audio.splice(0, n);
          if (finish) commit = false;
          receive(frame);
        }
      }
      if (signal.aborted) throw aborted();
      if (error) throw error;
      if (!reply || reply.stopped) throw lost();
      receive(reply);
      return reply.transcript.trim();
    } finally {
      signal.removeEventListener("abort", stop);
      if (!done && !signal.aborted) stop();
      audio.length = 0;
    }
  };
  return {
    push: (samples: Float32Array) => audio.push(samples),
    finish: () => {
      commit = true;
    },
    result: exchange(),
  };
}

type OnRead = { started: () => void; progress: (end: number) => void };
const normal = (s: string) => s.toLowerCase().replace(/[^\p{L}\p{M}\p{N}]/gu, "");

/** Only play audio with a corresponding transcript of the requested passage.
 * The live model never gets tools. Its transcript never replaces the agent's answer.
 */
export async function readLive(
  call: Call,
  signal: AbortSignal,
  text: string,
  voice: string,
  speed: number,
  on: OnRead,
) {
  const ctx = new AudioContext();
  const close = () => {
    if (ctx.state !== "closed") void ctx.close();
  };
  signal.addEventListener("abort", close, { once: true });
  let started = false;
  try {
    if (ctx.state === "suspended") await Promise.race([ctx.resume(), delay(1500)]);
    if (signal.aborted || ctx.state !== "running") throw lost();
    const chunks: { say: string; end: number }[] = [];
    for (const p of sentences(text)) {
      const last = chunks.at(-1);
      if (last && last.say.length + 1 + p.say.length <= 260) {
        last.say += " " + p.say;
        last.end = p.end;
      } else chunks.push({ ...p });
    }
    for (const p of chunks) {
      if (p.say.length > 1200 || signal.aborted) throw lost();
      let next = 0;
      let queued: string[] = [];
      const words = normal(p.say);
      const play = (piece: LivePlayback) => {
        if (signal.aborted) return;
        if (piece.audio) queued.push(piece.audio);
        const said = normal(piece.transcript);
        if (!said) return;
        if (!words.startsWith(said)) throw lost();
        for (const chunk of queued) {
          const raw = atob(chunk);
          const pcm = ctx.createBuffer(1, raw.length / 2, pcmRate);
          const out = pcm.getChannelData(0);
          for (let i = 0; i < out.length; i++) {
            const x = raw.charCodeAt(i * 2) | (raw.charCodeAt(i * 2 + 1) << 8);
            out[i] = (x >= 32768 ? x - 65536 : x) / 32768;
          }
          const source = ctx.createBufferSource();
          source.buffer = pcm;
          source.playbackRate.value = speed;
          source.connect(ctx.destination);
          next = Math.max(ctx.currentTime, next);
          source.start(next);
          next += pcm.duration / speed;
          if (!started) {
            started = true;
            on.started();
          }
        }
        queued = [];
      };
      const said = await liveTurn(call, signal, play, { text: p.say, voice }).result;
      if (!next || !words || normal(said) !== words) throw lost();
      while (!signal.aborted && ctx.currentTime < next) {
        if (ctx.state !== "running") throw lost();
        await delay(30);
      }
      if (signal.aborted) throw aborted();
      on.progress(p.end);
    }
    return { all: true };
  } finally {
    close();
    signal.removeEventListener("abort", close);
  }
}
