import { type Ref, useState } from "react";
import type { Asset, Clip, ContentProject, TimelineEdit } from "@/contracts";
import { useHas, useOp } from "@/engine";
import { t, tn } from "@/i18n";
import { Button, Checkbox, ErrorNote, Field, Input, Segmented } from "@/kit";
import { useCan } from "@/shell/role";
import { readDraft, writeDraft } from "./draft";
import { type Edit, type Timeline, type Track, TRACK, secs, length } from "./video-time";
import { stamp } from "./word-sequence";
import { seconds } from "./caption-edit";
import { sourceAt, sourceTrim } from "./source-trim";
import { sourceRange } from "./clip-finder";

/** Match the actual gap including any overlap from a crossfade. */
function removal(track: Track, c: Clip, media: Map<string, Asset>): Edit[] {
  const edits: Edit[] = [{ edit: "delete", clip_id: c.id!, ripple: false }];
  if (track.kind === "text" || track.kind === "overlay") return edits;
  const later = track.clips.filter((x) => x !== c && (x.start_ms ?? 0) >= (c.start_ms ?? 0));
  const shift = Math.min(length(c, media), ...later.map((x) => (x.start_ms ?? 0) - (c.start_ms ?? 0)));
  for (const next of later)
    if (next.id && shift > 0)
      edits.push({ edit: "move", clip_id: next.id, start_ms: (next.start_ms ?? 0) - shift });
  if (later[0]?.id && later[0].transition && !c.start_ms)
    edits.push({ edit: "transition", clip_id: later[0].id, transition: null });
  return edits;
}

type Save = { busy: boolean; change: (input: TimelineEdit) => void };
function CaptionReview({ input, busy, change, cancel }: Save & { input: TimelineEdit; cancel: () => void }) {
  const review = useOp("content.timeline_preview", input);
  const data = review.data;
  const removed = data?.changes.filter((row) => !row.after).length ?? 0;
  const [limit, more] = useState(20);
  return (
    <div className="flex min-w-0 flex-col gap-2" role="group" aria-label={t("Review clip change")}>
      {data && (
        <>
          <p role="status" className="text-sm font-medium">
            {!input.caption_track
              ? t("All captions will keep their times. Check them against the new cut.")
              : t("Moving {moved} · Removing {removed}", {
                  moved: data.changes.length - removed,
                  removed,
                })}
          </p>
          {!!data.changes.length && (
            <ol className="max-h-56 divide-y divide-line overflow-auto rounded-lg border border-line text-sm">
              {data.changes.slice(0, limit).map(({ line, before, after }) => (
                <li key={line} className="flex flex-col px-3 py-2">
                  <span className="wrap-anywhere">
                    {line} · {before.text}
                  </span>
                  <span className="nums flex flex-wrap gap-x-2 text-xs text-fg2">
                    <span>
                      {stamp(before.start_ms)} – {stamp(before.end_ms)}
                    </span>
                    {after ? (
                      <span>
                        → {stamp(after.start_ms)} – {stamp(after.end_ms)}
                      </span>
                    ) : (
                      <span className="font-semibold text-fail">{t("Will be removed")}</span>
                    )}
                  </span>
                </li>
              ))}
              {limit < data.changes.length && (
                <li>
                  <Button size="sm" kind="ghost" onClick={() => more(limit + 20)}>
                    {t("Show more")}
                  </Button>
                </li>
              )}
            </ol>
          )}
        </>
      )}
      {review.error ? (
        <ErrorNote error={review.error} />
      ) : (
        !data && <p role="status">{t("Checking caption times…")}</p>
      )}
      <div className="flex flex-wrap gap-2">
        <Button
          kind={removed ? "danger" : "primary"}
          disabled={!data || !!review.error || busy}
          onClick={() => {
            if (data && data.version === input.version) change({ ...input, expected_review: data.review });
          }}
        >
          {removed
            ? tn(removed, "Save and remove one caption", "Save and remove {n} captions")
            : t("Save clip change")}
        </Button>
        <Button disabled={busy} onClick={cancel}>
          {t("Back to clip")}
        </Button>
      </div>
    </div>
  );
}

// Some desktop profiles disable or exhaust tab storage. Keep the explicit
// choice across clip changes and versions even in that case.
const temporary = new Map<string, boolean>();
type Tool = "trim" | "split" | "speed" | "move" | "range";
export function ClipTools({
  p,
  c,
  media,
  at,
  scope,
  ref,
  busy,
  change,
}: Save & {
  p: ContentProject;
  c: Clip;
  media: Map<string, Asset>;
  at: number;
  scope: string;
  ref: Ref<HTMLFormElement>;
}) {
  const can = useCan();
  const tl = p.body as Timeline;
  const track = tl.tracks.find((tr) => tr.clips.includes(c))!;
  const trackId = track.id ?? "";
  const pref = JSON.stringify(["video-caption-track", scope, trackId]);
  const [linked, setLinked] = useState(() => temporary.get(pref) ?? readDraft(pref) === true);
  const [temporaryOnly, warn] = useState(() => temporary.has(pref));
  const [tool, setTool] = useState<Tool>("trim");
  const [value, setValue] = useState("");
  const [checking, check] = useState<Edit[]>();
  const supported = useHas("content.timeline_preview") && can("content.timeline_preview");
  const asset = media.get(c.asset_id ?? "");
  const source = sourceRange(c, asset);
  const [from, setFrom] = useState(seconds(c.in_ms ?? 0));
  const [to, setTo] = useState<string>();
  const [ripple, follow] = useState(false);
  const captions = !!tl.captions?.cues.length && ["video", "audio", "voiceover"].includes(track.kind);
  if (!can("content.timeline_edit") || !c.id || p.state === "archived") return null;
  const id = c.id;
  const n = Number(value);
  const ms = Math.round(n * 1000);
  const start = c.start_ms ?? 0;
  const duration = length(c, media);
  const offset = at - start;
  const trackName = track.name || t(TRACK[track.kind]);
  const sourceMs = asset?.duration_ms ?? 0;
  const end = to ?? seconds(c.out_ms ?? sourceMs);
  const range = sourceTrim(c, track, duration, sourceMs, from, end, ripple);
  const step: Edit | null =
    tool === "range" || !value || !Number.isFinite(n) || n < 0 || (ms === 0 && tool !== "move")
      ? null
      : tool === "trim"
        ? c.asset_id && !c.duration_ms
          ? { edit: "trim", clip_id: id, out_ms: (c.in_ms ?? 0) + Math.round(ms * (c.speed ?? 1)) }
          : { edit: "trim", clip_id: id, duration_ms: ms }
        : tool === "split"
          ? { edit: "split", clip_id: id, at_ms: start + ms }
          : tool === "speed"
            ? { edit: "speed", clip_id: id, speed: n }
            : { edit: "move", clip_id: id, start_ms: ms };
  const edits = tool === "range" ? (range?.changed ? range.edits : null) : step ? [step] : null;
  const label: Record<Tool, string> = {
    range: "Source",
    trim: "New length, in seconds",
    split: "Split this many seconds in",
    speed: "Speed, 1 is as it is",
    move: "Start at, in seconds",
  };
  const input = (edits: Edit[]): TimelineEdit => ({
    project_id: p.id,
    version: p.version,
    edits,
    ...(captions && linked ? { caption_track: trackId } : {}),
  });
  const action = checking?.[0];
  const summary =
    tool === "range" && action?.edit === "trim"
      ? t("Source {from} to {to}", { from: stamp(action.in_ms!), to: stamp(action.out_ms!) })
      : action?.edit === "delete"
        ? checking?.some((e) => e.edit === "move")
          ? t("Remove this clip and close the gap")
          : t("Remove this clip")
        : action?.edit === "speed"
          ? t("Change speed to {x}×", { x: action.speed })
          : action?.edit === "move"
            ? t("Move this clip to {time}", { time: stamp(action.start_ms) })
            : t("Change length to {time}", { time: stamp(ms) });
  function run(edits: Edit[]) {
    if (busy || (captions && linked && !supported && edits[0]?.edit !== "split")) return;
    // Splitting leaves all times intact. A source with its own speech deserves
    // a chance to review deleting its words, even with independent captions.
    if (edits[0]?.edit === "split") return change({ project_id: p.id, version: p.version, edits });
    if (captions && (linked || (supported && asset?.kind !== "image" && edits[0]?.edit === "delete")))
      return check(edits);
    change(input(edits));
  }
  return (
    <form
      className="mt-4 flex max-w-xl flex-col gap-3"
      aria-label={t("Change the clip")}
      ref={ref}
      tabIndex={-1}
      onSubmit={(e) => {
        e.preventDefault();
        if (!checking && edits) run(edits);
      }}
    >
      <div className="text-sm">
        <p className="truncate font-medium">{asset?.name ?? c.text ?? trackName}</p>
        <p>
          {source
            ? t("Timeline {from} to {to}", { from: stamp(start), to: stamp(start + duration) })
            : t("This clip runs {length}, from {from}.", { length: secs(duration), from: secs(start) })}
        </p>
        {source && <p className="nums text-xs text-fg2">{source}</p>}
      </div>
      {checking && <p className="font-medium">{summary}</p>}
      {checking ? (
        <CaptionReview busy={busy} change={change} input={input(checking)} cancel={() => check(undefined)} />
      ) : (
        <>
          <Segmented
            label={t("Change")}
            className="max-w-full flex-wrap h-auto!"
            value={tool}
            onChange={(v) => {
              setTool(v as Tool);
              setValue("");
            }}
            options={[
              { value: "trim", label: t("Length") },
              ...(source && sourceMs && c.duration_ms == null
                ? [{ value: "range", label: t("Source range") }]
                : []),
              { value: "split", label: t("Split") },
              ...(!c.duration_ms ? [{ value: "speed", label: t("Speed") }] : []),
              { value: "move", label: t("Move") },
            ]}
          />
          {tool === "range" ? (
            <div className="grid gap-2">
              <div className="grid grid-cols-2 gap-2">
                {(["from", "to"] as const).map((which) => {
                  const change = which === "from" ? setFrom : setTo;
                  return (
                    <div key={which} className="min-w-0">
                      <Field
                        label={which === "from" ? t("Source start in seconds") : t("Source end in seconds")}
                      >
                        <Input
                          inputMode="decimal"
                          value={which === "from" ? from : end}
                          onChange={(e) => change(e.target.value)}
                        />
                      </Field>
                      <Button
                        size="sm"
                        kind="ghost"
                        disabled={offset < 0 || offset > duration}
                        onClick={() => change(seconds(Math.min(sourceMs, sourceAt(c, offset))))}
                      >
                        {which === "from" ? t("Start here") : t("End here")}
                      </Button>
                    </div>
                  );
                })}
              </div>
              <p className="nums text-xs text-fg2" role="status">
                {range
                  ? t("New length {length} · Original file {total}", {
                      length: stamp(range.length),
                      total: stamp(sourceMs),
                    })
                  : t("Choose a range within {time} that fits the transition.", { time: stamp(sourceMs) })}
              </p>
              {range?.movable && (
                <Checkbox label={t("Shift later clips on this track")} checked={ripple} onChange={follow} />
              )}
            </div>
          ) : (
            <Field label={t(label[tool])}>
              <Input
                type="number"
                step={tool === "speed" ? 0.05 : 0.001}
                min={tool === "speed" ? 0.25 : tool === "move" ? 0 : 0.001}
                max={tool === "speed" ? 4 : tool === "split" ? (duration - 1) / 1000 : undefined}
                value={value}
                onChange={(e) => setValue(e.target.value)}
              />
            </Field>
          )}
          {tool === "split" && (
            <div>
              <Button
                size="sm"
                why={(offset <= 0 || offset >= duration) && t("Move the playhead inside this clip.")}
                onClick={() => setValue(String(offset / 1000))}
              >
                {t("Use playhead at {time}", { time: stamp(at) })}
              </Button>
            </div>
          )}
          {captions && (
            <div className="flex flex-col gap-1">
              {supported && (
                <Checkbox
                  label={t("Move captions with {track}", { track: trackName })}
                  checked={linked}
                  disabled={busy}
                  onChange={(on) => {
                    setLinked(on);
                    const saved = writeDraft(pref, on);
                    if (saved) temporary.delete(pref);
                    else temporary.set(pref, on);
                    warn(!saved);
                  }}
                />
              )}
              {temporaryOnly && (
                <p className="text-xs text-fg2" role="status">
                  {t("This timing choice will reset on reload.")}
                </p>
              )}
              <p className="text-xs text-fg2">
                {linked
                  ? supported
                    ? t("Review the affected lines before saving. Other tracks stay in place.")
                    : t("Update Chausar to preview edits.")
                  : t("Caption times stay fixed. Check them after changing the cut.")}
              </p>
            </div>
          )}
          <div className="flex flex-wrap gap-2">
            <Button
              type="submit"
              kind="primary"
              busy={busy}
              disabled={captions && linked && !supported && tool !== "split"}
              why={
                !edits && (tool === "range" ? t("Change the source range first.") : t("Give a number first"))
              }
            >
              {captions && linked && tool !== "split" ? t("Review clip change") : t("Apply")}
            </Button>
            <Button
              kind="danger"
              disabled={busy || (captions && linked && !supported)}
              onClick={() => run(removal(track, c, media))}
            >
              {t("Take the clip out")}
            </Button>
          </div>
        </>
      )}
    </form>
  );
}
