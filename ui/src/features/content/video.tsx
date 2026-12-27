/**
 * A video: a frame at any moment, the cut on a timeline whose clips can be trimmed, split, sped up,
 * moved and taken out, and captions brought in, shown and given back as a file. Frames and files are
 * drawn by the engine with FFmpeg.
 */
import { Captions as CaptionIcon } from "lucide-react";
import { CaptionEditor, type CaptionSession } from "./caption-editor";
import { MAX_LINES, stamp } from "./word-sequence";
import { useState, useRef } from "react";
import type { Asset, CaptionFormat, Clip, Edit, ContentProject } from "@/contracts";
import { useAction, useOp, useWorkspace, useCurrentServer } from "@/engine";
import { t } from "@/i18n";
import { Button, Checkbox, ErrorNote, Field, Input, Section, Segmented, Textarea, toast } from "@/kit";
import { useCan } from "@/shell/role";
import { Thumb, TOPICS, Waveform } from "./common";
import { EffectEditor, EffectTools, type Effect } from "./video-effects";
import { DraftPlayer } from "./video-draft";
import { AddClip } from "./video-setup";
import { type Timeline, type Track, TRACK, secs, useMedia, finish, length } from "./video-time";
export { VideoForm } from "./video-setup";

function Volume({ tr, p }: { tr: Track; p: ContentProject }) {
  const current = Math.round(100 * (tr.volume ?? 1));
  const [level, setLevel] = useState(current);
  const change = useAction("content.timeline_edit", { quiet: true });
  const name = tr.name || t(TRACK[tr.kind]);
  return (
    <div className="flex flex-wrap items-center gap-3">
      <label className="flex min-w-0 items-center gap-2 text-sm">
        {t("Volume")}
        <input
          type="range"
          className="w-28 accent-current"
          aria-label={t("Volume for {name}", { name })}
          min={0}
          max={200}
          step={1}
          value={level}
          onChange={(e) => setLevel(Number(e.target.value))}
        />
        <span className="nums">{level}%</span>
      </label>
      {level !== current && (
        <Button
          size="sm"
          busy={change.isPending}
          onClick={() =>
            change.mutate({
              project_id: p.id,
              version: p.version,
              edits: [{ edit: "volume", track_id: tr.id, volume: level / 100 }],
            })
          }
        >
          {t("Save volume")}
        </Button>
      )}
      {change.error && <ErrorNote error={change.error} />}
    </div>
  );
}
function ClipStrip({ clip, asset, number }: { clip: Clip; asset?: Asset; number: number }) {
  const sound = asset?.kind === "audio";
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

export default function VideoBody({ p }: { p: ContentProject }) {
  const tl = p.body as Timeline;
  const can = useCan();
  const [adding, setAdding] = useState(false);
  const clips = tl.tracks.flatMap((tr) => tr.clips);
  const media = useMedia(clips.flatMap((c) => (c.asset_id ? [c.asset_id] : [])));
  const limit = Math.max(100, ...clips.map((c) => finish(c, media)));
  const total = Math.max(limit, ...(tl.captions?.cues ?? []).map((c) => c.end_ms));
  const [moment, setAt] = useState(0);
  const [muted, mute] = useState(false);
  const at = Math.max(0, Math.min(moment, total));
  const seek = useRef<(at: number) => void>(null);
  const brands = useOp("content.brands", {}, { topics: TOPICS });
  const kit = p.brand_id ? brands.data?.find((b) => b.id === p.brand_id) : brands.data?.[0];
  const me = useOp("people.me", {}).data;
  const scope = [useCurrentServer().id, useWorkspace().id, me?.role, me?.device_id, p.id].join("/");
  // Wait for project_get to catch up after a save before offering another
  // edit. Otherwise the next dialog may be based on the previous revision.
  const [saved, setSaved] = useState<{ scope: string; version: number }>();
  const pending = saved?.scope === scope && p.version < saved.version;
  const [effect, setEffect] = useState<Effect | null>(null);
  const key = [scope, p.version, kit?.id, kit?.version, can("content.video_preview")].join("/");
  const [chosen, setChosen] = useState<string | null>(null);
  const clip = clips.find((c) => c.id === chosen);
  const [caption, show] = useState<CaptionSession>();
  const cues = tl.captions?.cues ?? [];
  const knownLength = clips.every(
    (c) => !c.asset_id || c.duration_ms != null || c.out_ms != null || !!media.get(c.asset_id)?.duration_ms,
  );
  const editCaptions =
    knownLength &&
    !pending &&
    !!me &&
    me.role !== "viewer" &&
    p.state !== "archived" &&
    can("content.project_save") &&
    can("content.captions_import") &&
    can("content.frame") &&
    cues.length <= MAX_LINES;
  function correct(row?: number) {
    const next = cues.findIndex((q) => q.end_ms > at);
    const index = row ?? (next >= 0 ? next : Math.max(0, cues.length - 1));
    const q = cues[index];
    const cursor = q && (row !== undefined || at < q.start_ms || at >= q.end_ms) ? q.start_ms : at;
    seek.current?.(cursor);
    show({ project: p, scope, key, index, at: cursor, total, limit });
  }
  return (
    <>
      <DraftPlayer muted={muted} mute={mute} ref={seek} key={key} p={p} at={at} update={setAt} total={total}>
        {!pending && can("content.timeline_edit") && can("content.frame") && (
          <EffectTools
            tl={tl}
            media={media}
            at={at}
            chosen={clip}
            open={(kind, track, source, duplicate) => {
              seek.current?.(at);
              setEffect({ scope, key, kind, track, source, duplicate, at });
            }}
          />
        )}
        {editCaptions && (
          <div>
            <Button size="sm" icon={CaptionIcon} onClick={() => correct()}>
              {cues.length ? t("Edit captions") : t("Write captions")}
            </Button>
          </div>
        )}
        {saved?.scope === scope && p.version <= saved.version && (
          <p role="status" className="text-xs text-accent-text">
            {t("Saved as a new version")}
          </p>
        )}
      </DraftPlayer>
      {caption && caption.scope === scope && editCaptions && (
        <CaptionEditor
          key={caption.key}
          session={caption}
          stale={caption.key !== key}
          muted={muted}
          mute={mute}
          close={() => show(undefined)}
          saved={(cursor, version) => {
            setSaved({ scope, version });
            show(undefined);
            setAt(cursor);
          }}
        />
      )}
      {effect && effect.scope === scope && can("content.timeline_edit") && can("content.frame") && (
        <EffectEditor
          p={p}
          total={total}
          effect={effect}
          stale={effect.key !== key}
          close={() => setEffect(null)}
          saved={(id, cursor, version) => {
            setSaved({ scope, version });
            setEffect(null);
            setChosen(id);
            setAt(cursor);
          }}
        />
      )}

      <Section
        title={t("Timeline")}
        aside={
          can("content.timeline_edit") && (
            <Button size="sm" onClick={() => setAdding(true)}>
              {t("Add a clip")}
            </Button>
          )
        }
      >
        {adding && <AddClip p={p} tl={tl} media={media} onClose={() => setAdding(false)} />}
        <div className="flex flex-col gap-3">
          {tl.tracks.map(
            (tr) =>
              tr.clips.length > 0 && (
                <div key={tr.id} className="flex flex-col gap-1">
                  <div className="flex flex-wrap items-center justify-between gap-1">
                    <p className="text-sm font-medium">{tr.name || t(TRACK[tr.kind])}</p>
                    {can("content.timeline_edit") &&
                      !tr.muted &&
                      tr.clips.some(
                        (c) =>
                          !c.mute &&
                          (["music", "voiceover", "audio"].includes(tr.kind) ||
                            (tr.kind === "video" && media.get(c.asset_id ?? "")?.meta.has_audio)),
                      ) && <Volume p={p} tr={tr} key={tr.id + ":" + tr.volume} />}
                  </div>
                  <ol
                    className="relative h-14 rounded-md border border-line bg-inner"
                    aria-label={tr.name || t(TRACK[tr.kind])}
                  >
                    {tr.clips.map((c, n) => {
                      const left = ((c.start_ms ?? 0) / total) * 100;
                      const width = (length(c, media) / total) * 100;
                      const on = chosen === c.id;
                      return (
                        <li
                          key={c.id ?? n}
                          className="absolute inset-y-1"
                          style={{ left: `${left}%`, width: `${width}%` }}
                        >
                          <button
                            type="button"
                            aria-pressed={on}
                            aria-label={t("Clip {n}, from {from} to {to}", {
                              n: n + 1,
                              from: secs(c.start_ms ?? 0),
                              to: secs(finish(c, media)),
                            })}
                            title={c.text ?? media.get(c.asset_id ?? "")?.name}
                            className={`flex h-full w-full items-center gap-2 overflow-hidden rounded-md border px-1 text-left text-xs hover:border-accent ${on ? "border-fg bg-fg text-bg" : ["voiceover", "music", "audio"].includes(tr.kind) ? "border-line-strong bg-accent-soft text-accent-text" : "border-line-strong bg-surface text-fg"}`}
                            onClick={() => {
                              setChosen(on ? null : (c.id ?? null));
                              seek.current?.(c.start_ms ?? 0);
                            }}
                          >
                            <ClipStrip clip={c} asset={media.get(c.asset_id ?? "")} number={n + 1} />
                          </button>
                        </li>
                      );
                    })}
                    <li
                      aria-hidden
                      className="pointer-events-none absolute inset-y-0 z-10 border-l-2 border-link"
                      style={{ left: (at / total) * 100 + "%" }}
                    />
                  </ol>
                </div>
              ),
          )}
          <p className="nums text-xs text-mute">{t("{length} in all", { length: secs(total) })}</p>
        </div>
        {clip ? (
          <ClipTools key={key + clip.id} p={p} c={clip} media={media} onGone={() => setChosen(null)} />
        ) : (
          <p className="mt-3 text-sm text-fg2">{t("Choose a clip to change it.")}</p>
        )}
      </Section>
      <Captions key={scope} p={p} tl={tl} edit={editCaptions ? correct : undefined} />
    </>
  );
}

type Tool = "trim" | "split" | "speed" | "move";

function ClipTools({
  p,
  c,
  media,
  onGone,
}: {
  p: ContentProject;
  c: Clip;
  media: Map<string, Asset>;
  onGone: () => void;
}) {
  const can = useCan();
  const [tool, setTool] = useState<Tool>("trim");
  const [value, setValue] = useState("");
  const edit = useAction("content.timeline_edit", {
    quiet: true,
    onSuccess: (_, input) => {
      if (input.edits.some((x) => x.edit === "delete")) onGone();
      setValue("");
      toast({ title: t("Saved as a new version"), tone: "done" });
    },
  });
  if (!can("content.timeline_edit") || !c.id) return null;
  const id = c.id;
  const n = Number(value);
  const ms = Math.round(n * 1000);
  const run = (e: Edit) => edit.mutate({ project_id: p.id, version: p.version, edits: [e] });
  const step: Edit | null =
    !value || !Number.isFinite(n) || n < 0 || (n === 0 && tool !== "move")
      ? null
      : tool === "trim"
        ? c.asset_id && !c.duration_ms
          ? { edit: "trim", clip_id: id, out_ms: (c.in_ms ?? 0) + Math.round(ms * (c.speed ?? 1)) }
          : { edit: "trim", clip_id: id, duration_ms: ms }
        : tool === "split"
          ? { edit: "split", clip_id: id, at_ms: (c.start_ms ?? 0) + ms }
          : tool === "speed"
            ? { edit: "speed", clip_id: id, speed: n }
            : { edit: "move", clip_id: id, start_ms: ms };
  const label: Record<Tool, string> = {
    trim: "New length, in seconds",
    split: "Split this many seconds in",
    speed: "Speed, 1 is as it is",
    move: "Start at, in seconds",
  };
  return (
    <form
      className="mt-4 flex max-w-xl flex-col gap-3"
      aria-label={t("Change the clip")}
      onSubmit={(e) => {
        e.preventDefault();
        if (step) run(step);
      }}
    >
      <p className="text-sm">
        {t("This clip runs {length}, from {from}.", {
          length: secs(length(c, media)),
          from: secs(c.start_ms ?? 0),
        })}
      </p>
      <Segmented
        label={t("Change")}
        value={tool}
        onChange={(v) => {
          setTool(v as Tool);
          setValue("");
        }}
        options={[
          { value: "trim", label: t("Length") },
          { value: "split", label: t("Split") },
          ...(!c.duration_ms ? [{ value: "speed", label: t("Speed") }] : []),
          { value: "move", label: t("Move") },
        ]}
      />
      <Field label={t(label[tool])}>
        <Input
          type="number"
          step={tool === "speed" ? 0.05 : 0.1}
          min={tool === "speed" ? 0.25 : tool === "move" ? 0 : 0.1}
          max={tool === "speed" ? 4 : tool === "split" ? (length(c, media) - 1) / 1000 : undefined}
          value={value}
          onChange={(e) => setValue(e.target.value)}
        />
      </Field>
      {edit.error && <ErrorNote error={edit.error} />}
      <div className="flex flex-wrap gap-2">
        <Button type="submit" kind="primary" busy={edit.isPending} why={!step && t("Give a number first")}>
          {t("Apply")}
        </Button>
        <Button
          kind="danger"
          busy={edit.isPending}
          onClick={() => {
            const edits: Edit[] = [{ edit: "delete", clip_id: id, ripple: false }];
            // Close the actual gap, including any overlap from a crossfade.
            const track = (p.body as Timeline).tracks.find((tr) => tr.clips.includes(c));
            const later =
              track?.kind === "text" || track?.kind === "overlay"
                ? []
                : (track?.clips.filter((x) => x !== c && (x.start_ms ?? 0) >= (c.start_ms ?? 0)) ?? []);
            const shift = Math.min(
              length(c, media),
              ...later.map((x) => (x.start_ms ?? 0) - (c.start_ms ?? 0)),
            );
            for (const next of later)
              if (next.id && shift > 0)
                edits.push({ edit: "move", clip_id: next.id, start_ms: (next.start_ms ?? 0) - shift });
            if (later[0]?.id && later[0].transition && !c.start_ms)
              edits.push({ edit: "transition", clip_id: later[0].id, transition: null });
            edit.mutate({ project_id: p.id, version: p.version, edits });
          }}
        >
          {t("Take the clip out")}
        </Button>
      </div>
    </form>
  );
}

function Captions({ p, tl, edit }: { p: ContentProject; tl: Timeline; edit?: (index?: number) => void }) {
  const can = useCan();
  const [text, setText] = useState("");
  const [burn, setBurn] = useState(true);
  const [file, setFile] = useState<{ text: string; name: string; version: number } | null>(null);
  const bring = useAction("content.captions_import", {
    quiet: true,
    onSuccess: () => {
      setText("");
      toast({ title: t("Captions added"), tone: "done" });
    },
  });
  const give = useAction("content.captions_export", {
    quiet: true,
    onSuccess: (r) => setFile({ text: r.text, name: r.asset.name, version: p.version }),
  });
  const cues = tl.captions?.cues ?? [];
  return (
    <Section
      title={t("Captions")}
      aside={
        edit && (
          <Button size="sm" onClick={() => edit()}>
            {cues.length ? t("Edit captions") : t("Write captions")}
          </Button>
        )
      }
    >
      {cues.length > 0 ? (
        <>
          <ol className="mb-3 max-h-64 overflow-auto rounded-lg border border-line text-sm">
            {cues.map((q, n) => {
              const item = (
                <>
                  <span className="nums text-xs text-mute">
                    {t("{from} to {to}", { from: stamp(q.start_ms), to: stamp(q.end_ms) })}
                  </span>
                  <span className="min-w-0 whitespace-pre-wrap wrap-anywhere">{q.text}</span>
                </>
              );
              const className = "flex w-full flex-wrap items-baseline gap-x-3 gap-y-1 px-3 py-2 text-left";
              return (
                <li key={n} className="border-b border-line last:border-0">
                  {edit ? (
                    <button type="button" className={className + " hover:bg-hover"} onClick={() => edit(n)}>
                      {item}
                    </button>
                  ) : (
                    <div className={className}>{item}</div>
                  )}
                </li>
              );
            })}
          </ol>
          <p className="mb-3 text-sm text-fg2">
            {tl.captions?.burn_in
              ? t("They are drawn into the picture.")
              : t("They go with the video as a file.")}
          </p>
          {can("content.captions_export") && (
            <div className="flex flex-wrap gap-2">
              {(["srt", "vtt"] as CaptionFormat[]).map((f) => (
                <Button
                  key={f}
                  size="sm"
                  busy={give.isPending}
                  onClick={() => give.mutate({ project_id: p.id, format: f })}
                >
                  {t("As an {kind} file", { kind: f.toUpperCase() })}
                </Button>
              ))}
            </div>
          )}
          {file?.version === p.version && (
            <div className="mt-3 flex flex-col gap-1" role="status">
              <p className="text-sm">{t("It is in the library as {name}.", { name: file.name })}</p>
              <Textarea readOnly value={file.text} aria-label={t("The captions file")} rows={6} />
            </div>
          )}
        </>
      ) : (
        <p className="mb-3 text-sm text-fg2">{t("None yet")}</p>
      )}
      {can("content.captions_import") && (
        <form
          className="mt-4 flex max-w-xl flex-col gap-3"
          aria-label={t("Add captions")}
          onSubmit={(e) => {
            e.preventDefault();
            if (text.trim()) bring.mutate({ project_id: p.id, text, burn_in: burn });
          }}
        >
          <Field
            label={t("Captions as SRT or VTT")}
            hint={t("Bringing in new captions replaces the ones there.")}
          >
            <Textarea value={text} rows={5} onChange={(e) => setText(e.target.value)} />
          </Field>
          <Checkbox label={t("Draw them into the picture")} checked={burn} onChange={setBurn} />
          {bring.error && <ErrorNote error={bring.error} />}
          <div>
            <Button type="submit" busy={bring.isPending} why={!text.trim() && t("Paste the captions first")}>
              {t("Add the captions")}
            </Button>
          </div>
        </form>
      )}
    </Section>
  );
}
