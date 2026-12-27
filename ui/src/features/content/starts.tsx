import { Camera, FileImage, Clapperboard, Megaphone, Scan } from "lucide-react";
import { useId } from "react";
import { useOp } from "@/engine";
import { t } from "@/i18n";
import { go } from "@/shell/router";
import { Canvas } from "./canvas";
import { TOPICS, ThumbOf, projectKind } from "./common";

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
      className="flex min-w-0 gap-1 overflow-x-auto py-1 lg:flex-col lg:items-stretch lg:justify-center lg:overflow-visible"
    >
      {options.map(({ value, label }) => {
        const quote = value === "quote_card";
        return (
          <label
            key={value}
            className="relative flex min-w-[3.35rem] flex-1 lg:flex-none cursor-pointer flex-col items-center gap-1 rounded-lg p-1 hover:bg-hover has-[:focus-visible]:outline-2 has-[:focus-visible]:outline-offset-1 has-[:checked]:bg-press"
          >
            <input
              type="radio"
              name={group}
              className="absolute inset-0 z-10 h-full w-full cursor-pointer opacity-0"
              aria-label={label}
              checked={selected === value}
              onChange={() => choose(value)}
            />
            <span className="flex h-11 w-11 shrink-0 items-center justify-center overflow-hidden rounded-sm bg-surface shadow-xs lg:h-14 lg:w-14">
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
  const q = useOp("content.projects", {}, { topics: TOPICS });
  const items = q.data?.filter((p) => p.state !== "archived").slice(0, 4);
  if (!items?.length) return null;
  return (
    <section aria-label={t("Recent projects")} className="space-y-2 border-t border-line pt-4">
      <h2 className="text-base font-semibold">{t("Recent projects")}</h2>
      <div className="grid min-w-0 gap-2 sm:grid-cols-2 xl:grid-cols-4">
        {items.map((p) => {
          // Keep the size suffix visible even when a long title needs to be truncated.
          const size = p.kind === "design" ? p.title.match(/^(.+) · (\d+ × \d+)$/) : null;
          const Icon = {
            campaign: Megaphone,
            video: Clapperboard,
            walkthrough: Scan,
            image: Camera,
            design: FileImage,
          }[p.kind];
          return (
            <button
              key={p.id}
              type="button"
              className="flex min-w-0 items-center gap-3 rounded-md p-1.5 text-left hover:bg-hover"
              onClick={() => go("/content/projects/" + p.id)}
            >
              {p.preview_asset_id ? (
                <ThumbOf id={p.preview_asset_id} small />
              ) : (
                <span className="grid size-10 shrink-0 place-items-center rounded-md bg-inner text-fg2">
                  <Icon size={20} />
                </span>
              )}
              <span className="flex min-w-0 flex-col">
                <span className="truncate text-sm font-medium" title={p.title}>
                  {size?.[1] ?? p.title}
                </span>
                <span className="text-xs text-fg2">
                  {size?.[2] ?? t(projectKind[p.kind])} · {t("Version {n}", { n: p.version })}
                </span>
              </span>
            </button>
          );
        })}
      </div>
    </section>
  );
}
