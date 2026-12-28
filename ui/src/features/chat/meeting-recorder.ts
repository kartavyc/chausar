import { base64, Ear, RATE, wav, waveFromPCM } from "./voice";
import { type Meeting, recordingSlice, saveMeeting } from "./meeting-store";

const SECOND = RATE * 2;
export const FIRST_TRANSCRIPT_SECONDS = 5;
export const NEXT_TRANSCRIPT_SECONDS = 10;

export function duration(size: number) {
  const s = Math.floor(size / SECOND);
  return [Math.floor(s / 60), s % 60].map((v) => String(v).padStart(2, "0")).join(":");
}

export type LiveTranscriptState = {
  transcribing: boolean;
  paused: boolean;
};

export type MeetingLiveTranscriber = {
  language: "en" | "hi";
  transcribe: (audioBase64: string, signal: AbortSignal) => Promise<string>;
  firstSeconds?: number;
  chunkSeconds?: number;
};

export type MeetingRecorderStore = {
  save: (meeting: Meeting, piece?: Blob) => Promise<void>;
  slice: (meeting: Meeting, start: number, end: number) => Promise<Blob>;
};

/** Keep only about a second in memory and commit frequently enough to recover after a crash. */
export class MeetingRecorder {
  private ear = new Ear();
  private pending: Float32Array[] = [];
  private samples = 0;
  private writes = Promise.resolve();
  private stopped = false;
  private failed = false;
  private meeting: Meeting;
  private draining = false;
  private drainPromise: Promise<void> | null = null;
  private paused = false;
  private suspended = false;
  private activeTranscribe: AbortController | null = null;
  private live?: MeetingLiveTranscriber;
  private store: MeetingRecorderStore;

  constructor(
    meeting: Meeting,
    private events: {
      level: (n: number) => void;
      saved: (m: Meeting) => void;
      done: (m: Meeting, failed: boolean) => void;
      transcription?: (state: LiveTranscriptState) => void;
    },
    options?: {
      live?: MeetingLiveTranscriber;
      store?: MeetingRecorderStore;
    },
  ) {
    this.live = options?.live;
    // Saved with the first audio, so a restart knows the chosen language even if every part was missed.
    this.meeting = { ...meeting, finished: false, ...(this.live && { language: this.live.language }) };
    this.store = options?.store ?? {
      save: (m, piece) => saveMeeting(m, piece),
      slice: recordingSlice,
    };
    this.ear.onLevel = events.level;
    this.ear.onEnded = () => this.stop(true);
    this.ear.onFrame = (samples) => this.push(samples);
  }

  async start() {
    await this.ear.start();
    if (this.stopped) this.ear.stop();
  }

  push(samples: Float32Array) {
    if (this.stopped || this.failed) return;
    this.pending.push(samples);
    this.samples += samples.length;
    if (this.samples >= RATE) this.flush();
  }

  /** Keep committing audio until this same local session can transcribe again. */
  suspendTranscription(suspended: boolean) {
    if (!this.live || this.stopped || this.failed || this.suspended === suspended) return;
    this.suspended = suspended;
    if (suspended) this.activeTranscribe?.abort();
    else this.paused = false;
    this.emitTranscription();
    if (!suspended) this.maybeDrain();
  }

  /** Catch up only untranscribed audio chunks while recording continues. */
  retryTranscription(): Promise<void> {
    if (!this.live || this.stopped || this.failed || this.suspended) return Promise.resolve();
    if (this.draining) return this.drainPromise ?? Promise.resolve();
    this.paused = false;
    this.emitTranscription();
    return this.drain();
  }

  private nextChunkBytes() {
    const first = (this.live?.firstSeconds ?? FIRST_TRANSCRIPT_SECONDS) * SECOND;
    const next = (this.live?.chunkSeconds ?? NEXT_TRANSCRIPT_SECONDS) * SECOND;
    return this.meeting.heard === 0 ? first : next;
  }

  private emitTranscription() {
    this.events.transcription?.({ transcribing: this.draining, paused: this.paused || this.suspended });
  }

  private maybeDrain() {
    if (!this.live || this.stopped || this.failed || this.draining || this.paused || this.suspended) return;
    if (this.meeting.bytes - this.meeting.heard < this.nextChunkBytes()) return;
    void this.drain();
  }

  private drain(): Promise<void> {
    if (!this.live || this.stopped || this.failed || this.draining || this.paused || this.suspended) {
      return Promise.resolve();
    }
    const live = this.live;
    this.draining = true;
    this.emitTranscription();
    const task = (async () => {
      try {
        while (!this.stopped && !this.failed && !this.paused && !this.suspended) {
          const chunk = this.nextChunkBytes();
          const start = this.meeting.heard;
          if (this.meeting.bytes - start < chunk) break;
          const end = start + chunk;
          const pcm = await this.store.slice(this.meeting, start, end);
          if (this.stopped || this.failed || this.suspended) return;
          const raw = new Uint8Array(await pcm.arrayBuffer());
          if (this.stopped || this.failed || this.suspended) return;
          let text = "";
          if (raw.some((byte) => byte !== 0)) {
            const controller = new AbortController();
            this.activeTranscribe = controller;
            try {
              const clip = await base64(waveFromPCM(pcm));
              if (this.stopped || controller.signal.aborted) return;
              text = (await live.transcribe(clip, controller.signal)).trim();
            } catch (error) {
              if (controller.signal.aborted) return;
              throw error;
            } finally {
              if (this.activeTranscribe === controller) this.activeTranscribe = null;
            }
            if (this.stopped || controller.signal.aborted) return;
          }
          const line = text ? "[" + duration(start) + "] " + text : "";
          await this.commitTranscript(start, end, line, live.language);
        }
      } catch {
        if (!this.stopped && !this.failed) {
          this.paused = true;
        }
      } finally {
        this.draining = false;
        this.drainPromise = null;
        if (!this.stopped) this.emitTranscription();
        // A reconnect can finish before an aborted request settles.
        this.maybeDrain();
      }
    })();
    this.drainPromise = task;
    return task;
  }

  private commitTranscript(start: number, end: number, line: string, language: "en" | "hi"): Promise<void> {
    let failed: unknown;
    const nextWrite = this.writes.then(async () => {
      if (this.failed || this.stopped) return;
      if (start !== this.meeting.heard || end <= start || end > this.meeting.bytes) return;
      const next: Meeting = {
        ...this.meeting,
        revision: this.meeting.revision + 1,
        heard: end,
        language,
        notes: [this.meeting.notes, line].filter(Boolean).join("\n"),
      };
      try {
        await this.store.save(next);
        this.meeting = next;
        this.events.saved(next);
      } catch (error) {
        failed = error;
      }
    });
    this.writes = nextWrite;
    return nextWrite.then(() => {
      if (failed !== undefined) throw failed;
    });
  }

  private flush(finished = false) {
    const pcm = this.samples ? wav(this.pending).slice(44) : undefined;
    this.samples = 0;
    this.pending = [];
    this.writes = this.writes.then(async () => {
      if (this.failed || (!pcm && !this.meeting.bytes)) return;
      const next: Meeting = {
        ...this.meeting,
        revision: this.meeting.revision + 1,
        bytes: this.meeting.bytes + (pcm?.size ?? 0),
        finished,
      };
      try {
        await this.store.save(next, pcm);
        this.meeting = next;
        this.events.saved(next);
        if (!finished && !this.stopped) this.maybeDrain();
      } catch {
        this.failed = true;
        this.stop(true);
      }
    });
  }

  stop(interrupted = false) {
    if (this.stopped) return;
    this.stopped = true;
    this.ear.stop();
    this.activeTranscribe?.abort();
    this.activeTranscribe = null;
    this.flush(!interrupted);
    void this.writes.then(() => this.events.done(this.meeting, this.failed));
  }
}
