import { Ear, RATE, wav } from "./voice";
import { type Meeting, saveMeeting } from "./meeting-store";

/** Keep only about a second in memory and commit frequently enough to recover after a crash. */
export class MeetingRecorder {
  private ear = new Ear();
  private pending: Float32Array[] = [];
  private samples = 0;
  private writes = Promise.resolve();
  private stopped = false;
  private failed = false;
  private meeting: Meeting;

  constructor(
    meeting: Meeting,
    private events: {
      level: (n: number) => void;
      saved: (m: Meeting) => void;
      done: (m: Meeting, failed: boolean) => void;
    },
  ) {
    this.meeting = { ...meeting, finished: false };
    this.ear.onLevel = events.level;
    this.ear.onEnded = () => this.stop(true);
    this.ear.onFrame = (samples) => {
      if (this.stopped) return;
      this.pending.push(samples);
      this.samples += samples.length;
      if (this.samples >= RATE) this.flush();
    };
  }

  async start() {
    await this.ear.start();
    if (this.stopped) this.ear.stop();
  }

  private flush(finished = false) {
    const pcm = this.samples ? wav(this.pending).slice(44) : undefined;
    this.samples = 0;
    this.pending = [];
    this.writes = this.writes.then(async () => {
      if (this.failed || (!pcm && !this.meeting.bytes)) return;
      const next = {
        ...this.meeting,
        revision: this.meeting.revision + 1,
        bytes: this.meeting.bytes + (pcm?.size ?? 0),
        finished,
      };
      try {
        await saveMeeting(next, pcm);
        this.meeting = next;
        this.events.saved(next);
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
    this.flush(!interrupted);
    void this.writes.then(() => this.events.done(this.meeting, this.failed));
  }
}
