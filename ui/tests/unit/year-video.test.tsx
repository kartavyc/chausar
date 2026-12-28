import { readFileSync } from "node:fs";
import { join } from "node:path";
import { act, type ComponentProps, type ReactNode } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { WorkspaceYear } from "@/contracts";
import { YearReview } from "@/features/dashboards/year";
import { yearHi } from "@/features/dashboards/year-hi";
import { hi as sharedHi } from "@/i18n/hi";
import {
  DEFAULT_YEAR_VIDEO_FONT,
  detectYearVideoFormat,
  drawYearVideoFrame,
  isAbortError,
  recordYearVideo,
  YEAR_VIDEO_HEIGHT,
  YEAR_VIDEO_WIDTH,
  type YearVideoInput,
} from "@/features/dashboards/year-video";
import { prefs } from "@/kit/prefs";
import { dispatch, Document, Element } from "./fake-dom";

let yearData: WorkspaceYear;
let workspaceName = "Secret Studio";
let root: Root;
let page: Document;

vi.mock("@/engine", () => ({
  useHas: () => true,
  useWorkspace: () => ({ id: "ws-1", name: workspaceName }),
  useOp: () => ({ data: yearData }),
}));

vi.mock("@/kit", () => ({
  Button: ({
    children,
    onClick,
    disabled,
    busy,
    "aria-label": label,
  }: ComponentProps<"button"> & { busy?: boolean; kind?: string; icon?: unknown }) => (
    <button
      onClick={busy ? undefined : onClick}
      disabled={disabled}
      aria-busy={busy || undefined}
      aria-label={label}
    >
      {children}
    </button>
  ),
  Checkbox: ({
    label,
    checked,
    onChange,
  }: {
    label: string;
    checked: boolean;
    onChange: (next: boolean) => void;
  }) => <input type="checkbox" aria-label={label} checked={checked} onChange={() => onChange(!checked)} />,
  Dialog: ({
    title,
    about,
    onOpenChange,
    children,
  }: {
    open: boolean;
    onOpenChange: (open: boolean) => void;
    title: string;
    about?: string;
    children: ReactNode;
  }) => (
    <section role="dialog" aria-label={title} data-about={about}>
      <button aria-label="Close" onClick={() => onOpenChange(false)}>
        Close
      </button>
      {children}
    </section>
  ),
  Load: ({
    query,
    children,
  }: {
    query: { data?: WorkspaceYear };
    children: (y: WorkspaceYear) => ReactNode;
  }) => (query.data ? children(query.data) : null),
  Progress: ({ value, of = 1, label }: { value: number; of?: number; label: string }) => (
    <div role="progressbar" aria-label={label} aria-valuenow={Math.floor((value / of) * 100)} />
  ),
  Select: ({ value, label }: { value: string; label?: string }) => (
    <output aria-label={label}>{value}</output>
  ),
}));

type DrawnText = { text: string; color: string; font: string };

function makeFakeContext(texts: DrawnText[] = []) {
  let fillStyle = "";
  let font = "";
  const ctx = {
    get fillStyle() {
      return fillStyle;
    },
    set fillStyle(v: string) {
      fillStyle = v;
    },
    get font() {
      return font;
    },
    set font(v: string) {
      font = v;
    },
    strokeStyle: "",
    lineWidth: 1,
    globalAlpha: 1,
    textAlign: "left" as CanvasTextAlign,
    textBaseline: "alphabetic" as CanvasTextBaseline,
    save: vi.fn(),
    restore: vi.fn(),
    fillRect: vi.fn(),
    beginPath: vi.fn(),
    arc: vi.fn(),
    stroke: vi.fn(),
    fill: vi.fn(),
    roundRect: vi.fn(),
    fillText: vi.fn((text: string) => {
      texts.push({ text, color: fillStyle, font });
    }),
  };
  return ctx as unknown as CanvasRenderingContext2D;
}

type FakeRecorderController = {
  instances: FakeMediaRecorder[];
  mode: "auto" | "manual" | "error" | "empty";
  supportedTypes: Set<string>;
  stoppedTracks: number;
  createdCanvases: Element[];
  downloads: { href: string; download: string }[];
  createdUrls: string[];
  revokedUrls: string[];
};

class FakeMediaRecorder {
  static supported = new Set<string>(["video/webm;codecs=vp9"]);
  static onCreate: ((instance: FakeMediaRecorder) => void) | null = null;
  static isTypeSupported(mimeType: string) {
    return FakeMediaRecorder.supported.has(mimeType);
  }
  state: RecordingState = "inactive";
  mimeType: string;
  ondataavailable: ((event: { data: Blob }) => void) | null = null;
  onerror: ((event: Event) => void) | null = null;
  onstop: (() => void) | null = null;
  startCalls: number[] = [];
  stopCalls = 0;

  constructor(
    public stream: MediaStream,
    options?: MediaRecorderOptions,
  ) {
    this.mimeType = options?.mimeType ?? "video/webm";
    FakeMediaRecorder.onCreate?.(this);
  }

  start(timeslice?: number) {
    this.state = "recording";
    this.startCalls.push(timeslice ?? 0);
  }

  stop() {
    if (this.state === "inactive") return;
    this.stopCalls += 1;
    this.state = "inactive";
    this.onstop?.();
  }

  emitChunk(bytes: Uint8Array<ArrayBuffer>) {
    this.ondataavailable?.({ data: new Blob([bytes], { type: this.mimeType }) });
  }

  fail() {
    this.onerror?.(new Event("error"));
  }
}

function installBrowserMediaMocks(
  options: {
    supportedTypes?: string[];
    canPlay?: (mimeType: string) => string;
    autoChunk?: boolean;
    emptyOutput?: boolean;
    failOnStart?: boolean;
  } = {},
): FakeRecorderController {
  const controller: FakeRecorderController = {
    instances: [],
    mode: options.autoChunk === false ? "manual" : "auto",
    supportedTypes: new Set(options.supportedTypes ?? ["video/webm;codecs=vp9"]),
    stoppedTracks: 0,
    createdCanvases: [],
    downloads: [],
    createdUrls: [],
    revokedUrls: [],
  };
  FakeMediaRecorder.supported = controller.supportedTypes;
  FakeMediaRecorder.onCreate = (instance) => {
    controller.instances.push(instance);
    const origStart = instance.start.bind(instance);
    const origStop = instance.stop.bind(instance);
    instance.start = (timeslice?: number) => {
      origStart(timeslice);
      if (options.failOnStart) {
        queueMicrotask(() => instance.fail());
      } else if (controller.mode === "auto" && !options.emptyOutput) {
        instance.emitChunk(new Uint8Array([0x1a, 0x45, 0xdf, 0xa3, 0x01, 0x02]));
      }
    };
    instance.stop = () => {
      if (controller.mode === "auto" && !options.emptyOutput && instance.state === "recording") {
        instance.emitChunk(new Uint8Array([0x03, 0x04, 0x05, 0x06]));
      }
      origStop();
    };
  };

  let urlCounter = 0;
  vi.stubGlobal("MediaRecorder", FakeMediaRecorder);
  vi.stubGlobal("HTMLCanvasElement", { prototype: { captureStream: () => ({}) } });
  vi.stubGlobal("URL", {
    createObjectURL: vi.fn(() => {
      const url = `blob:chausar-test-${++urlCounter}`;
      controller.createdUrls.push(url);
      return url;
    }),
    revokeObjectURL: vi.fn((url: string) => {
      controller.revokedUrls.push(url);
    }),
  });

  const baseCreate = page.createElement.bind(page);
  page.createElement = ((tag: string) => {
    const el = baseCreate(tag) as Element & Record<string, unknown>;
    if (tag.toLowerCase() === "canvas") {
      controller.createdCanvases.push(el);
      el.width = 0;
      el.height = 0;
      el.getContext = () => makeFakeContext();
      el.toBlob = (cb: (blob: Blob | null) => void) =>
        cb(new Blob([new Uint8Array([137, 80, 78, 71])], { type: "image/png" }));
      el.captureStream = () => {
        const track = {
          kind: "video",
          stop: () => {
            controller.stoppedTracks += 1;
          },
          requestFrame: vi.fn(),
        };
        return {
          getTracks: () => [track],
          getVideoTracks: () => [track],
        };
      };
    }
    if (tag.toLowerCase() === "video") {
      el.canPlayType = (mimeType: string) =>
        options.canPlay ? options.canPlay(mimeType) : mimeType.includes("webm") ? "probably" : "";
    }
    if (tag.toLowerCase() === "a") {
      el.href = "";
      el.download = "";
      el.click = () => {
        controller.downloads.push({ href: String(el.href), download: String(el.download) });
      };
    }
    return el;
  }) as typeof page.createElement;

  return controller;
}

function sampleInput(overrides: Partial<YearVideoInput> = {}): YearVideoInput {
  return {
    year: 2026,
    title: "Year in review",
    through: "Through 28 Dec 2026",
    fontFamily: DEFAULT_YEAR_VIDEO_FONT,
    formatCount: (n) => String(n),
    monthLabels: ["J", "F", "M", "A", "M", "J", "J", "A", "S", "O", "N", "D"],
    monthly: [2, 4, 6, 8, 10, 12, 14, 16, 18, 20, 22, 24],
    rhythm: {
      label: "Rhythm",
      headline: "Messages from people",
      total: 156,
      stats: [
        ["Days with messages", 42],
        ["Longest streak in days", 9],
        ["Chats used", 11],
      ],
      note: "Busiest day was 15 Dec 2026 with 24 messages.",
    },
    team: {
      label: "AI team",
      headline: "AI replies",
      total: 140,
      stats: [
        ["Agents replying", 3],
        ["Known models", 2],
        ["Replies without a model name", 1],
      ],
      note: "Only saved chat replies count. Imported history is excluded.",
    },
    work: {
      label: "Finished work",
      headline: "Tasks completed",
      total: 19,
      stats: [
        ["Agent runs finished", 34],
        ["Of those, helper runs", 7],
      ],
      note: "Only tasks still marked done count. Several agent runs can contribute to one task.",
    },
    summary: [
      ["Messages from people", 156],
      ["Days with messages", 42],
      ["Tasks completed", 19],
      ["Agent runs finished", 34],
    ],
    ...overrides,
  };
}

beforeEach(() => {
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  page = new Document();
  vi.stubGlobal("document", page);
  vi.stubGlobal("window", Object.assign(new EventTarget(), { HTMLIFrameElement: class {} }));
  page.defaultView = window;
  root = createRoot(page.body as unknown as HTMLElement);
  prefs.set((p) => ({ ...p, language: "en" }));
  workspaceName = "Secret Studio";
  yearData = {
    year: 2026,
    current_year: 2026,
    timezone: "Asia/Kolkata",
    through: "2026-12-28",
    monthly: [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12],
    messages: 78,
    conversations: 6,
    active_days: 12,
    longest_streak: 4,
    peak_day: "2026-12-15",
    peak_messages: 12,
    replies: 64,
    agents: 3,
    models: 2,
    unlabelled_replies: 0,
    tasks_done: 9,
    runs_done: 15,
    helpers_done: 4,
  };
});

afterEach(async () => {
  await act(() => root.unmount());
  FakeMediaRecorder.onCreate = null;
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
});

const buttons = () => page.body.find((e) => e.tagName === "BUTTON");
const button = (label: string) =>
  buttons().find((e) => (e.getAttribute("aria-label") ?? e.textContent).trim() === label);

async function click(label: string) {
  const target = button(label);
  if (!target) throw new Error(`Missing button: ${label}`);
  await act(async () => {
    dispatch(page.body, target, "click");
    await Promise.resolve();
  });
}

async function openShareCard() {
  await act(() => root.render(<YearReview />));
  await click(prefs.get().language === "hi" ? "साल की झलक" : "Year in review");
  await click(prefs.get().language === "hi" ? "कार्ड साझा करें" : "Share card");
}

describe("detectYearVideoFormat", () => {
  it("returns null when MediaRecorder or captureStream is missing", () => {
    vi.stubGlobal("MediaRecorder", undefined);
    expect(detectYearVideoFormat()).toBeNull();

    installBrowserMediaMocks();
    vi.stubGlobal("HTMLCanvasElement", { prototype: {} });
    expect(detectYearVideoFormat()).toBeNull();
  });

  it("skips codecs that MediaRecorder accepts but the video element cannot decode", () => {
    installBrowserMediaMocks({
      supportedTypes: ["video/mp4;codecs=avc1.42E01E", "video/webm;codecs=vp9"],
      canPlay: (mime) => (mime.startsWith("video/webm") ? "probably" : ""),
    });
    expect(detectYearVideoFormat()).toEqual({ mimeType: "video/webm;codecs=vp9", extension: "webm" });
  });

  it("prefers decodable mp4 when both MediaRecorder and video playback support it", () => {
    installBrowserMediaMocks({
      supportedTypes: ["video/mp4;codecs=avc1.42E01E", "video/webm;codecs=vp9"],
      canPlay: () => "probably",
    });
    expect(detectYearVideoFormat()).toEqual({
      mimeType: "video/mp4;codecs=avc1.42E01E",
      extension: "mp4",
    });
  });
});

describe("drawYearVideoFrame", () => {
  it("draws all four scenes with Chausar branding and respects anonymous vs named titles", () => {
    const anonTexts: DrawnText[] = [];
    const anonCtx = makeFakeContext(anonTexts);
    const anon = sampleInput();
    // Frame 0 serves as the preview poster frame and should already show the opening heading.
    drawYearVideoFrame(anonCtx, anon, 0);
    expect(anonTexts.some((entry) => entry.text === "Chausar · 2026 · Rhythm")).toBe(true);
    for (const progress of [0.15, 0.42, 0.66, 0.96]) {
      drawYearVideoFrame(anonCtx, anon, progress);
    }
    const joined = anonTexts.map((entry) => entry.text).join("\n");
    expect(joined).toContain("Chausar · 2026 · Rhythm");
    expect(joined).toContain("Chausar · 2026 · AI team");
    expect(joined).toContain("Chausar · 2026 · Finished work");
    expect(joined).toContain("Messages from people");
    expect(joined).toContain("Tasks completed");
    expect(joined).not.toContain("Secret Studio");

    const namedTexts: DrawnText[] = [];
    drawYearVideoFrame(makeFakeContext(namedTexts), sampleInput({ title: "Secret Studio" }), 0.96);
    expect(namedTexts.some((entry) => entry.text === "Secret Studio")).toBe(true);
  });

  it("draws Hindi labels cleanly and handles empty monthly arrays", () => {
    const texts: DrawnText[] = [];
    const ctx = makeFakeContext(texts);
    drawYearVideoFrame(
      ctx,
      sampleInput({
        title: "साल की झलक",
        through: "28 दिस॰ 2026 तक",
        monthly: [],
        monthLabels: [],
        rhythm: {
          label: "लय",
          headline: "लोगों के संदेश",
          total: 0,
          stats: [["संदेश वाले दिन", 0]],
          note: "इस साल लोगों के कोई संदेश नहीं हैं।",
        },
      }),
      0.15,
    );
    expect(texts.some((entry) => entry.text.includes("लय"))).toBe(true);
    expect(texts.some((entry) => entry.text === "साल की झलक")).toBe(true);
  });
});

describe("recordYearVideo", () => {
  it("records a silent video, reports progress, stops tracks and clears offscreen canvas", async () => {
    const env = installBrowserMediaMocks();
    const seenProgress: number[] = [];
    const controller = new AbortController();

    const result = await recordYearVideo(
      sampleInput(),
      { mimeType: "video/webm;codecs=vp9", extension: "webm" },
      { signal: controller.signal, durationMs: 100, onProgress: (p) => seenProgress.push(p) },
    );

    expect(result.extension).toBe("webm");
    expect(result.blob.size).toBeGreaterThan(0);
    expect(seenProgress[0]).toBe(0);
    expect(seenProgress.at(-1)).toBe(1);
    expect(env.stoppedTracks).toBe(1);
    const canvas = env.createdCanvases.at(-1) as unknown as { width: number; height: number };
    expect(canvas.width).toBe(0);
    expect(canvas.height).toBe(0);
    expect(YEAR_VIDEO_WIDTH).toBe(1200);
    expect(YEAR_VIDEO_HEIGHT).toBe(660);
  });

  it("cancels safely via AbortSignal and cleans up tracks and canvas", async () => {
    const env = installBrowserMediaMocks({ autoChunk: false });
    const controller = new AbortController();

    const pending = recordYearVideo(
      sampleInput(),
      { mimeType: "video/webm;codecs=vp9", extension: "webm" },
      { signal: controller.signal, durationMs: 5_000 },
    );
    await Promise.resolve();
    controller.abort();

    await expect(pending).rejects.toSatisfy((error: unknown) => isAbortError(error));
    expect(env.stoppedTracks).toBe(1);
    const canvas = env.createdCanvases.at(-1) as unknown as { width: number; height: number };
    expect(canvas.width).toBe(0);
    expect(canvas.height).toBe(0);
  });

  it("rejects empty recordings cleanly and still cleans up resources", async () => {
    const env = installBrowserMediaMocks({ emptyOutput: true });
    const controller = new AbortController();

    await expect(
      recordYearVideo(
        sampleInput(),
        { mimeType: "video/webm;codecs=vp9", extension: "webm" },
        { signal: controller.signal, durationMs: 100 },
      ),
    ).rejects.toThrow(/empty/i);
    expect(env.stoppedTracks).toBe(1);
  });
});

describe("YearReview video export UI", () => {
  it("shows accessible static fallback when browser video export is unsupported", async () => {
    installBrowserMediaMocks();
    vi.stubGlobal("MediaRecorder", undefined);
    await openShareCard();

    expect(button("Make video")).toBeUndefined();
    expect(button("Download PNG")).toBeDefined();
    expect(page.body.textContent).toContain("Animated video export is not available in this browser.");
    expect(page.body.find((e) => e.tagName === "CANVAS")).toHaveLength(1);
  });

  it("revokes preview URL when removing preview or switching away from the share card", async () => {
    const env = installBrowserMediaMocks({ autoChunk: false });
    await openShareCard();

    env.mode = "auto";
    await click("Make video");
    await act(async () => {
      const rec = env.instances.at(-1)!;
      rec.emitChunk(new Uint8Array([0x1a, 0x45, 0xdf, 0xa3, 0x22]));
      rec.stop();
      await Promise.resolve();
    });
    const firstUrl = env.createdUrls.at(-1)!;
    await click("Remove preview");
    expect(env.revokedUrls).toContain(firstUrl);
    expect(page.body.find((e) => e.tagName === "VIDEO")).toHaveLength(0);

    // Switching tabs mid-recording aborts and stops stream tracks cleanly.
    env.mode = "manual";
    await click("Make video");
    const tracksBefore = env.stoppedTracks;
    await click("Rhythm");
    expect(env.stoppedTracks).toBe(tracksBefore + 1);
  });

  it("translates every year review UI string into Hindi with matching placeholders", () => {
    const allHi: Record<string, string> = { ...sharedHi, ...yearHi };
    const holes = (s: string) => [...s.matchAll(/\{\w+\}/g)].map((m) => m[0]).toSorted();
    const dir = join(import.meta.dirname, "../../src/features/dashboards");
    for (const file of ["year.tsx", "year-share.tsx", "year-video.ts"]) {
      const source = readFileSync(join(dir, file), "utf8");
      const strings = [...source.matchAll(/\bt\(\s*"((?:[^"\\]|\\.)*)"/g)].map((m) => m[1]!);
      for (const s of strings) {
        expect(allHi[s], `Missing Hindi for "${s}" in ${file}`).toBeTruthy();
        expect(holes(allHi[s]!)).toEqual(holes(s));
      }
    }
  });

  it("creates a private preview before explicit download, revokes on privacy toggle, and supports cancellation", async () => {
    const env = installBrowserMediaMocks({ autoChunk: false });
    await openShareCard();

    // 1. Start and cancel cleanly.
    await click("Make video");
    expect(page.body.find((e) => e.getAttribute("role") === "progressbar")).toHaveLength(1);
    await click("Cancel");
    expect(page.body.textContent).toContain("Video creation cancelled.");
    expect(page.body.find((e) => e.tagName === "VIDEO")).toHaveLength(0);
    expect(env.downloads).toHaveLength(0);
    expect(env.stoppedTracks).toBe(1);

    // 2. Complete recording -> private preview appears, NO automatic download.
    env.mode = "auto";
    await click("Make video");
    await act(async () => {
      const rec = env.instances.at(-1)!;
      rec.emitChunk(new Uint8Array([0x1a, 0x45, 0xdf, 0xa3, 0x11, 0x22]));
      rec.stop();
      await Promise.resolve();
    });

    const videoEl = page.body.find((e) => e.tagName === "VIDEO")[0];
    expect(videoEl).toBeDefined();
    expect(videoEl?.getAttribute("src")).toBe("blob:chausar-test-1");
    expect(videoEl?.getAttribute("aria-label")).not.toContain("Secret Studio");
    expect(env.downloads).toHaveLength(0);

    // 3. Explicit download writes the exact year filename.
    await click("Download video");
    expect(env.downloads).toEqual([{ href: "blob:chausar-test-2", download: "chausar-2026.webm" }]);

    // 4. Toggling workspace name clears and revokes the anonymous preview.
    const checkbox = page.body.find((e) => e.tagName === "INPUT")[0]!;
    await act(async () => {
      dispatch(page.body, checkbox, "click");
      await Promise.resolve();
    });
    expect(page.body.find((e) => e.tagName === "VIDEO")).toHaveLength(0);
    expect(env.revokedUrls).toContain("blob:chausar-test-1");
    expect(button("Make video")).toBeDefined();
  });

  it("surfaces a plain error with static fallback when recording fails", async () => {
    installBrowserMediaMocks({ failOnStart: true });
    await openShareCard();

    await click("Make video");
    await act(async () => {
      await Promise.resolve();
      await Promise.resolve();
    });

    const alert = page.body.find((e) => e.getAttribute("role") === "alert")[0];
    expect(alert?.textContent).toContain("Could not create the video.");
    expect(button("Make video")).toBeDefined();
    expect(button("Download PNG")).toBeDefined();
  });

  it("aborts in-flight recording and revokes preview URL when dialog closes", async () => {
    const env = installBrowserMediaMocks({ autoChunk: false });
    await openShareCard();

    await click("Make video");
    await click("Close");
    expect(env.stoppedTracks).toBe(1);

    // Reopen, create preview, then close and confirm URL revocation.
    env.mode = "auto";
    await click("Year in review");
    await click("Share card");
    await click("Make video");
    await act(async () => {
      const rec = env.instances.at(-1)!;
      rec.emitChunk(new Uint8Array([0x1a, 0x45, 0xdf, 0xa3, 0x99]));
      rec.stop();
      await Promise.resolve();
    });
    const created = env.createdUrls.at(-1)!;
    await click("Close");
    expect(env.revokedUrls).toContain(created);
  });

  it("shows Hindi labels for video creation, preview, cancellation and unsupported fallback", async () => {
    prefs.set((p) => ({ ...p, language: "hi" }));
    const env = installBrowserMediaMocks({ autoChunk: false });
    await openShareCard();

    expect(button("वीडियो बनाएँ")).toBeDefined();
    await click("वीडियो बनाएँ");
    expect(page.body.textContent).toContain("इस डिवाइस पर बिना आवाज़ वाला वीडियो बन रहा है");
    await click("रद्द करें");
    expect(page.body.textContent).toContain("वीडियो बनाना रद्द किया गया।");

    env.mode = "auto";
    await click("वीडियो बनाएँ");
    await act(async () => {
      const rec = env.instances.at(-1)!;
      rec.emitChunk(new Uint8Array([0x1a, 0x45, 0xdf, 0xa3, 0x55]));
      rec.stop();
      await Promise.resolve();
    });
    expect(button("वीडियो डाउनलोड करें")).toBeDefined();
    expect(button("पूर्वावलोकन हटाएँ")).toBeDefined();
    expect(page.body.textContent).toContain("निजी वीडियो पूर्वावलोकन तैयार है।");
    const videoEl = page.body.find((e) => e.tagName === "VIDEO")[0];
    expect(videoEl?.getAttribute("aria-label")).toContain("2026 का एनिमेटेड साल की झलक वीडियो");

    // Unsupported fallback in Hindi.
    await click("Close");
    vi.stubGlobal("MediaRecorder", undefined);
    await click("साल की झलक");
    await click("कार्ड साझा करें");
    expect(page.body.textContent).toContain("इस ब्राउज़र में एनिमेटेड वीडियो निर्यात उपलब्ध नहीं है।");
  });
});
