/**
 * Interactive review dialog for trimming long pauses between timed captions.
 * Lets the editor preview each pause against the saved draft, choose which pauses to cut,
 * inspect every shifted caption time, and save atomically as a new undoable version.
 */
import { Play, Scissors } from "lucide-react";
import { useMemo, useRef, useState } from "react";
import type { Asset, ContentProject } from "@/contracts";
import { useAction } from "@/engine";
import { t, tn } from "@/i18n";
import { Button, Checkbox, Dialog, ErrorNote, Field, IconButton, Segmented, Select } from "@/kit";
import {
  DEFAULT_MIN_PAUSE_MS,
  DEFAULT_PAD_MS,
  type PauseCandidate,
  applyPausePlan,
  defaultSpeechTrack,
  planPauseCut,
  speechTracks,
} from "./pause-cut";
import { DraftPlayer } from "./video-draft";
import { type Timeline, TRACK, secs } from "./video-time";
import { stamp } from "./word-sequence";

export type PauseCutSession = {
  key: string;
  scope: string;
  project: ContentProject;
  at: number;
  total: number;
};

const MIN_PAUSE_CHOICES = [400, 600, 800, 1000, 1500, 2000, 3000];
const PAD_CHOICES = [0, 80, 120, 200, 300];

function padLabel(ms: number): string {
  if (ms === 0) return t("No margin");
  return `${(ms / 1000).toFixed(ms % 100 === 0 ? 1 : 2)} s`;
}

function pauseKindLabel(kind: PauseCandidate["kind"]): string {
  if (kind === "leading") return t("Before first line");
  if (kind === "trailing") return t("After last line");
  return t("Between lines");
}

function pauseContext(pause: PauseCandidate): string {
  if (pause.before_text && pause.after_text) return `${pause.before_text} → ${pause.after_text}`;
  if (pause.after_text) return t("Before: {text}", { text: pause.after_text });
  if (pause.before_text) return t("After: {text}", { text: pause.before_text });
  return "";
}

function CutStrip({ total, cuts, at }: { total: number; cuts: readonly PauseCandidate[]; at: number }) {
  if (total <= 0) return null;
  return (
    <div className="relative h-2.5 overflow-hidden rounded-full bg-accent/70" aria-hidden>
      {cuts.map((cut) => {
        const left = (cut.cut_start_ms / total) * 100;
        const width = ((cut.cut_end_ms - cut.cut_start_ms) / total) * 100;
        return (
          <span
            key={cut.id}
            className="absolute inset-y-0 bg-fail/75"
            style={{ left: `${left}%`, width: `${Math.max(width, 0.8)}%` }}
          />
        );
      })}
      <span
        className="absolute inset-y-0 w-0.5 bg-fg"
        style={{ left: `min(${(at / total) * 100}%, calc(100% - 2px))` }}
      />
    </div>
  );
}

export function PauseCutDialog({
  session,
  media,
  stale,
  muted,
  mute,
  close,
  saved,
}: {
  session: PauseCutSession;
  media: Map<string, Asset>;
  stale: boolean;
  muted: boolean;
  mute: (value: boolean) => void;
  close: () => void;
  saved: (project: ContentProject, fromVersion: number, cursor: number) => void;
}) {
  const { project: p, total } = session;
  const tl = p.body as Timeline;
  const tracks = useMemo(() => speechTracks(tl), [tl]);
  const initialTrack = useMemo(
    () => defaultSpeechTrack(tl, media)?.id ?? tracks[0]?.id ?? "",
    [tl, media, tracks],
  );

  const [trackId, setTrackId] = useState(initialTrack);
  const [minPauseMs, setMinPauseMs] = useState(DEFAULT_MIN_PAUSE_MS);
  const [padMs, setPadMs] = useState(DEFAULT_PAD_MS);
  const [kept, setKept] = useState<Set<string>>(() => new Set());
  const [tab, setTab] = useState<"pauses" | "captions">("pauses");
  const [captionLimit, setCaptionLimit] = useState(20);
  const [at, setAt] = useState(session.at);
  const [inspected, setInspected] = useState<string | null>(null);
  const seek = useRef<(ms: number) => void>(null);
  const saving = useRef(false);

  const plan = useMemo(
    () => planPauseCut(tl, trackId, media, { minPauseMs, padMs }, kept),
    [tl, trackId, media, minPauseMs, padMs, kept],
  );

  const save = useAction("content.project_save", {
    quiet: true,
    onSuccess: (result) => {
      const nextCursor = plan ? Math.min(at, plan.afterMs) : 0;
      saved(result, p.version, nextCursor);
    },
  });

  const conflict = stale || save.error?.code === "conflict";
  const busy = save.isPending;
  const pauses = plan?.pauses ?? [];
  const cuttable = pauses.filter((item) => !item.blocked);
  const cuts = plan?.cuts ?? [];
  const canApply = !!plan && cuts.length > 0 && !conflict && !busy;

  const activePauseIndex = pauses.findIndex((item) => at >= item.gap_start_ms && at < item.gap_end_ms);
  const activePause = activePauseIndex >= 0 ? pauses[activePauseIndex] : undefined;
  const activeCue = tl.captions?.cues.find((q) => q.start_ms <= at && at < q.end_ms);

  function togglePause(id: string, cutIt: boolean) {
    setKept((prev) => {
      const next = new Set(prev);
      if (cutIt) next.delete(id);
      else next.add(id);
      return next;
    });
  }

  function previewPause(pause: PauseCandidate) {
    setInspected(pause.id);
    const jump = pause.kind === "leading" ? pause.cut_start_ms : Math.max(0, pause.cut_start_ms - 350);
    seek.current?.(jump);
  }

  function apply() {
    if (!canApply || !plan || saving.current) return;
    saving.current = true;
    seek.current?.(at);
    const note = tn(cuts.length, "Removed one long pause", "Removed {n} long pauses");
    save.mutate(
      {
        id: p.id,
        version: p.version,
        body: applyPausePlan(tl, plan),
        note,
      },
      {
        onSettled: () => {
          saving.current = false;
        },
      },
    );
  }

  return (
    <Dialog
      open
      width="lg"
      title={t("Trim long pauses")}
      onOpenChange={(open) => !open && !busy && close()}
      actions={
        <>
          <Button kind="ghost" disabled={busy} onClick={close}>
            {t("Cancel")}
          </Button>
          <Button
            kind="primary"
            icon={Scissors}
            busy={busy}
            disabled={conflict}
            why={!conflict && !cuts.length ? t("Choose at least one pause to cut.") : undefined}
            onClick={apply}
          >
            {cuts.length ? tn(cuts.length, "Cut one pause", "Cut {n} pauses") : t("Trim pauses")}
          </Button>
        </>
      }
    >
      <div className="grid min-w-0 gap-4 sm:grid-cols-2">
        <div className="min-w-0 space-y-3">
          {!conflict && (
            <DraftPlayer
              compact
              p={p}
              total={total}
              at={at}
              update={setAt}
              muted={muted}
              mute={mute}
              ref={seek}
            >
              <div className="rounded-lg bg-wash px-3 py-2 text-sm">
                {activePause ? (
                  <p className="nums font-medium text-accent-text">
                    {t("Pause {n} · {from} to {to}", {
                      n: activePauseIndex + 1,
                      from: stamp(activePause.cut_start_ms),
                      to: stamp(activePause.cut_end_ms),
                    })}
                  </p>
                ) : (
                  <p className="wrap-anywhere text-fg2">{activeCue?.text ?? t("No caption here")}</p>
                )}
              </div>
            </DraftPlayer>
          )}
          {conflict && (
            <p role="alert" className="rounded-lg bg-fail-soft p-3 text-sm">
              {t("This draft changed. Reopen the editor to use the latest version.")}
            </p>
          )}
          {plan && (
            <div className="space-y-2 rounded-lg border border-line bg-inner p-3 text-sm">
              <div className="flex flex-wrap items-baseline justify-between gap-2">
                <span className="nums font-medium">
                  {stamp(plan.beforeMs)} → {stamp(plan.afterMs)}
                </span>
                {plan.savedMs > 0 && (
                  <span className="nums text-xs font-medium text-accent-text">
                    {t("Trim {length} from this track", { length: secs(plan.savedMs) })}
                  </span>
                )}
              </div>
              <CutStrip total={plan.trackBeforeMs} cuts={cuts} at={at} />
              <p className="text-xs text-fg2">
                {t(
                  "Gaps between captions may still contain sound. Listen before cutting. You can undo the edit.",
                )}
              </p>
              {plan.hasOtherTracks && (
                <p className="text-xs text-fg2">
                  {t("Other tracks stay where they are. Check them after saving.")}
                </p>
              )}
            </div>
          )}
        </div>

        <fieldset disabled={busy || conflict} className="min-w-0 space-y-3">
          {tracks.length > 1 && (
            <Field label={t("Track")}>
              <Select
                value={trackId}
                onChange={(next) => {
                  setTrackId(next);
                  setKept(new Set());
                  setInspected(null);
                }}
                options={tracks.map((tr) => ({
                  value: tr.id,
                  label: tr.name || t(TRACK[tr.kind]),
                }))}
              />
            </Field>
          )}
          <div className="grid grid-cols-2 gap-2">
            <Field label={t("Shortest pause to cut")}>
              <Select
                value={String(minPauseMs)}
                onChange={(v) => {
                  setMinPauseMs(Number(v));
                  setKept(new Set());
                }}
                options={MIN_PAUSE_CHOICES.map((ms) => ({ value: String(ms), label: secs(ms) }))}
              />
            </Field>
            <Field label={t("Keep around words")}>
              <Select
                value={String(padMs)}
                onChange={(v) => setPadMs(Number(v))}
                options={PAD_CHOICES.map((ms) => ({ value: String(ms), label: padLabel(ms) }))}
              />
            </Field>
          </div>

          <Segmented<"pauses" | "captions">
            label={t("Review pauses")}
            value={tab}
            onChange={setTab}
            className="max-w-full"
            options={[
              { value: "pauses", label: t("Pauses ({count})", { count: pauses.length }) },
              {
                value: "captions",
                label: t("Caption times ({count})", { count: plan?.captionChanges.length ?? 0 }),
              },
            ]}
          />

          {tab === "pauses" ? (
            <>
              {cuttable.length > 0 && (
                <div className="flex flex-wrap items-center justify-between gap-2 text-xs text-fg2">
                  <span role="status">
                    {t("Cutting {selected} of {total}", { selected: cuts.length, total: cuttable.length })}
                  </span>
                  <div className="flex gap-1">
                    <Button
                      size="sm"
                      kind="ghost"
                      disabled={cuts.length === cuttable.length}
                      onClick={() => setKept(new Set())}
                    >
                      {t("Select all")}
                    </Button>
                    <Button
                      size="sm"
                      kind="ghost"
                      disabled={cuts.length === 0}
                      onClick={() => setKept(new Set(cuttable.map((item) => item.id)))}
                    >
                      {t("Keep all")}
                    </Button>
                  </div>
                </div>
              )}

              {pauses.length > 0 ? (
                <ol
                  aria-label={t("Long pauses")}
                  className="max-h-[34vh] divide-y divide-line overflow-y-auto rounded-lg border border-line"
                >
                  {pauses.map((pause, index) => {
                    const checked = !pause.blocked && !kept.has(pause.id);
                    const context = pauseContext(pause);
                    const highlighted = inspected === pause.id || activePause?.id === pause.id;
                    return (
                      <li
                        key={pause.id}
                        className={
                          "flex items-start gap-2 p-2.5 text-sm " + (highlighted ? "bg-accent-soft" : "")
                        }
                      >
                        <div className="pt-0.5">
                          <Checkbox
                            hideLabel
                            label={t("Cut pause {n}", { n: index + 1 })}
                            checked={checked}
                            disabled={!!pause.blocked}
                            onChange={(on) => togglePause(pause.id, on)}
                          />
                        </div>
                        <div className="min-w-0 flex-1 space-y-0.5">
                          <div className="flex flex-wrap items-baseline gap-x-2">
                            <span className="font-medium">{pauseKindLabel(pause.kind)}</span>
                            <span className="nums text-xs text-fg2">
                              {stamp(pause.cut_start_ms)} – {stamp(pause.cut_end_ms)} · {secs(pause.saved_ms)}
                            </span>
                          </div>
                          {context && <p className="text-xs text-fg2 wrap-anywhere">{context}</p>}
                          {pause.blocked && (
                            <p className="text-xs text-fail">
                              {pause.blocked === "transition"
                                ? t("Overlaps a transition, kept as is.")
                                : t("Overlaps another clip, kept as is.")}
                            </p>
                          )}
                        </div>
                        <IconButton
                          size="sm"
                          icon={Play}
                          label={t("Check pause {n}", { n: index + 1 })}
                          onClick={() => previewPause(pause)}
                        />
                      </li>
                    );
                  })}
                </ol>
              ) : (
                <p role="status" className="rounded-lg border border-line bg-inner p-3 text-sm text-fg2">
                  {t("No pauses longer than {length} were found. Try a shorter pause setting.", {
                    length: secs(minPauseMs),
                  })}
                </p>
              )}
            </>
          ) : plan && plan.captionChanges.length > 0 ? (
            <ol className="max-h-[34vh] divide-y divide-line overflow-y-auto rounded-lg border border-line text-sm">
              {plan.captionChanges.slice(0, captionLimit).map(({ line, before, after }) => (
                <li key={line} className="flex flex-col px-3 py-2">
                  <span className="wrap-anywhere">
                    {line} · {before.text}
                  </span>
                  <span className="nums flex flex-wrap gap-x-2 text-xs text-fg2">
                    <span>
                      {stamp(before.start_ms)} – {stamp(before.end_ms)}
                    </span>
                    <span>
                      → {stamp(after.start_ms)} – {stamp(after.end_ms)}
                    </span>
                  </span>
                </li>
              ))}
              {captionLimit < plan.captionChanges.length && (
                <li className="p-1">
                  <Button size="sm" kind="ghost" onClick={() => setCaptionLimit(captionLimit + 20)}>
                    {t("Show more")}
                  </Button>
                </li>
              )}
            </ol>
          ) : (
            <p role="status" className="rounded-lg border border-line bg-inner p-3 text-sm text-fg2">
              {t("No caption times will move.")}
            </p>
          )}
        </fieldset>
      </div>
      {save.error && !conflict && <ErrorNote error={save.error} />}
    </Dialog>
  );
}
