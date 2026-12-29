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
import type { Clip, ContentProject } from "@/contracts";
import { useAction, useOp, useWorkspace, useCurrentServer } from "@/engine";
import { t } from "@/i18n";
import { Button, ErrorNote, Section } from "@/kit";
import { useCan } from "@/shell/role";
import { TOPICS } from "./common";
import { EffectEditor, EffectTools, type Effect } from "./video-effects";
import { VideoBrief } from "./video-brief-dialog";
import { DraftPlayer } from "./video-draft";
import { ExportReview } from "./video-export";
import { ClipTools } from "./clip-edit";
import { ClipFinder, ClipStrip } from "./clip-finder";
import { useDraftId } from "./draft";
import { Captions } from "./video-captions";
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
  const draftKey = useDraftId("captions/" + scope);
  const [caption, show] = useState<CaptionSession>();
  const [pauseCut, setPauseCut] = useState<PauseCutSession>();
  const cues = tl.captions?.cues ?? [];
  const knownLength = clips.every(
    (c) => !c.asset_id || c.duration_ms != null || c.out_ms != null || !!media.get(c.asset_id)?.duration_ms,
  );
  const editCaptions =
    !!draftKey &&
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
    if (!draftKey) return;
    const next = cues.findIndex((q) => q.end_ms > at);
    const index = row ?? (next >= 0 ? next : Math.max(0, cues.length - 1));
    const q = cues[index];
    const cursor = q && (row !== undefined || at < q.start_ms || at >= q.end_ms) ? q.start_ms : at;
    seek.current?.(cursor);
    show({ project: p, scope, key, draftKey, index, at: cursor, total, limit });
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
        <div className="flex flex-wrap items-center gap-2">
          {!pending && !history.busy && (
            <ExportReview
              id={p.id}
              version={p.version}
              editor={{
                pause: () => seek.current?.(at),
                caption: editCaptions ? correct : undefined,
                title:
                  knownLength &&
                  me &&
                  me.role !== "viewer" &&
                  p.state !== "archived" &&
                  can("content.timeline_edit")
                    ? (line) => {
                        const at = line?.start_ms ?? 0;
                        seek.current?.(at);
                        setEffect({
                          scope,
                          key,
                          kind: "text",
                          track: line?.track,
                          source: line?.clip,
                          at,
                          opening: !line,
                        });
                      }
                    : undefined,
              }}
            />
          )}
          {editCaptions && (
            <Button size="sm" icon={CaptionIcon} onClick={() => correct()}>
              {cues.length ? t("Edit captions") : t("Write captions")}
            </Button>
          )}
        </div>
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
          saved={(cursor, result) => {
            history.record(result, caption.project.version);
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
          saved={(id, cursor, result, fromVersion) => {
            history.record(result, fromVersion);
            setEffect(null);
            setChosen(id);
            selectedOn(result.version);
            setAt(cursor);
          }}
        />
      )}

      <Section
        title={t("Timeline")}
        aside={
          can("content.timeline_edit") && (
            <div className="flex flex-wrap items-center gap-2">
              {me &&
                me.role !== "viewer" &&
                p.state !== "archived" &&
                can("content.project_get") &&
                can("content.project_save") &&
                can("content.asset_get") && (
                  <VideoBrief
                    editor={me}
                    p={p}
                    media={media}
                    at={at}
                    total={total}
                    busy={!!pending || history.busy}
                    seek={(ms) => seek.current?.(ms)}
                  />
                )}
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
      <Captions key={scope} p={p} tl={tl} saved={history.record} edit={editCaptions ? correct : undefined} />
    </>
  );
}
