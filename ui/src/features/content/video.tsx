/**
 * A video: a frame at any moment, the cut on a timeline whose clips can be trimmed, split, sped up,
 * moved and taken out, and captions brought in, shown and given back as a file. Frames and files are
 * drawn by the engine with FFmpeg.
 */
import { Captions as CaptionIcon, Scissors } from "lucide-react";
import { CaptionEditor, type CaptionSession } from "./caption-editor";
import { speechTracks, validCuesForPauses } from "./pause-cut";
import { PauseCutDialog, type PauseCutSession } from "./pause-editor";
import { MAX_LINES, stamp } from "./word-sequence";
import { useState, useRef } from "react";
import type { CaptionFormat, Clip, ContentProject } from "@/contracts";
import { useAction, useOp, useWorkspace, useCurrentServer } from "@/engine";
import { t } from "@/i18n";
import { Button, Checkbox, ErrorNote, Field, Section, Textarea, toast } from "@/kit";
import { useCan } from "@/shell/role";
import { TOPICS } from "./common";
import { EffectEditor, EffectTools, type Effect } from "./video-effects";
import { DraftPlayer } from "./video-draft";
import { ClipTools } from "./clip-edit";
import { ClipFinder, ClipStrip } from "./clip-finder";
import { useClipHistory } from "./clip-history";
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
export default function VideoBody({ p }: { p: ContentProject }) {
  const server = useCurrentServer().id;
  const ws = useWorkspace().id;
  const me = useOp("people.me", {}).data;
  const scope = JSON.stringify([server, ws, me?.role, me?.device_id, p.id]);
  return <VideoSession key={scope} p={p} scope={scope} />;
}

function VideoSession({ p, scope }: { p: ContentProject; scope: string }) {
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
  // Wait for project_get to catch up after a save before offering another
  // edit. Otherwise the next dialog may be based on the previous revision.
  const [saved, setSaved] = useState<{ scope: string; version: number }>();
  const pending = saved?.scope === scope && p.version < saved.version;
  const [effect, setEffect] = useState<Effect | null>(null);
  const key = [scope, p.version, kit?.id, kit?.version, can("content.video_preview")].join("/");
  const [chosen, setChosen] = useState<string | null>(null);
  const [selectedVersion, selectedOn] = useState(p.version);
  const clip = clips.find((c) => c.id === chosen);
  const toolRef = useRef<HTMLFormElement>(null);
  function select(c: Clip | null, cursor?: number) {
    setChosen(c?.id ?? null);
    selectedOn(p.version);
    if (c) seek.current?.(cursor ?? c.start_ms ?? 0);
  }
  const history = useClipHistory(p, (version, clear) => {
    if (clear) setChosen(null);
    selectedOn(version);
    setSaved({ scope, version });
  });
  const [caption, show] = useState<CaptionSession>();
  const [pauseCut, setPauseCut] = useState<PauseCutSession>();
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
  const trimPauses =
    knownLength &&
    !pending &&
    !!me &&
    me.role !== "viewer" &&
    p.state !== "archived" &&
    can("content.project_save") &&
    can("content.timeline_edit") &&
    can("content.frame") &&
    speechTracks(tl).length > 0;
  const pauseWhy = !cues.length
    ? t("Add captions first to find long pauses.")
    : !validCuesForPauses(cues)
      ? t("Fix overlapping captions first.")
      : undefined;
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
      {pauseCut && pauseCut.scope === scope && trimPauses && (
        <PauseCutDialog
          key={pauseCut.key}
          session={pauseCut}
          media={media}
          stale={pauseCut.key !== key}
          muted={muted}
          mute={mute}
          close={() => setPauseCut(undefined)}
          saved={(result, fromVersion, cursor) => {
            history.record(result, fromVersion);
            setPauseCut(undefined);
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
            selectedOn(version);
            setAt(cursor);
          }}
        />
      )}

      <Section
        title={t("Timeline")}
        aside={
          can("content.timeline_edit") && (
            <div className="flex flex-wrap items-center gap-2">
              {trimPauses && (
                <Button
                  size="sm"
                  icon={Scissors}
                  why={pauseWhy}
                  onClick={() => {
                    seek.current?.(at);
                    setPauseCut({ project: p, scope, key, at, total });
                  }}
                >
                  {t("Trim pauses")}
                </Button>
              )}
              <Button size="sm" onClick={() => setAdding(true)}>
                {t("Add a clip")}
              </Button>
            </div>
          )
        }
      >
        {history.controls}
        <ClipFinder
          timeline={tl}
          media={media}
          select={(clip, at) => {
            select(clip, at);
            requestAnimationFrame(() => {
              toolRef.current?.focus({ preventScroll: true });
              toolRef.current?.scrollIntoView({ block: "nearest" });
            });
          }}
        />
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
                    className="relative h-14 overflow-hidden rounded-md border border-line bg-inner"
                    aria-label={tr.name || t(TRACK[tr.kind])}
                  >
                    {tr.clips.map((c, n) => {
                      const left = ((c.start_ms ?? 0) / total) * 100;
                      const width = (length(c, media) / total) * 100;
                      const on = chosen === c.id;
                      const tiny = width < 6;
                      const asset = media.get(c.asset_id ?? "");
                      const caption =
                        asset?.kind === "video" && !tiny
                          ? cues.find((q) => q.start_ms >= (c.start_ms ?? 0) && q.start_ms < finish(c, media))
                              ?.text
                          : undefined;
                      const compact = on ? "bg-selected" : n % 2 ? "bg-accent-line" : "bg-accent/65";
                      return (
                        <li
                          key={c.id ?? n}
                          className="absolute inset-y-1"
                          style={{ left: `${left}%`, width: `${width}%` }}
                        >
                          <button
                            type="button"
                            aria-pressed={on}
                            aria-label={[
                              t("Clip {n}, from {from} to {to}", {
                                n: n + 1,
                                from: tiny ? stamp(c.start_ms ?? 0) : secs(c.start_ms ?? 0),
                                to: tiny ? stamp(finish(c, media)) : secs(finish(c, media)),
                              }),
                              c.text ?? asset?.name,
                              caption,
                            ]
                              .filter(Boolean)
                              .join(" · ")}
                            title={[c.text ?? asset?.name, caption].filter(Boolean).join(" · ")}
                            className={
                              tiny
                                ? "block size-full hover:bg-accent focus-visible:outline-offset-[-2px] " +
                                  compact
                                : `flex h-full w-full items-center gap-2 overflow-hidden rounded-md border px-1 text-left text-xs hover:border-accent ${on ? "border-fg bg-fg text-bg" : ["voiceover", "music", "audio"].includes(tr.kind) ? "border-line-strong bg-accent-soft text-accent-text" : "border-line-strong bg-surface text-fg"}`
                            }
                            onClick={() => select(on && selectedVersion === p.version ? null : c)}
                          >
                            {!tiny && <ClipStrip clip={c} asset={asset} caption={caption} number={n + 1} />}
                          </button>
                        </li>
                      );
                    })}
                    <li
                      aria-hidden
                      className="pointer-events-none absolute inset-y-0 z-10 border-l-2 border-link"
                      style={{ left: "min(" + (at / total) * 100 + "%, calc(100% - 2px))" }}
                    />
                  </ol>
                </div>
              ),
          )}
          <p className="nums text-xs text-mute">{t("{length} in all", { length: secs(total) })}</p>
        </div>
        {history.error}
        {chosen && selectedVersion !== p.version ? (
          <div role="status" className="mt-3 flex flex-wrap items-center gap-2 text-sm">
            <p>{t("The video changed. Check the latest clip before editing.")}</p>
            <Button size="sm" onClick={() => select(clip ?? null)}>
              {clip ? t("Show latest clip") : t("Dismiss")}
            </Button>
          </div>
        ) : clip ? (
          <ClipTools
            key={JSON.stringify([p.version, clip.id])}
            scope={scope}
            ref={toolRef}
            at={at}
            p={p}
            c={clip}
            media={media}
            busy={history.busy || !!pending}
            change={history.change}
          />
        ) : (
          <p className="mt-3 text-sm text-fg2">{t("Choose a clip to change it.")}</p>
        )}
      </Section>
      <Captions key={scope} p={p} tl={tl} edit={editCaptions ? correct : undefined} />
    </>
  );
}

function Captions({ p, tl, edit }: { p: ContentProject; tl: Timeline; edit?: (index?: number) => void }) {
  const can = useCan();
  const [text, setText] = useState("");
  const [sourceVersion, base] = useState(p.version);
  const stale = !!text && sourceVersion !== p.version;
  const [draw, setBurn] = useState<boolean>();
  const burn = draw ?? (tl.captions ? !!tl.captions.burn_in : true);
  const [file, setFile] = useState<{ text: string; name: string; version: number } | null>(null);
  const bring = useAction("content.captions_import", {
    quiet: true,
    onSuccess: () => {
      setText("");
      setBurn(undefined);
      toast({ title: t("Captions added"), tone: "done" });
    },
  });
  const give = useAction("content.captions_export", {
    quiet: true,
    onSuccess: (r, input) => setFile({ text: r.text, name: r.asset.name, version: input.expected_version! }),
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
                  onClick={() => give.mutate({ project_id: p.id, expected_version: p.version, format: f })}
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
            if (!stale && !bring.isPending && text.trim())
              bring.mutate({ project_id: p.id, expected_version: sourceVersion, text, burn_in: burn });
          }}
        >
          <Field
            label={t("Captions as SRT or VTT")}
            hint={t("Bringing in new captions replaces the ones there.")}
          >
            <Textarea
              value={text}
              rows={5}
              disabled={bring.isPending}
              onChange={(e) => {
                if (!text) {
                  base(p.version);
                  setBurn(burn);
                }
                setText(e.target.value);
              }}
            />
          </Field>
          <Checkbox
            label={t("Draw them into the picture")}
            checked={burn}
            disabled={bring.isPending}
            onChange={setBurn}
          />
          {stale && (
            <div role="alert" className="flex flex-col items-start gap-2 text-sm">
              <p>
                {t("Version {n} has changed. Your pasted captions are still here.", { n: sourceVersion })}
              </p>
              <Button
                size="sm"
                onClick={() => {
                  base(p.version);
                  bring.reset();
                }}
              >
                {t("Use these captions on version {n}", { n: p.version })}
              </Button>
            </div>
          )}
          {!stale && bring.error && <ErrorNote error={bring.error} />}
          <div>
            <Button
              type="submit"
              busy={bring.isPending}
              disabled={stale}
              why={!text.trim() && t("Paste the captions first")}
            >
              {t("Add the captions")}
            </Button>
          </div>
        </form>
      )}
    </Section>
  );
}
