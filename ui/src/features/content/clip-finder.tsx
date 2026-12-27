/** A proportional strip cannot give a one-second cut in a long video a usable target. */
import { Search } from "lucide-react";
import { useRef, useState } from "react";
import type { Asset, Clip } from "@/contracts";
import { t } from "@/i18n";
import { Button, Field, Input } from "@/kit";
import { type Timeline, finish, TRACK } from "./video-time";
import { stamp } from "./word-sequence";
import { Thumb, Waveform } from "./common";

export function ClipStrip({
  clip,
  asset,
  number,
  caption,
}: {
  clip: Clip;
  asset?: Asset;
  number: number;
  caption?: string;
}) {
  const sound = asset?.kind === "audio";
  // A library thumbnail belongs to the entire file. It can show the wrong scene
  // when the clip starts halfway through that file.
  if (asset?.kind === "video" && (clip.in_ms || clip.out_ms))
    return (
      <span className="flex min-w-0 flex-col px-1">
        <span className="truncate font-medium">{caption || asset.name}</span>
        <span className="nums truncate opacity-85">
          {t("Source at {time}", { time: stamp(clip.in_ms ?? 0) })}
        </span>
      </span>
    );
  const peaks = asset?.meta.waveform;
  const duration = asset?.duration_ms;
  const from = clip.in_ms ?? 0;
  const segment =
    sound && peaks && duration
      ? peaks.slice(
          Math.floor((peaks.length * from) / duration),
          Math.ceil((peaks.length * (clip.out_ms ?? duration)) / duration),
        )
      : undefined;
  return (
    <>
      {!sound && asset?.meta.thumb && <Thumb asset={asset} small />}
      <span className="flex min-w-0 flex-1 flex-col justify-center">
        <span className="truncate font-medium">{clip.text ?? asset?.name ?? number}</span>
        {segment?.length ? <Waveform peaks={segment} compact /> : null}
      </span>
    </>
  );
}

export function sourceRange(c: Clip, asset?: Asset) {
  if (!asset || !["audio", "video"].includes(asset.kind)) return null;
  const start = c.in_ms ?? 0;
  const end = c.out_ms ?? asset.duration_ms;
  if (end == null) return null;
  return t("Source {from} to {to}", { from: stamp(start), to: stamp(end) });
}

export function ClipFinder({
  timeline,
  media,
  select,
}: {
  timeline: Timeline;
  media: Map<string, Asset>;
  select: (clip: Clip, at: number) => void;
}) {
  const [open, toggle] = useState(false);
  const [query, search] = useState("");
  const [first, setFirst] = useState(0);
  const box = useRef<HTMLDivElement>(null);
  const field = useRef<HTMLInputElement>(null);
  const button = useRef<HTMLButtonElement>(null);
  function close() {
    toggle(false);
    button.current?.focus();
  }
  function choose(c: Clip, at: number) {
    close();
    select(c, at);
  }
  const page = 6;
  const cueList = timeline.captions?.cues ?? [];
  const filter = query.trim().toLowerCase();
  const rows = open
    ? timeline.tracks
        .flatMap((track) =>
          track.clips.map((clip, index) => {
            const asset = media.get(clip.asset_id ?? "");
            const from = clip.start_ms ?? 0,
              to = finish(clip, media);
            const title = clip.text ?? asset?.name ?? t("Clip {n}", { n: index + 1 });
            const source = sourceRange(clip, asset);
            const trackName = track.name || t(TRACK[track.kind]);
            const time = stamp(from);
            // A match is contextual. Overlapping lines are not assumed to belong to a track.
            const cue = cueList.find(
              (q) => q.start_ms < to && q.end_ms > from && q.text.toLowerCase().includes(filter),
            );
            const match =
              !!cue || [time, source, title, trackName].some((s) => s?.toLowerCase().includes(filter));
            const jump = filter && cue ? Math.max(from, cue.start_ms) : from;
            return { clip, source, title, trackName, time: stamp(jump), jump, from, cue, match };
          }),
        )
        .filter((r) => r.match)
        .sort((a, b) => a.from - b.from)
    : [];
  const start = Math.min(first, Math.max(0, Math.floor((rows.length - 1) / page) * page));
  const visible = rows.slice(start, start + page);
  return (
    <div
      ref={box}
      className="mb-2"
      onKeyDown={(e) => {
        if (!open) return;
        if (e.key === "Escape") {
          e.preventDefault();
          close();
          return;
        }
        const choices = Array.from(box.current?.querySelectorAll<HTMLButtonElement>("[data-result]") ?? []);
        const index = choices.indexOf(document.activeElement as HTMLButtonElement);
        if (e.key === "ArrowDown" || e.key === "ArrowUp") {
          e.preventDefault();
          const next = index + (e.key === "ArrowDown" ? 1 : -1);
          (choices[next] ?? field.current)?.focus();
        }
      }}
      role="group"
      aria-label={t("Find clips")}
    >
      <Button ref={button} icon={Search} size="sm" aria-expanded={open} onClick={() => toggle(!open)}>
        {t("Find clips")}
      </Button>
      {open && (
        <div className="my-2 flex flex-col gap-2 rounded-lg border border-line p-3">
          <Field label={t("Find by file, caption or time")}>
            <Input
              ref={field}
              autoFocus
              value={query}
              onChange={(e) => {
                search(e.target.value);
                setFirst(0);
              }}
              onKeyDown={(e) => {
                if (e.key === "Enter" && visible[0]) {
                  e.preventDefault();
                  choose(visible[0].clip, visible[0].jump);
                }
              }}
            />
          </Field>
          <p role="status" className="text-xs text-fg2">
            {rows.length
              ? t("Showing {from} to {to} of {total}", {
                  from: start + 1,
                  to: start + visible.length,
                  total: rows.length,
                })
              : t("No matching clips")}
          </p>
          <ol className="divide-y divide-line">
            {visible.map(({ clip, title, time, jump, trackName, source, cue }) => (
              <li key={clip.id}>
                <button
                  data-result
                  type="button"
                  onClick={() => choose(clip, jump)}
                  className="flex w-full items-start gap-3 rounded-md px-2 py-2 text-left text-sm hover:bg-hover"
                >
                  <span className="nums text-accent-text">{time}</span>
                  <span className="flex min-w-0 flex-1 flex-col">
                    <span className="truncate font-medium">{title}</span>
                    {cue && <span className="truncate">{cue.text}</span>}
                    <span className="text-xs text-fg2 wrap-anywhere">
                      {[trackName, source].filter(Boolean).join(" · ")}
                    </span>
                  </span>
                </button>
              </li>
            ))}
          </ol>
          {rows.length > page && (
            <div className="flex gap-2">
              <Button size="sm" disabled={start === 0} onClick={() => setFirst(start - page)}>
                {t("Previous")}
              </Button>
              <Button size="sm" disabled={start + page >= rows.length} onClick={() => setFirst(start + page)}>
                {t("Next")}
              </Button>
            </div>
          )}
        </div>
      )}
    </div>
  );
}
