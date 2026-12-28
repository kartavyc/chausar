import { Download, Film, X } from "lucide-react";
import { useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import type { WorkspaceYear } from "@/contracts";
import { locale, t } from "@/i18n";
import { Button, Checkbox, Progress } from "@/kit";
import { count, percent } from "@/kit/format";
import {
  detectYearVideoFormat,
  downloadYearVideo,
  isAbortError,
  recordYearVideo,
  resolveYearVideoFont,
  type YearVideoInput,
} from "./year-video";

type Stat = [string, number];
type VideoState =
  | { kind: "idle" }
  | { kind: "recording"; progress: number }
  | { kind: "ready"; url: string; blob: Blob; extension: "mp4" | "webm" }
  | { kind: "cancelled" }
  | { kind: "failed" };

function buildVideoInput(
  y: WorkspaceYear,
  title: string,
  through: string,
  formatDay: (s: string) => string,
): YearVideoInput {
  const monthLabels = Array.from({ length: 12 }, (_, i) =>
    new Date(y.year, i, 1).toLocaleDateString(locale(), { month: "narrow" }),
  );
  return {
    year: y.year,
    title,
    through,
    fontFamily: resolveYearVideoFont(),
    formatCount: (n) => count(n),
    monthLabels,
    monthly: y.monthly,
    rhythm: {
      label: t("Rhythm"),
      headline: t("Messages from people"),
      total: y.messages,
      stats: [
        [t("Days with messages"), y.active_days],
        [t("Longest streak in days"), y.longest_streak],
        [t("Chats used"), y.conversations],
      ],
      note: y.peak_day
        ? t("Busiest day was {date} with {n} messages.", {
            date: formatDay(y.peak_day),
            n: count(y.peak_messages),
          })
        : t("No messages from people this year."),
    },
    team: {
      label: t("AI team"),
      headline: t("AI replies"),
      total: y.replies,
      stats: [
        [t("Agents replying"), y.agents],
        [t("Known models"), y.models],
        [t("Replies without a model name"), y.unlabelled_replies],
      ],
      note: t("Only saved chat replies count. Imported history is excluded."),
    },
    work: {
      label: t("Finished work"),
      headline: t("Tasks completed"),
      total: y.tasks_done,
      stats: [
        [t("Agent runs finished"), y.runs_done],
        [t("Of those, helper runs"), y.helpers_done],
      ],
      note: t("Only tasks still marked done count. Several agent runs can contribute to one task."),
    },
    summary: [
      [t("Messages from people"), y.messages],
      [t("Days with messages"), y.active_days],
      [t("Tasks completed"), y.tasks_done],
      [t("Agent runs finished"), y.runs_done],
    ],
  };
}

export function YearShare({
  y,
  name,
  through,
  formatDay,
}: {
  y: WorkspaceYear;
  name: string;
  through: string;
  formatDay: (s: string) => string;
}) {
  const [named, include] = useState(false);
  const [video, setVideo] = useState<VideoState>({ kind: "idle" });
  const ref = useRef<HTMLCanvasElement>(null);
  const activeController = useRef<AbortController | null>(null);
  const previewUrl = useRef<string | null>(null);
  const mounted = useRef(true);
  const videoFormat = useMemo(() => detectYearVideoFormat(), []);

  function revokePreview() {
    if (!previewUrl.current) return;
    URL.revokeObjectURL(previewUrl.current);
    previewUrl.current = null;
  }

  function resetVideo() {
    const current = activeController.current;
    activeController.current = null;
    current?.abort();
    revokePreview();
    setVideo({ kind: "idle" });
  }

  function cancelVideo() {
    const current = activeController.current;
    activeController.current = null;
    current?.abort();
    revokePreview();
    setVideo({ kind: "cancelled" });
  }

  useEffect(() => {
    mounted.current = true;
    return () => {
      mounted.current = false;
      const current = activeController.current;
      activeController.current = null;
      current?.abort();
      revokePreview();
    };
  }, []);

  const metrics: Stat[] = [
    [t("Messages from people"), y.messages],
    [t("Days with messages"), y.active_days],
    [t("Tasks completed"), y.tasks_done],
    [t("Agent runs finished"), y.runs_done],
  ];
  const title = named ? name : t("Year in review");
  const text = [
    "Chausar · " + y.year,
    title,
    through,
    ...metrics.map(([label, n]) => label + " · " + count(n)),
  ].join("\n");
  const videoLabel = t("Animated year in review video for {year}", { year: y.year }) + " · " + title;

  function toggleNamed(next: boolean) {
    resetVideo();
    include(next);
  }

  async function makeVideo() {
    if (!videoFormat || video.kind === "recording") return;
    const previous = activeController.current;
    activeController.current = null;
    previous?.abort();
    revokePreview();

    const controller = new AbortController();
    activeController.current = controller;
    setVideo({ kind: "recording", progress: 0 });

    try {
      const result = await recordYearVideo(buildVideoInput(y, title, through, formatDay), videoFormat, {
        signal: controller.signal,
        onProgress: (progress) => {
          if (mounted.current && activeController.current === controller) {
            setVideo({ kind: "recording", progress });
          }
        },
      });
      if (!mounted.current || activeController.current !== controller || controller.signal.aborted) {
        return;
      }
      const url = URL.createObjectURL(result.blob);
      previewUrl.current = url;
      activeController.current = null;
      setVideo({ kind: "ready", url, blob: result.blob, extension: result.extension });
    } catch (error) {
      if (!mounted.current || activeController.current !== controller) return;
      activeController.current = null;
      if (isAbortError(error) || controller.signal.aborted) {
        setVideo({ kind: "cancelled" });
      } else {
        setVideo({ kind: "failed" });
      }
    }
  }

  useLayoutEffect(() => {
    const c = ref.current?.getContext?.("2d");
    if (!c) return;
    c.fillStyle = "#10352e";
    c.fillRect(0, 0, 1200, 660);
    c.strokeStyle = "#286757";
    c.lineWidth = 2;
    for (let i = 0; i < 8; i++) {
      c.beginPath();
      c.arc(1110, 40, 66 + i * 27, 0, 2 * Math.PI);
      c.stroke();
    }
    function line(s: string, x: number, b: number, max: number, size: number, green = false) {
      if (!c) return;
      c.fillStyle = green ? "#87f1ca" : "white";
      c.font = "600 " + size + "px system-ui";
      c.fillText(s, x, b, max);
    }
    line("Chausar · " + y.year, 64, 80, 700, 34, true);
    line(title, 64, 169, 1050, 64);
    line(through, 64, 218, 1000, 25);
    metrics.forEach(([label, n], i) => {
      const x = 64 + (i % 2) * 550,
        b = 374 + Math.floor(i / 2) * 174;
      line(count(n), x, b, 516, 83, true);
      line(label, x, b + 46, 516, 30);
    });
  });

  return (
    <div className="grid gap-3">
      <canvas
        className="w-full rounded-xl"
        role="img"
        aria-label={text}
        ref={ref}
        width={1200}
        height={660}
      />
      <Checkbox label={t("Include workspace name")} checked={named} onChange={toggleNamed} />
      <div className="flex flex-wrap items-center gap-2">
        <Button
          kind="primary"
          icon={Download}
          onClick={() => {
            ref.current?.toBlob((image) => {
              if (!image) return;
              const href = URL.createObjectURL(image);
              Object.assign(document.createElement("a"), {
                href,
                download: "chausar-" + y.year + ".png",
              }).click();
              setTimeout(() => URL.revokeObjectURL(href), 60_000);
            }, "image/png");
          }}
        >
          {t("Download PNG")}
        </Button>
        {videoFormat && video.kind === "recording" && (
          <>
            <Button kind="plain" icon={Film} busy>
              {t("Making video")}
            </Button>
            <Button kind="ghost" icon={X} onClick={cancelVideo}>
              {t("Cancel")}
            </Button>
          </>
        )}
        {videoFormat && video.kind === "ready" && (
          <>
            <Button
              kind="plain"
              icon={Download}
              onClick={() => downloadYearVideo(video.blob, y.year, video.extension)}
            >
              {t("Download video")}
            </Button>
            <Button kind="ghost" onClick={resetVideo}>
              {t("Remove preview")}
            </Button>
          </>
        )}
        {videoFormat && video.kind !== "recording" && video.kind !== "ready" && (
          <Button kind="plain" icon={Film} onClick={() => void makeVideo()}>
            {t("Make video")}
          </Button>
        )}
      </div>
      {!videoFormat && (
        <p className="text-sm text-fg2">
          {t(
            "Animated video export is not available in this browser. Download the PNG image or copy the text summary instead.",
          )}
        </p>
      )}
      {video.kind === "recording" && (
        <div className="grid gap-1.5" role="status" aria-live="polite">
          <div className="flex items-center justify-between gap-2 text-sm text-fg2">
            <span>{t("Creating silent video on this device")}</span>
            <span className="nums">{percent(video.progress)}</span>
          </div>
          <Progress value={video.progress} of={1} label={t("Video export progress")} />
        </div>
      )}
      {video.kind === "cancelled" && (
        <p role="status" className="text-sm text-fg2">
          {t("Video creation cancelled. The PNG image and text summary are still available.")}
        </p>
      )}
      {video.kind === "failed" && (
        <p role="alert" className="text-sm text-fail">
          {t("Could not create the video. Try again, or download the PNG image instead.")}
        </p>
      )}
      {video.kind === "ready" && (
        <div className="grid gap-2">
          <p role="status" className="text-sm text-fg2">
            {t("Private video preview ready. Silent video stays on this device until you download it.")}
          </p>
          <video
            className="w-full rounded-xl bg-[#10352e]"
            controls
            muted
            playsInline
            preload="metadata"
            src={video.url}
            aria-label={videoLabel}
          />
        </div>
      )}
      <details>
        <summary className="cursor-pointer text-sm">{t("Select text to copy")}</summary>
        <textarea
          className="mt-2 w-full p-2"
          readOnly
          rows={7}
          value={text}
          onFocus={(e) => e.target.select()}
          aria-label={t("Share card")}
        />
      </details>
    </div>
  );
}
