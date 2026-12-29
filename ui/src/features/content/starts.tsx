import { ArrowRight, Camera, FileImage, Clapperboard, Megaphone, Scan } from "lucide-react";
import type { ProjectSummary } from "@/contracts";
import { ErrorNote, StateLabel, cx } from "@/kit";
import { useCan } from "@/shell/role";
import { projectWords } from "./words";
import type { Timeline } from "./video-time";
import { useId, type ReactNode } from "react";
import { useOp } from "@/engine";
import { t } from "@/i18n";
import { go, Link } from "@/shell/router";
import { Canvas } from "./canvas";
import { TOPICS, projectKind } from "./common";

export const formats = () => [
  { value: "instagram_portrait", label: t("Portrait") },
  { value: "instagram_square", label: t("Square") },
  { value: "instagram_story", label: t("Story") },
  { value: "linkedin_landscape", label: t("Landscape") },
];

export function Starts({
  options,
  selected,
  choose,
  name,
  line,
  brand,
}: {
  options: { value: string; label: string }[];
  selected: string;
  choose: (id: string) => void;
  name: string;
  line: string;
  brand?: string;
}) {
  const group = useId();
  return (
    <div
      role="radiogroup"
      aria-label={t("Post style")}
      className="flex min-w-0 gap-1 overflow-x-auto py-1 @[42rem]:flex-col @[42rem]:items-stretch @[42rem]:justify-center @[42rem]:overflow-visible"
    >
      {options.map(({ value, label }) => {
        const quote = value === "quote_card";
        return (
          <label
            key={value}
            className="relative flex min-w-[3.35rem] flex-1 @[42rem]:flex-none cursor-pointer flex-col items-center gap-1 rounded-lg p-1 hover:bg-hover has-[:focus-visible]:outline-2 has-[:focus-visible]:outline-offset-1 has-[:checked]:bg-press"
          >
            <input
              type="radio"
              name={group}
              className="absolute inset-0 z-10 h-full w-full cursor-pointer opacity-0"
              aria-label={label}
              checked={selected === value}
              onChange={() => choose(value)}
            />
            <span className="flex h-11 w-11 shrink-0 items-center justify-center overflow-hidden rounded-sm bg-surface shadow-xs @[42rem]:h-14 @[42rem]:w-14">
              {value === "photo_headline" ? (
                <Camera size={21} className="text-fg2" />
              ) : (
                <Canvas
                  presentation="sample"
                  brand={brand}
                  body={{
                    template: value,
                    preset: "instagram_square",
                    slots: { [quote ? "quote" : "headline"]: name, [quote ? "name" : "subline"]: line },
                  }}
                />
              )}
            </span>
            <span className="text-xs font-medium text-fg2">{label}</span>
          </label>
        );
      })}
    </div>
  );
}

export function Recent() {
  const q = useOp("content.projects", { limit: 4 }, { topics: TOPICS });
  if (q.error) return <ErrorNote error={q.error} onRetry={() => void q.refetch()} />;
  const items = q.data?.filter((p) => p.state !== "archived");
  if (!items?.length) return null;
  return (
    <section aria-label={t("Recent projects")} className="mb-1 space-y-1 border-b border-line pb-3">
      <header className="flex items-center justify-between gap-2">
        <h2 className="text-base font-semibold">{t("Recent projects")}</h2>
        <Link
          className="inline-flex items-center gap-1 rounded-md px-2 py-1 text-sm font-medium text-fg2 hover:bg-hover hover:text-fg"
          to="/content?view=projects"
        >
          {t("All projects")} <ArrowRight size={14} aria-hidden />
        </Link>
      </header>
      <div className="flex min-w-0 snap-x gap-2 overflow-x-auto p-1">
        {items.map((p) => {
          // Keep the size visible even when a long title needs to be truncated.
          const size = p.kind === "design" ? p.title.match(/^(.+) · (\d+ × \d+)$/) : null;
          return (
            <button
              key={p.id}
              type="button"
              className="flex min-w-[min(100%,14rem)] max-w-80 flex-1 snap-start items-center gap-3 rounded-lg p-1.5 text-left hover:bg-hover focus-visible:-outline-offset-2"
              onClick={() => go("/content/projects/" + p.id)}
            >
              <ProjectPreview project={p} recent />
              <span className="flex min-w-0 flex-col gap-0.5">
                <span className="truncate font-medium" title={p.title}>
                  {size?.[1] ?? p.title}
                </span>
                <span className="text-xs text-fg2">
                  {size?.[2] ?? t(projectKind[p.kind])} · {t("Version {n}", { n: p.version })}
                </span>
                <StateLabel state={p.state} words={projectWords} />
              </span>
            </button>
          );
        })}
      </div>
    </section>
  );
}

// The latest finished export can predate the editable version. For an unexported
// reel use a source thumbnail, never start a render to populate the list.
export function ProjectPreview({ project: p, recent }: { project: ProjectSummary; recent?: boolean }) {
  const can = useCan();
  const Icon = {
    campaign: Megaphone,
    video: Clapperboard,
    walkthrough: Scan,
    image: Camera,
    design: FileImage,
  }[p.kind];
  const fallback = <Icon size={recent ? 22 : 18} aria-hidden />;
  let preview = fallback;
  if (can("content.asset_get") && can("content.thumbnail")) {
    if (p.preview_asset_id) {
      preview = (
        <SavedPreview id={p.preview_asset_id} label={t("Last export")}>
          {fallback}
        </SavedPreview>
      );
    } else if (recent && p.kind === "video" && can("content.project_get")) {
      preview = <ReelSource project={p}>{fallback}</ReelSource>;
    }
  }
  return (
    <span
      className={cx(
        "grid shrink-0 grid-cols-1 grid-rows-1 place-items-center overflow-hidden rounded-md bg-inner text-fg2",
        recent ? "size-16" : "size-10",
      )}
    >
      {preview}
    </span>
  );
}

function ReelSource({ project, children }: { project: ProjectSummary; children: ReactNode }) {
  const video = useOp("content.project_get", { id: project.id, version: project.version });
  const cut = video.data;
  if (video.error || cut?.kind !== "video" || cut.id !== project.id || cut.version !== project.version)
    return children;
  const timeline = cut.body as Timeline | null;
  const id = timeline?.tracks?.find((tr) => tr.kind === "video")?.clips?.[0]?.asset_id;
  return id ? (
    <SavedPreview id={id} label={t("Source clip")}>
      {children}
    </SavedPreview>
  ) : (
    children
  );
}

function SavedPreview({ id, label, children }: { id: string; label: string; children: ReactNode }) {
  const asset = useOp("content.asset_get", { id }, { topics: TOPICS });
  const ready = !asset.error && !!asset.data?.asset.meta.thumb;
  const pic = useOp("content.thumbnail", { id }, { enabled: ready, topics: TOPICS });
  if (!ready || !pic.data || pic.error) return children;
  return (
    <img
      src={`data:${pic.data.mime};base64,${pic.data.base64}`}
      alt={label}
      title={label}
      className="size-full object-contain"
    />
  );
}
