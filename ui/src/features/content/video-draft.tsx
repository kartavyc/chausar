/** A private, two-window player. The mix is the clock, including for silent videos.
 * Neither this cache nor a queued animation frame can survive a version change. */
import { Pause, Play, RotateCcw, Volume2, VolumeX } from "lucide-react";
import { useEffect, useImperativeHandle, useRef, useState, type Ref } from "react";
import type { ContentProject, DraftSegment } from "@/contracts";
import { asError, useCall, useOp } from "@/engine";
import { t } from "@/i18n";
import { Button, ErrorNote, Field, IconButton, Section, Spinner } from "@/kit";
import { useCan } from "@/shell/role";
import { TOPICS } from "./common";
import { useProof } from "./video-effects";
import { LatestExport } from "./video-setup";
import { type Timeline, secs } from "./video-time";

type Segment = { frames: DraftSegment; buffer: AudioBuffer };
type Position = { window: Segment; started: number; from: number };
type Transport = {
  ctl: AbortController;
  clock: AudioContext;
  gain: GainNode;
  raf: number;
};
type State = "still" | "preparing" | "playing" | "paused" | "ended";
const contains = (w: Segment, at: number) => w.frames.start_ms <= at && at < w.frames.end_ms;

function release(active: Transport | null) {
  if (!active) return;
  active.ctl.abort();
  cancelAnimationFrame(active.raf);
  active.gain.disconnect();
  void active.clock.close();
}

export function DraftPlayer({
  p,
  compact = false,
  captions,
  total,
  at,
  update,
  muted,
  mute,
  children,
  ref,
}: {
  p: ContentProject;
  compact?: boolean;
  captions?: NonNullable<Timeline["captions"]>;
  total: number;
  at: number;
  update: (at: number) => void;
  muted: boolean;
  mute: (muted: boolean) => void;
  children?: React.ReactNode;
  ref: Ref<(at: number) => void>;
}) {
  const can = useCan();
  const call = useCall();
  const [state, set] = useState<State>("still");
  const [showing, show] = useState<Segment>();
  const [error, fail] = useState<unknown>();
  const active = useRef<Transport | null>(null);
  const playing = state === "playing" || state === "preparing";
  function stop() {
    release(active.current);
    active.current = null;
  }
  useEffect(() => {
    const hidden = () => {
      if (document.hidden && active.current) {
        stop();
        set("paused");
      }
    };
    document.addEventListener("visibilitychange", hidden);
    return () => {
      document.removeEventListener("visibilitychange", hidden);
      stop();
    };
  }, [call]);

  function seek(position: number, pause = false) {
    stop();
    set("paused");
    fail(undefined);
    update(position);
    if (showing && (!pause || !contains(showing, position))) show(undefined);
  }
  useImperativeHandle(ref, () => seek);

  async function play() {
    if (active.current) return;
    const start = state === "ended" || at >= total ? 0 : at;
    const ctl = new AbortController();
    const signal = ctl.signal;
    fail(undefined);
    set("preparing");
    function failed(e: unknown) {
      if (signal.aborted) return;
      stop();
      set("paused");
      fail(e);
    }
    try {
      const clock = new AudioContext();
      const gain = clock.createGain();
      const handle = { ctl, clock, gain, raf: 0 };
      active.current = handle;
      gain.connect(clock.destination);
      gain.gain.value = muted ? 0 : 1;
      await clock.resume();
      if (signal.aborted) return;
      const load = async (ms: number): Promise<Segment> => {
        const frames = await call(
          "content.video_preview",
          {
            project_id: p.id,
            version: p.version,
            at_ms: ms,
            ...(captions && { captions }),
          },
          signal,
        );
        signal.throwIfAborted();
        const bytes = Uint8Array.from(atob(frames.wav), (c) => c.charCodeAt(0));
        const buffer = await clock.decodeAudioData(bytes.buffer);
        return { frames, buffer };
      };
      const queue = (clip: Segment, from: number, when: number): Position => {
        const node = clock.createBufferSource();
        node.buffer = clip.buffer;
        node.connect(gain);
        node.start(when, (from - clip.frames.start_ms) / 1000);
        return { window: clip, from, started: when };
      };
      const first = showing && contains(showing, start) ? showing : await load(start);
      if (signal.aborted) return;
      let current = queue(first, start, clock.currentTime);
      let next: Position | undefined;
      let endTime = 0;
      function begin() {
        const segment = current.window.frames;
        show(current.window);
        set("playing");
        endTime = current.started + (segment.end_ms - current.from) / 1000;
        if (segment.end_ms < segment.total_ms) {
          load(segment.end_ms)
            .then((following) => {
              if (signal.aborted) return;
              next = queue(following, segment.end_ms, Math.max(clock.currentTime, endTime));
            })
            .catch(failed);
        }
      }
      let last = -1;
      function tick() {
        if (signal.aborted) return;
        const time = clock.currentTime;
        if (time >= endTime) {
          if (next) {
            current = next;
            next = undefined;
            begin();
          } else if (current.window.frames.end_ms >= current.window.frames.total_ms) {
            stop();
            set("ended");
            update(current.window.frames.total_ms);
            return;
          } else {
            set("preparing");
          }
        }
        const pos = Math.min(
          current.window.frames.end_ms - 1,
          current.from + Math.max(0, Math.round((time - current.started) * 1000)),
        );
        if (Math.abs(pos - last) >= 70 || last < 0) {
          last = pos;
          update(pos);
        }
        handle.raf = requestAnimationFrame(tick);
      }
      begin();
      tick();
    } catch (e) {
      failed(e);
    }
  }

  const tl = p.body as Timeline;
  const frame = showing?.frames;
  const jpeg =
    frame?.frames[
      Math.min(frame.frames.length - 1, Math.max(0, Math.floor(((at - frame.start_ms) * frame.fps) / 1000)))
    ];
  const cue = tl.captions?.cues.find((q) => q.start_ms <= at && at < q.end_ms);
  const tall = tl.height > tl.width;
  const ratio = tl.width / tl.height;
  const proposed = !playing && captions;
  const request = proposed ? { project_id: p.id, version: p.version, at_ms: at, captions: proposed } : null;
  const proof = useProof(request);
  const time = secs(at) + " / " + secs(total);
  const slider = (
    <input
      type="range"
      aria-label={t("Moment")}
      aria-valuetext={secs(at)}
      className="w-full accent-current"
      min={0}
      max={total}
      step={10}
      value={at}
      onChange={(e) => seek(Number(e.target.value))}
    />
  );
  return (
    <Section title={compact && (!captions || proof?.error != null) ? t("Saved video") : t("Draft preview")}>
      <div
        className={
          compact
            ? "grid min-w-0 gap-2"
            : "grid min-w-0 items-center gap-4 sm:grid-cols-[minmax(0,1fr)_minmax(0,1fr)]"
        }
      >
        <div className="flex w-full justify-center rounded-xl border border-line bg-inner p-2">
          <div
            className={compact ? "max-h-[22vh] sm:max-h-none" : undefined}
            style={{
              width: "100%",
              maxWidth: compact
                ? `clamp(${21 * ratio}vh, calc(${79 * ratio}vh - ${340 * ratio}px), ${57 * ratio}vh)`
                : `min(${tall ? 232 : 512}px, ${35 * ratio}vh)`,
              aspectRatio: tl.width + "/" + tl.height,
            }}
          >
            {proposed && proof?.error == null ? (
              proof?.image ? (
                <img
                  className="size-full rounded-md object-contain"
                  alt={t("Draft caption at {time}", { time: secs(at) })}
                  src={proof.image}
                />
              ) : (
                <Spinner label={t("Preparing playback")} />
              )
            ) : captions && playing && !jpeg ? (
              <Spinner label={t("Preparing playback")} />
            ) : jpeg ? (
              <img
                className="size-full rounded-md object-contain"
                alt={t("The video at {at}", { at: secs(at) })}
                src={"data:image/jpeg;base64," + jpeg}
              />
            ) : (
              <Still p={p} at={at} />
            )}
          </div>
        </div>
        <div className={compact ? "flex min-w-0 flex-col gap-2" : "flex min-w-0 flex-col gap-3"}>
          <div className="flex items-center gap-2 flex-wrap">
            {can("content.video_preview") && (
              <>
                <Button
                  kind="primary"
                  icon={playing ? Pause : state === "ended" ? RotateCcw : Play}
                  onClick={() => (playing ? seek(at, true) : void play())}
                >
                  {state === "preparing"
                    ? t("Cancel preview")
                    : playing
                      ? t("Pause preview")
                      : state === "ended"
                        ? t("Replay draft")
                        : t("Play draft")}
                </Button>
                <IconButton
                  label={muted ? t("Unmute preview") : t("Mute preview")}
                  icon={muted ? VolumeX : Volume2}
                  onClick={() => {
                    if (active.current) active.current.gain.gain.value = muted ? 1 : 0;
                    mute(!muted);
                  }}
                />
              </>
            )}
            {state === "preparing" && <Spinner label={t("Preparing playback")} />}
            {compact && <span className="ml-auto nums text-xs text-fg2">{time}</span>}
          </div>
          {compact ? (
            slider
          ) : (
            <Field label={t("Moment")} hint={time}>
              {slider}
            </Field>
          )}
          {compact && !playing && proof?.error != null && <ErrorNote error={asError(proof.error)} />}
          {children}
          {!compact && tl.captions && !tl.captions.burn_in && (
            <p className="text-sm text-fg2">
              {t("Separate captions")} · {cue?.text ?? t("No caption here")}
            </p>
          )}
          {error != null && <ErrorNote error={asError(error)} />}
          {!compact && can("content.video_preview") && (
            <p className="text-xs text-mute">
              {t("Lower resolution with the saved sound mix. No file is added to your library.")}
            </p>
          )}
          {!compact && <LatestExport p={p} pause={() => seek(at)} />}
        </div>
      </div>
    </Section>
  );
}

function Still({ p, at }: { p: ContentProject; at: number }) {
  const [settled, frame] = useState(at);
  useEffect(() => {
    const timer = setTimeout(() => frame(at), 110);
    return () => clearTimeout(timer);
  }, [at]);
  const f = useOp(
    "content.frame",
    { project_id: p.id, version: p.version, at_ms: settled },
    { topics: TOPICS },
  );
  if (f.error) return <ErrorNote error={f.error} />;
  if (!f.data || settled !== at) return <Spinner label={t("Preparing playback")} />;
  return (
    <img
      className="size-full rounded-md object-contain"
      alt={t("The video at {at}", { at: secs(at) })}
      src={`data:image/png;base64,${f.data.png_base64}`}
    />
  );
}
