/** Choosing, ordering and previewing source media and the exported video. */
import { ArrowUp, ArrowDown, Play, X } from "lucide-react";
import { useState, type RefObject } from "react";
import type { Asset, Clip, ContentProject } from "@/contracts";
import { useAction, useOp } from "@/engine";
import { t } from "@/i18n";
import { Button, Checkbox, Dialog, ErrorNote, Field, Input, IconButton, Segmented, Select } from "@/kit";
import { go } from "@/shell/router";
import { useCan } from "@/shell/role";
import { Player } from "./assets";
import { Pick, Thumb, TOPICS } from "./common";
import { type Edit, type Timeline, secs, useMedia, finish } from "./video-time";

type Source = "image" | "video" | "voiceover" | "music";

function ChooseMedia({
  kind,
  change,
  ids,
  choose,
  one = false,
}: {
  kind: Source;
  change: (v: Source) => void;
  ids: string[];
  choose: (ids: string[]) => void;
  one?: boolean;
}) {
  return (
    <div className="flex flex-col gap-3">
      <Segmented<Source>
        value={kind}
        onChange={change}
        label={t("Media")}
        className="self-start max-w-full flex-wrap h-auto! min-h-8"
        options={[
          { value: "image", label: t("Photos") },
          { value: "video", label: t("Video") },
          { value: "voiceover", label: t("Narration") },
          { value: "music", label: t("Music") },
        ]}
      />
      <Pick
        key={kind}
        library
        kind={kind === "music" || kind === "voiceover" ? "audio" : kind}
        chosen={ids}
        one={one || kind === "voiceover" || kind === "music"}
        onChange={choose}
        label={
          kind === "image"
            ? t("Pictures and designs")
            : kind === "video"
              ? t("Video clips")
              : kind === "voiceover"
                ? t("Choose a recorded voice")
                : t("Choose background music")
        }
      />
    </div>
  );
}

function Watch({ asset, full = false }: { asset: Asset; full?: boolean }) {
  const [open, setOpen] = useState(false);
  const can = useCan();
  if (!can("content.asset_link") || (asset.kind !== "audio" && asset.kind !== "video")) return null;
  return (
    <>
      {full ? (
        <Button size="sm" icon={Play} onClick={() => setOpen(true)}>
          {t("Play exported video")}
        </Button>
      ) : (
        <IconButton
          icon={Play}
          label={t("Preview {name}", { name: asset.name })}
          size="sm"
          onClick={() => setOpen(true)}
        />
      )}
      {open && (
        <Dialog open onOpenChange={setOpen} title={asset.name}>
          <Player key={asset.id} asset={asset} />
        </Dialog>
      )}
    </>
  );
}

export function LatestExport({ p }: { p: ContentProject }) {
  const can = useCan();
  const files = useOp(
    "content.renders",
    { id: p.id },
    { topics: TOPICS, enabled: can("content.asset_link") },
  );
  const id = files.data?.find(
    (f) => f.project_version === p.version && f.format === "mp4" && f.state === "done" && f.asset_id,
  )?.asset_id;
  const asset = useOp("content.asset_get", { id: id ?? "" }, { topics: TOPICS, enabled: !!id });
  return asset.data ? (
    <div>
      <Watch key={id} asset={asset.data.asset} full />
    </div>
  ) : null;
}

function Sequence({
  ids,
  media,
  onChange,
  voice,
  music,
  clear,
}: {
  ids: string[];
  media: Map<string, Asset>;
  onChange: (ids: string[]) => void;
  voice?: string;
  music?: string;
  clear: (s: Source) => void;
}) {
  const move = (from: number, to: number) => {
    const next = ids.slice();
    next.splice(to, 0, ...next.splice(from, 1));
    onChange(next);
  };
  return (
    <ol aria-label={t("Clip order")} className="divide-y divide-line rounded-lg border border-line bg-inner">
      {[...ids, ...(voice ? [voice] : []), ...(music ? [music] : [])].map((id, i) => {
        const asset = media.get(id);
        const name = asset?.name ?? t("Reading file");
        const audio = i >= ids.length;
        const isVoice = voice && i === ids.length;
        return (
          <li key={i + "-" + id} className="flex items-center gap-2 p-2">
            <span className="text-xs text-fg2">
              {audio ? (isVoice ? t("Narration") : t("Music")) : i + 1}
            </span>
            {asset && !audio && <Thumb asset={asset} small />}
            <span className="min-w-0 flex-1 truncate text-sm" title={name}>
              {name}
            </span>
            {asset?.duration_ms != null && (
              <span className="nums text-xs text-mute">{secs(asset.duration_ms)}</span>
            )}
            {asset && <Watch asset={asset} />}
            {!audio && (
              <>
                <IconButton
                  label={t("Move {name} earlier", { name })}
                  icon={ArrowUp}
                  size="sm"
                  disabled={i === 0}
                  onClick={() => move(i, i - 1)}
                />
                <IconButton
                  label={t("Move {name} later", { name })}
                  icon={ArrowDown}
                  size="sm"
                  disabled={i === ids.length - 1}
                  onClick={() => move(i, i + 1)}
                />
              </>
            )}
            <IconButton
              label={t("Remove {name}", { name })}
              icon={X}
              size="sm"
              onClick={() =>
                audio
                  ? clear(isVoice ? "voiceover" : "music")
                  : onChange(ids.filter((_, index) => index !== i))
              }
            />
          </li>
        );
      })}
    </ol>
  );
}
export function AddClip({
  p,
  tl,
  media,
  onClose,
}: {
  p: ContentProject;
  tl: Timeline;
  media: Map<string, Asset>;
  onClose: () => void;
}) {
  const [kind, setKind] = useState<Source>("video");
  const [ids, setIds] = useState<string[]>([]);
  const [seconds, setSeconds] = useState("3");
  const picked = useMedia(ids).get(ids[0] ?? "");
  const trackKind = kind === "image" ? "video" : kind;
  const track = tl.tracks.find((tr) => tr.kind === trackKind);
  const start = Math.max(0, ...(track?.clips ?? []).map((c) => finish(c, media)));
  const save = useAction("content.timeline_edit", { quiet: true, onSuccess: onClose });
  const append = () => {
    if (!picked) return;
    const tid = track?.id ?? crypto.randomUUID();
    const clip: Clip = { id: crypto.randomUUID(), asset_id: picked.id, start_ms: start };
    if (kind === "image") clip.duration_ms = Math.round(Number(seconds) * 1000);
    const edits: Edit[] = [{ edit: "add", kind: trackKind, track_id: tid, clip }];
    if (!track && kind === "music") edits.push({ edit: "volume", track_id: tid, volume: 0.6 });
    save.mutate({ project_id: p.id, version: p.version, edits });
  };
  return (
    <Dialog
      open
      onOpenChange={(o) => !o && onClose()}
      title={t("Add a clip")}
      width="lg"
      actions={
        <>
          <Button kind="ghost" onClick={onClose}>
            {t("Cancel")}
          </Button>
          <Button
            kind="primary"
            busy={save.isPending}
            onClick={append}
            why={
              !picked
                ? t("Choose a file first")
                : kind === "image"
                  ? secondsError(seconds)
                  : mediaError(picked)
            }
          >
            {t("Add at {time}", { time: secs(start) })}
          </Button>
        </>
      }
    >
      <div className="flex flex-col gap-4">
        <ChooseMedia
          kind={kind}
          change={(next) => {
            setKind(next);
            setIds([]);
          }}
          ids={ids}
          choose={setIds}
          one
        />
        {kind === "image" && <Duration value={seconds} set={setSeconds} />}
        {save.error && <ErrorNote error={save.error} />}
      </div>
    </Dialog>
  );
}

function secondsError(s: string) {
  return Number(s) >= 0.5 && Number(s) <= 60 ? undefined : t("Use 0.5 to 60 seconds per picture.");
}
function mediaError(asset: Asset) {
  if (asset.state !== "active") return t("Restore the original in the library first.");
  if (asset.kind === "image" || asset.duration_ms) return;
  return asset.meta.analysis_error || t("Reading the length of {name}", { name: asset.name });
}
function Duration({ value, set }: { value: string; set: (v: string) => void }) {
  return (
    <Field label={t("Seconds for each picture")}>
      <Input
        type="number"
        min={0.5}
        max={60}
        step={0.1}
        value={value}
        onChange={(e) => set(e.target.value)}
      />
    </Field>
  );
}

export function VideoForm({
  onClose,
  returnTo,
  initial,
}: {
  initial?: Asset;
  onClose: () => void;
  returnTo?: RefObject<HTMLElement | null>;
}) {
  const presets = useOp("content.presets", {}, { topics: TOPICS });
  const [title, setTitle] = useState(initial?.name.replace(/\.[^.]+$/, "") ?? "");
  const [preset, setPreset] = useState(() => {
    const ratio = initial?.width && initial.height ? initial.width / initial.height : 9 / 16;
    return ratio > 1.2
      ? "youtube"
      : ratio >= 0.9
        ? "instagram_square"
        : ratio >= 0.7
          ? "instagram_portrait"
          : "instagram_story";
  });
  const [pics, setPics] = useState<string[]>(initial ? [initial.id] : []);
  const [kind, setKind] = useState<Source>(initial ? "video" : "image");
  const [voice, setVoice] = useState<string[]>([]);
  const [music, setMusic] = useState<string[]>([]);
  const ids = [...pics, ...voice, ...music];
  const media = useMedia(ids);
  const hasPics = pics.some((id) => media.get(id)?.kind === "image");
  const error = [...media.values()].map(mediaError).find(Boolean);
  const fadeMs = Math.min(400, ...pics.map((id) => Math.floor((media.get(id)?.duration_ms ?? 1000) / 2)));
  const [each, setEach] = useState("3");
  const [fade, setFade] = useState(true);
  const make = useAction("content.video_create", {
    quiet: true,
    onSuccess: (p) => {
      onClose();
      go(`/content/projects/${p.id}`);
    },
  });
  return (
    <Dialog
      returnTo={returnTo}
      open
      onOpenChange={(o) => !o && onClose()}
      title={t("New video")}
      width="lg"
      actions={
        <>
          <Button kind="ghost" onClick={onClose}>
            {t("Cancel")}
          </Button>
          <Button
            kind="primary"
            busy={make.isPending}
            why={
              !title.trim()
                ? t("Give it a name first")
                : !pics.length
                  ? t("Choose a photo or video first")
                  : ids.some((id) => !media.has(id))
                    ? t("Reading file")
                    : (error ?? (hasPics ? secondsError(each) : undefined))
            }
            onClick={() =>
              make.mutate({
                title: title.trim(),
                preset,
                asset_ids: pics,
                seconds_per_picture: hasPics ? Number(each) : 3,
                crossfade_ms: fade ? fadeMs : 0,
                voiceover_asset_id: voice[0],
                music_asset_id: music[0],
              })
            }
          >
            {t("Make the video")}
          </Button>
        </>
      }
    >
      <div className="flex flex-col gap-4">
        {initial && (
          <p className="text-sm text-fg2">
            {t("Edits go into a new project. The original file stays in your library.")}
          </p>
        )}
        <Field label={t("Name")}>
          <Input value={title} onChange={(e) => setTitle(e.target.value)} />
        </Field>
        <div className="grid gap-4 sm:grid-cols-2">
          <Field label={t("Size")}>
            <Select
              value={preset}
              onChange={setPreset}
              options={(presets.data ?? [])
                .filter((x) => x.media !== "image")
                .map((x) => ({ value: x.id, label: `${x.title} · ${x.width} × ${x.height}` }))}
            />
          </Field>
          {hasPics && <Duration value={each} set={setEach} />}
        </div>
        {ids.length > 0 && (
          <Sequence
            ids={pics}
            media={media}
            onChange={setPics}
            voice={voice[0]}
            music={music[0]}
            clear={(s) => (s === "voiceover" ? setVoice([]) : setMusic([]))}
          />
        )}
        {pics.length > 1 && (
          <Checkbox label={t("Fade from one to the next")} checked={fade} onChange={setFade} />
        )}
        {voice.length > 0 && music.length > 0 && (
          <p className="text-sm text-fg2">{t("Music gets quieter during narration.")}</p>
        )}
        <ChooseMedia
          kind={kind}
          change={setKind}
          ids={kind === "voiceover" ? voice : kind === "music" ? music : pics}
          choose={kind === "voiceover" ? setVoice : kind === "music" ? setMusic : setPics}
        />
        {make.error && <ErrorNote error={make.error} />}
      </div>
    </Dialog>
  );
}
