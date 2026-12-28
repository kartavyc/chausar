/**
 * Offline animated year-in-review video export using built-in browser APIs only
 * (2D Canvas, captureStream and MediaRecorder). Silent, local and Chausar-styled.
 */

export const YEAR_VIDEO_WIDTH = 1200;
export const YEAR_VIDEO_HEIGHT = 660;
export const YEAR_VIDEO_FPS = 30;
export const YEAR_VIDEO_DURATION_MS = 6_000;
export const YEAR_VIDEO_BITRATE = 3_000_000;
export const DEFAULT_YEAR_VIDEO_FONT = '"Geist", "Anek Devanagari", system-ui, sans-serif';

export type YearVideoFormat = { mimeType: string; extension: "mp4" | "webm" };
export type YearVideoMetric = readonly [label: string, value: number];
export type YearVideoSceneCopy = {
  label: string;
  headline: string;
  total: number;
  stats: readonly YearVideoMetric[];
  note: string;
};
export type YearVideoInput = {
  year: number;
  title: string;
  through: string;
  fontFamily: string;
  formatCount: (n: number) => string;
  monthLabels: readonly string[];
  monthly: readonly number[];
  rhythm: YearVideoSceneCopy;
  team: YearVideoSceneCopy;
  work: YearVideoSceneCopy;
  summary: readonly YearVideoMetric[];
};
export type YearVideoResult = { blob: Blob; mimeType: string; extension: "mp4" | "webm" };
export type RecordYearVideoOptions = {
  signal: AbortSignal;
  onProgress?: (progress: number) => void;
  durationMs?: number;
};

type SceneWindow = { start: number; end: number; holdStart?: boolean; holdEnd?: boolean };

const BG = "#10352e";
const RING = "#286757";
const ACCENT = "#87f1ca";
const INK = "#ffffff";
const MUTED = "#cce5dc";
const TRACK = "rgba(255, 255, 255, 0.14)";
const BAR_TRACK = "rgba(255, 255, 255, 0.08)";

const SCENES = {
  rhythm: { start: 0, end: 0.32, holdStart: true },
  team: { start: 0.32, end: 0.55 },
  work: { start: 0.55, end: 0.77 },
  summary: { start: 0.77, end: 1, holdEnd: true },
} as const satisfies Record<string, SceneWindow>;

const VIDEO_FORMATS: readonly YearVideoFormat[] = [
  { mimeType: "video/mp4;codecs=avc1.42E01E", extension: "mp4" },
  { mimeType: "video/mp4;codecs=avc1", extension: "mp4" },
  { mimeType: "video/webm;codecs=vp9", extension: "webm" },
  { mimeType: "video/webm;codecs=vp8", extension: "webm" },
  { mimeType: "video/webm", extension: "webm" },
  { mimeType: "video/mp4", extension: "mp4" },
];

const FADE_IN = 0.05;
const FADE_OUT = 0.04;
const TICK_FALLBACK_MS = 100;
const RECORD_TIMESLICE_MS = 250;
const DOWNLOAD_REVOKE_MS = 60_000;

function canDecodeVideo(mimeType: string): boolean {
  if (typeof document === "undefined" || typeof document.createElement !== "function") return true;
  const probe = document.createElement("video") as Partial<HTMLVideoElement>;
  return typeof probe.canPlayType === "function" ? probe.canPlayType(mimeType) !== "" : true;
}

/** Picks a MIME type this browser can both record locally and play back in the preview. */
export function detectYearVideoFormat(): YearVideoFormat | null {
  if (
    typeof document === "undefined" ||
    typeof HTMLCanvasElement === "undefined" ||
    typeof HTMLCanvasElement.prototype.captureStream !== "function" ||
    typeof MediaRecorder === "undefined" ||
    typeof MediaRecorder.isTypeSupported !== "function" ||
    typeof URL === "undefined" ||
    typeof URL.createObjectURL !== "function" ||
    typeof URL.revokeObjectURL !== "function"
  ) {
    return null;
  }
  for (const format of VIDEO_FORMATS) {
    try {
      if (MediaRecorder.isTypeSupported(format.mimeType) && canDecodeVideo(format.mimeType)) return format;
    } catch {
      // Ignore probe errors in restricted browser environments.
    }
  }
  return null;
}

export function resolveYearVideoFont(): string {
  if (typeof document === "undefined" || typeof getComputedStyle !== "function") {
    return DEFAULT_YEAR_VIDEO_FONT;
  }
  return (
    getComputedStyle(document.documentElement).getPropertyValue("--ui-sans").trim() || DEFAULT_YEAR_VIDEO_FONT
  );
}

export function isAbortError(error: unknown): boolean {
  if (typeof DOMException !== "undefined" && error instanceof DOMException)
    return error.name === "AbortError";
  return error instanceof Error && error.name === "AbortError";
}

function createAbortError(): Error {
  return typeof DOMException !== "undefined"
    ? new DOMException("Video creation cancelled", "AbortError")
    : Object.assign(new Error("Video creation cancelled"), { name: "AbortError" });
}

const clamp = (value: number) => Math.min(1, Math.max(0, value));
const easeOutCubic = (value: number) => 1 - (1 - clamp(value)) ** 3;
const sceneLocal = (scene: SceneWindow, progress: number) =>
  scene.end > scene.start ? clamp((progress - scene.start) / (scene.end - scene.start)) : 1;
const sceneAlpha = (scene: SceneWindow, progress: number) =>
  Math.min(
    scene.holdStart ? 1 : clamp((progress - scene.start) / FADE_IN),
    scene.holdEnd ? 1 : clamp((scene.end - progress) / FADE_OUT),
  );

function fillRoundedRect(
  ctx: CanvasRenderingContext2D,
  x: number,
  y: number,
  w: number,
  h: number,
  r: number,
) {
  if (typeof ctx.roundRect === "function") {
    ctx.beginPath();
    ctx.roundRect(x, y, w, h, r);
    ctx.fill();
  } else {
    ctx.fillRect(x, y, w, h);
  }
}

function drawText(
  ctx: CanvasRenderingContext2D,
  fontFamily: string,
  text: string,
  x: number,
  y: number,
  maxWidth: number,
  size: number,
  color: string,
  weight = 600,
) {
  ctx.fillStyle = color;
  ctx.font = `${weight} ${size}px ${fontFamily}`;
  ctx.fillText(text, x, y, maxWidth);
}

function drawBackdrop(ctx: CanvasRenderingContext2D, progress: number) {
  ctx.fillStyle = BG;
  ctx.fillRect(0, 0, YEAR_VIDEO_WIDTH, YEAR_VIDEO_HEIGHT);
  const drift = Math.sin(progress * Math.PI * 2) * 6;
  ctx.strokeStyle = RING;
  ctx.lineWidth = 2;
  for (let i = 0; i < 8; i++) {
    ctx.beginPath();
    ctx.arc(1110, 40, 66 + i * 27 + drift, 0, Math.PI * 2);
    ctx.stroke();
  }
  const barW = YEAR_VIDEO_WIDTH - 128;
  ctx.fillStyle = TRACK;
  fillRoundedRect(ctx, 64, 634, barW, 4, 2);
  ctx.fillStyle = ACCENT;
  fillRoundedRect(ctx, 64, 634, Math.max(4, barW * clamp(progress)), 4, 2);
}

function drawStatsRow(
  ctx: CanvasRenderingContext2D,
  input: YearVideoInput,
  stats: readonly YearVideoMetric[],
  y: number,
  local: number,
) {
  if (stats.length === 0) return;
  const colW = (YEAR_VIDEO_WIDTH - 128) / stats.length;
  for (let i = 0; i < stats.length; i++) {
    const stat = stats[i];
    if (!stat) continue;
    const [label, value] = stat;
    const reveal = easeOutCubic(clamp((local - 0.24 - i * 0.08) / 0.32));
    const x = 64 + i * colW;
    const rise = (1 - reveal) * 14;
    ctx.save();
    ctx.globalAlpha *= reveal;
    drawText(ctx, input.fontFamily, input.formatCount(value), x, y + rise, colW - 28, 44, INK, 600);
    drawText(ctx, input.fontFamily, label, x, y + 36 + rise, colW - 28, 22, MUTED, 500);
    ctx.restore();
  }
}

function drawBeatScene(
  ctx: CanvasRenderingContext2D,
  input: YearVideoInput,
  beat: YearVideoSceneCopy,
  local: number,
  monthly?: { values: readonly number[]; labels: readonly string[] },
) {
  const countEase = easeOutCubic(clamp(local / 0.52));
  const headingRise = (1 - easeOutCubic(clamp(local / 0.35))) * 16;

  drawText(ctx, input.fontFamily, `Chausar · ${input.year} · ${beat.label}`, 64, 78, 900, 26, ACCENT, 600);
  drawText(ctx, input.fontFamily, input.title, 64, 124, 960, 30, MUTED, 500);
  drawText(
    ctx,
    input.fontFamily,
    input.formatCount(Math.round(beat.total * countEase)),
    64,
    236 + headingRise,
    980,
    92,
    ACCENT,
    600,
  );
  drawText(ctx, input.fontFamily, beat.headline, 64, 286 + headingRise, 980, 34, INK, 500);

  if (monthly && monthly.values.length > 0) {
    const peak = Math.max(1, ...monthly.values);
    const gap = 14;
    const n = monthly.values.length;
    const barW = (YEAR_VIDEO_WIDTH - 128 - gap * (n - 1)) / n;
    const baseBottom = 428;
    const maxH = 104;
    for (let i = 0; i < n; i++) {
      const value = monthly.values[i] ?? 0;
      const x = 64 + i * (barW + gap);
      ctx.fillStyle = BAR_TRACK;
      fillRoundedRect(ctx, x, baseBottom - maxH, barW, maxH, 6);
      if (value > 0) {
        const grow = easeOutCubic(clamp((local - 0.1 - (i / n) * 0.28) / 0.32));
        const h = Math.max(6, (value / peak) * maxH) * grow;
        ctx.fillStyle = ACCENT;
        fillRoundedRect(ctx, x, baseBottom - h, barW, h, 6);
      }
      const label = monthly.labels[i] ?? "";
      if (label) {
        ctx.save();
        ctx.textAlign = "center";
        drawText(ctx, input.fontFamily, label, x + barW / 2, baseBottom + 24, barW + 6, 18, MUTED, 500);
        ctx.restore();
      }
    }
    drawStatsRow(ctx, input, beat.stats, 514, local);
  } else {
    drawStatsRow(ctx, input, beat.stats, 430, local);
  }

  ctx.save();
  ctx.globalAlpha *= easeOutCubic(clamp((local - 0.38) / 0.3));
  drawText(ctx, input.fontFamily, beat.note, 64, 600, YEAR_VIDEO_WIDTH - 128, 22, MUTED, 500);
  ctx.restore();
}

function drawSummaryScene(ctx: CanvasRenderingContext2D, input: YearVideoInput, local: number) {
  const headerRise = (1 - easeOutCubic(clamp(local / 0.35))) * 14;
  drawText(ctx, input.fontFamily, `Chausar · ${input.year}`, 64, 80 + headerRise, 700, 34, ACCENT, 600);
  drawText(ctx, input.fontFamily, input.title, 64, 169 + headerRise, 1050, 64, INK, 600);
  drawText(ctx, input.fontFamily, input.through, 64, 218 + headerRise, 1000, 25, MUTED, 500);

  for (let i = 0; i < input.summary.length; i++) {
    const metric = input.summary[i];
    if (!metric) continue;
    const [label, value] = metric;
    const reveal = easeOutCubic(clamp((local - 0.14 - i * 0.08) / 0.34));
    const rise = (1 - reveal) * 16;
    const x = 64 + (i % 2) * 550;
    const y = 374 + Math.floor(i / 2) * 174;
    ctx.save();
    ctx.globalAlpha *= reveal;
    drawText(ctx, input.fontFamily, input.formatCount(value), x, y + rise, 516, 83, ACCENT, 600);
    drawText(ctx, input.fontFamily, label, x, y + 46 + rise, 516, 30, INK, 600);
    ctx.restore();
  }
}

/** Draws one deterministic frame for the animated year-in-review video at `progress` in `[0, 1]`. */
export function drawYearVideoFrame(ctx: CanvasRenderingContext2D, input: YearVideoInput, progress: number) {
  const p = clamp(progress);
  ctx.save();
  ctx.textAlign = "left";
  ctx.textBaseline = "alphabetic";
  drawBackdrop(ctx, p);

  const scenes: readonly (readonly [SceneWindow, (local: number) => void])[] = [
    [
      SCENES.rhythm,
      (local) =>
        drawBeatScene(ctx, input, input.rhythm, local, { values: input.monthly, labels: input.monthLabels }),
    ],
    [SCENES.team, (local) => drawBeatScene(ctx, input, input.team, local)],
    [SCENES.work, (local) => drawBeatScene(ctx, input, input.work, local)],
    [SCENES.summary, (local) => drawSummaryScene(ctx, input, local)],
  ];
  for (const [window, draw] of scenes) {
    if (p < window.start || (p > window.end && !window.holdEnd)) continue;
    const alpha = sceneAlpha(window, p);
    if (alpha <= 0) continue;
    ctx.save();
    ctx.globalAlpha = alpha;
    draw(sceneLocal(window, p));
    ctx.restore();
  }
  ctx.restore();
}

function stopTracks(stream: MediaStream) {
  for (const track of stream.getTracks()) {
    try {
      track.stop();
    } catch {
      // Best-effort cleanup.
    }
  }
}

async function waitForLocalFonts(signal: AbortSignal): Promise<void> {
  if (typeof document === "undefined" || !document.fonts?.ready) return;
  if (signal.aborted) throw createAbortError();
  let onAbort: (() => void) | null = null;
  try {
    await Promise.race([
      document.fonts.ready.catch(() => undefined),
      new Promise<void>((_, reject) => {
        onAbort = () => reject(createAbortError());
        signal.addEventListener("abort", onAbort, { once: true });
      }),
    ]);
  } finally {
    if (onAbort) signal.removeEventListener("abort", onAbort);
  }
  if (signal.aborted) throw createAbortError();
}

/**
 * Records a silent, local animated recap video using an offscreen canvas and MediaRecorder.
 * Safely aborts on `signal` and always stops stream tracks and clears canvas memory.
 */
export async function recordYearVideo(
  input: YearVideoInput,
  format: YearVideoFormat,
  options: RecordYearVideoOptions,
): Promise<YearVideoResult> {
  const durationMs = Math.max(100, options.durationMs ?? YEAR_VIDEO_DURATION_MS);
  if (options.signal.aborted) throw createAbortError();
  await waitForLocalFonts(options.signal);
  if (options.signal.aborted) throw createAbortError();

  const canvas = document.createElement("canvas");
  canvas.width = YEAR_VIDEO_WIDTH;
  canvas.height = YEAR_VIDEO_HEIGHT;
  const ctx = canvas.getContext("2d");
  if (!ctx) throw new Error("Canvas 2D context is unavailable");

  try {
    drawYearVideoFrame(ctx, input, 0);
  } catch (error) {
    canvas.width = 0;
    canvas.height = 0;
    throw error;
  }

  const stream = canvas.captureStream(YEAR_VIDEO_FPS);
  let recorder: MediaRecorder;
  try {
    recorder = new MediaRecorder(stream, {
      mimeType: format.mimeType,
      videoBitsPerSecond: YEAR_VIDEO_BITRATE,
    });
  } catch (error) {
    stopTracks(stream);
    canvas.width = 0;
    canvas.height = 0;
    throw error;
  }

  return new Promise<YearVideoResult>((resolve, reject) => {
    const chunks: Blob[] = [];
    let failure: unknown = null;
    let settled = false;
    let rafId: number | null = null;
    let timerId: ReturnType<typeof setTimeout> | null = null;

    const clearTick = () => {
      if (rafId !== null && typeof cancelAnimationFrame === "function") cancelAnimationFrame(rafId);
      if (timerId !== null) clearTimeout(timerId);
      rafId = null;
      timerId = null;
    };

    const cleanup = () => {
      clearTick();
      options.signal.removeEventListener("abort", onAbort);
      recorder.ondataavailable = null;
      recorder.onerror = null;
      recorder.onstop = null;
      stopTracks(stream);
      canvas.width = 0;
      canvas.height = 0;
    };

    const finish = () => {
      if (settled) return;
      settled = true;
      const reason = failure ?? (options.signal.aborted ? createAbortError() : null);
      const mimeType = recorder.mimeType || format.mimeType;
      cleanup();
      if (reason) {
        chunks.length = 0;
        reject(reason);
        return;
      }
      const blob = new Blob(chunks, { type: mimeType });
      chunks.length = 0;
      if (blob.size === 0) {
        reject(new Error("Recorded video is empty"));
        return;
      }
      resolve({ blob, mimeType, extension: mimeType.includes("mp4") ? "mp4" : "webm" });
    };

    const stopRecorder = (reason: unknown) => {
      if (reason !== null && failure === null) failure = reason;
      clearTick();
      if (recorder.state !== "inactive") {
        try {
          recorder.stop();
        } catch {
          finish();
        }
      } else {
        finish();
      }
    };

    const onAbort = () => stopRecorder(createAbortError());
    options.signal.addEventListener("abort", onAbort, { once: true });
    recorder.ondataavailable = (event) => {
      if (event.data.size > 0) chunks.push(event.data);
    };
    recorder.onerror = () => stopRecorder(new Error("Video recording failed"));
    recorder.onstop = () => finish();

    const startedAt = performance.now();
    const tick = () => {
      if (settled || failure !== null || recorder.state === "inactive") return;
      if (options.signal.aborted) return stopRecorder(createAbortError());
      const progress = clamp((performance.now() - startedAt) / durationMs);
      try {
        drawYearVideoFrame(ctx, input, progress);
      } catch (error) {
        return stopRecorder(error);
      }
      options.onProgress?.(progress);
      if (progress >= 1) {
        const track = stream.getVideoTracks()[0] as
          (MediaStreamTrack & { requestFrame?: () => void }) | undefined;
        try {
          track?.requestFrame?.();
        } catch {
          // Optional CanvasCaptureMediaStreamTrack method.
        }
        return stopRecorder(null);
      }
      scheduleTick();
    };

    const scheduleTick = () => {
      clearTick();
      if (typeof requestAnimationFrame === "function") {
        rafId = requestAnimationFrame(() => {
          rafId = null;
          if (timerId !== null) {
            clearTimeout(timerId);
            timerId = null;
          }
          tick();
        });
      }
      timerId = setTimeout(() => {
        timerId = null;
        if (rafId !== null && typeof cancelAnimationFrame === "function") {
          cancelAnimationFrame(rafId);
          rafId = null;
        }
        tick();
      }, TICK_FALLBACK_MS);
    };

    try {
      recorder.start(RECORD_TIMESLICE_MS);
    } catch (error) {
      return stopRecorder(error);
    }
    options.onProgress?.(0);
    scheduleTick();
  });
}

/** Triggers an explicit browser file download for a locally exported year-in-review video. */
export function downloadYearVideo(blob: Blob, year: number, extension: "mp4" | "webm") {
  const href = URL.createObjectURL(blob);
  const link = document.createElement("a");
  link.href = href;
  link.download = `chausar-${year}.${extension}`;
  link.click();
  setTimeout(() => URL.revokeObjectURL(href), DOWNLOAD_REVOKE_MS);
}
