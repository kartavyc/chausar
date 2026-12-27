import { ArrowDown, ArrowUp, Check, Play, Plus, Scissors, Square, X } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import type { Asset, Cue } from "@/contracts";
import { asError, EngineError, useCall, useCurrentServer, useOp, useWorkspace } from "@/engine";
import { t } from "@/i18n";
import {
  Button,
  Checkbox,
  confirm,
  Dialog,
  ErrorNote,
  Field,
  IconButton,
  Input,
  SearchField,
  Segmented,
  Textarea,
  bytes,
  Waiting,
} from "@/kit";
import { useCan } from "@/shell/role";
import { go } from "@/shell/router";
import { Player } from "./assets";
import { Pick, TOPICS } from "./common";
import { SpeechSource } from "./word-source";
import { type FrameShape, MAX_TEXT, MAX_SELECTED, sequence, stamp } from "./word-sequence";

export function WordCut({ asset, onClose }: { asset?: Asset; onClose: () => void }) {
  const me = useOp("people.me", {}).data;
  const key = [useCurrentServer().id, useWorkspace().id, me?.device_id, me?.role].join("/");
  const can = useCan();
  if (!can("content.project_save") || !can("content.asset_get")) return null;
  return <Session key={key} initial={asset} onClose={onClose} />;
}

function Session({ initial, onClose }: { initial?: Asset; onClose: () => void }) {
  const [id, set] = useState(initial?.id ?? "");
  // Hold the chosen source steady through library updates. Check it again immediately before saving.
  const [pinned, pin] = useState<Asset>();
  const source = useOp("content.asset_get", { id }, { topics: TOPICS, enabled: !!id && !pinned });
  const asset = source.data?.asset;
  if (!pinned && asset?.id === id && asset.kind === "video" && asset.state === "active" && asset.duration_ms)
    pin(asset);
  if (pinned)
    return (
      <Editor
        asset={pinned}
        close={onClose}
        change={() => {
          pin(undefined);
          set("");
        }}
      />
    );
  return (
    <Dialog
      open
      onOpenChange={(o) => !o && onClose()}
      width="lg"
      title={t("Cut from words")}
      about={t(
        "Pick one recording. Adding files saves them to this workspace’s library. Choose the lines to keep and put your best moment first.",
      )}
      actions={
        <Button kind="ghost" onClick={onClose}>
          {t("Cancel")}
        </Button>
      }
    >
      <div className="space-y-3">
        {id &&
          (source.error ? (
            <ErrorNote error={source.error} />
          ) : !asset ? (
            <Waiting />
          ) : (
            <p role="status" className="text-sm text-fg2">
              {asset.state !== "active"
                ? t("Choose an active recording.")
                : asset.meta.analysis_error || t("Reading the length of {name}", { name: asset.name })}
            </p>
          ))}
        <Pick
          kind="video"
          chosen={id ? [id] : []}
          one
          library
          onChange={(v) => set(v[0] ?? "")}
          label={t("Video clips")}
        />
      </div>
    </Dialog>
  );
}

/** Play selected passages against the recording. The saved video player checks the rendered layout. */
function useListen() {
  const ref = useRef<HTMLVideoElement>(null);
  const [active, set] = useState<Cue>();
  const [ready, load] = useState(false);
  const [error, fail] = useState(false);
  const frame = useRef(0);
  useEffect(
    () => () => {
      cancelAnimationFrame(frame.current);
    },
    [],
  );
  function stop() {
    cancelAnimationFrame(frame.current);
    ref.current?.pause();
    set(undefined);
  }
  function play(cues: Cue[]) {
    stop();
    fail(false);
    const video = ref.current;
    if (!video || !ready) return;
    let pos = 0;
    function start() {
      const cue = cues[pos];
      if (!video || !cue || video !== ref.current) return;
      video.currentTime = cue.start_ms / 1000;
      set(cue);
      void video.play().catch((e) => {
        if (e.name !== "AbortError") {
          stop();
          fail(true);
        }
      });
      function next() {
        if (!video || !cue || video !== ref.current) return;
        if (video.ended || video.currentTime * 1000 >= cue.end_ms) {
          if (++pos < cues.length) start();
          else stop();
        } else if (video.paused) set(undefined);
        else frame.current = requestAnimationFrame(next);
      }
      frame.current = requestAnimationFrame(next);
    }
    start();
  }
  return { ref, ready, load, active, play, stop, error };
}

function Editor({ asset, close, change }: { asset: Asset; close: () => void; change: () => void }) {
  const can = useCan();
  const call = useCall();
  const [lines, fill] = useState<Cue[]>([]);
  const [raw, paste] = useState("");
  const [order, choose] = useState<number[]>([]);
  const [tab, setTab] = useState<"source" | "cut">("source");
  const [words, search] = useState("");
  const [limit, more] = useState(60);
  const [burn, burnIn] = useState(true);
  const [shape, size] = useState<FrameShape>("portrait");
  const [title, name] = useState(t("{name} · Highlights", { name: asset.name.replace(/\.[^.]+$/, "") }));
  const audio = useListen();
  const [preview, show] = useState(asset.size <= 32 * 1024 * 1024);
  const [busy, saving] = useState(false);
  const [failure, setFailure] = useState<unknown>();
  const ctl = useRef<AbortController | null>(null);
  useEffect(() => () => ctl.current?.abort(), []);
  const ready = !!lines.length;
  const body = sequence(asset, lines, order, shape, burn);
  const total = order.reduce((sum, i) => sum + lines[i]!.end_ms - lines[i]!.start_ms, 0);
  const query = words.trim().toLowerCase();
  const matches =
    tab === "cut"
      ? order
      : lines.map((_, i) => i).filter((i) => lines[i]!.text.toLowerCase().includes(query));
  const selected = order.map((i) => lines[i]!);
  function select(next: number[]) {
    audio.stop();
    choose(next);
    if (!next.length) setTab("source");
  }
  function move(index: number, direction: number) {
    const next = order.slice();
    const removed = next.splice(index, 1)[0]!;
    next.splice(index + direction, 0, removed);
    select(next);
  }
  async function leave(f: () => void) {
    if (busy) return;
    audio.stop();
    if (
      (raw.trim() || ready) &&
      !(await confirm({
        title: t("Discard this cut?"),
        about: t("Your recording stays in the library. These words and cuts will be lost."),
        action: t("Discard"),
        danger: true,
      }))
    )
      return;
    f();
  }
  async function save() {
    if (!body || !title.trim() || busy) return;
    audio.stop();
    saving(true);
    setFailure(undefined);
    const abort = (ctl.current = new AbortController());
    try {
      const { asset: current } = await call("content.asset_get", { id: asset.id }, abort.signal);
      if (abort.signal.aborted) return;
      if (
        current.state !== "active" ||
        current.sha256 !== asset.sha256 ||
        current.duration_ms !== asset.duration_ms ||
        current.kind !== "video"
      ) {
        setFailure(
          new EngineError({ code: "conflict", message: t("The recording changed. Choose the video again.") }),
        );
        return;
      }
      const p = await call(
        "content.project_save",
        { kind: "video", title: title.trim(), body },
        abort.signal,
      );
      if (!abort.signal.aborted) {
        close();
        go("/content/projects/" + p.id);
      }
    } catch (error) {
      setFailure(error);
    } finally {
      saving(false);
    }
  }
  return (
    <Dialog
      open
      title={t("Cut from words")}
      width="lg"
      onOpenChange={(o) => !o && void leave(close)}
      actions={
        <>
          <Button kind="ghost" onClick={() => void leave(close)} disabled={busy}>
            {t("Cancel")}
          </Button>
          {ready && (
            <Button
              kind="primary"
              busy={busy}
              icon={Scissors}
              why={
                !order.length
                  ? t("Choose at least one line.")
                  : !body
                    ? t("Give each selected line a caption.")
                    : !title.trim() && t("Give it a name first")
              }
              onClick={() => void save()}
            >
              {t("Save new video")}
            </Button>
          )}
        </>
      }
    >
      <fieldset disabled={busy} className="min-w-0 space-y-3">
        <div className="flex items-center gap-2 text-sm">
          <span className="min-w-0 flex-1 truncate font-medium" title={asset.name}>
            {asset.name}
          </span>
          <span className="nums text-xs text-mute">{stamp(asset.duration_ms!)}</span>
          <Button size="sm" kind="ghost" onClick={() => void leave(change)}>
            {t("Change video")}
          </Button>
        </div>
        <div className="grid min-w-0 items-start gap-4 sm:grid-cols-[minmax(0,2fr)_minmax(0,3fr)]">
          <div className="flex min-w-0 flex-col gap-2">
            {can("content.asset_link") &&
              (preview ? (
                <div className="overflow-hidden rounded-lg bg-inner [&_video]:max-h-[17vh] sm:[&_video]:max-h-[22vh] [&_video]:bg-black">
                  <Player asset={asset} videoRef={audio.ref} onReady={() => audio.load(true)} />
                </div>
              ) : (
                <Button size="sm" onClick={() => show(true)}>
                  {t("Load preview · {size}", { size: bytes(asset.size) })}
                </Button>
              ))}
            {audio.error && <p className="text-sm text-fail">{t("Could not play this line.")}</p>}
            {ready && (
              <div className="space-y-1.5 rounded-lg bg-inner p-2">
                <div className="flex flex-wrap justify-between gap-1 text-sm font-medium">
                  <span>{t("Lines kept · {count}", { count: order.length })}</span>
                  <span className="nums">{stamp(total)}</span>
                </div>
                {order.length > 0 && (
                  <div className="flex h-2 overflow-hidden rounded-full bg-line" aria-hidden>
                    {selected.map((q, i) => (
                      <span
                        key={order[i]}
                        className={
                          "border-r border-inner bg-accent " +
                          (audio.active === q ? "" : i % 2 ? "opacity-50" : "opacity-80")
                        }
                        style={{ flex: q.end_ms - q.start_ms }}
                      />
                    ))}
                  </div>
                )}
                {audio.ready &&
                  (audio.active ? (
                    <Button size="sm" icon={Square} onClick={audio.stop}>
                      {t("Stop preview")}
                    </Button>
                  ) : (
                    <Button
                      size="sm"
                      icon={Play}
                      disabled={!order.length}
                      onClick={() => audio.play(selected)}
                    >
                      {t("Play selections")}
                    </Button>
                  ))}
                {audio.active && <p className="text-sm wrap-anywhere">{audio.active.text}</p>}
                <p className="text-xs text-fg2">
                  {t("Plays the original footage. Check framing and captions after saving.")}
                </p>
              </div>
            )}
          </div>
          {!ready ? (
            <SpeechSource asset={asset} raw={raw} paste={paste} accept={fill} />
          ) : (
            <div className="min-w-0 space-y-2">
              <Segmented<"source" | "cut">
                label={t("Editing view")}
                value={tab}
                onChange={setTab}
                className="max-w-full"
                options={[
                  { value: "source", label: t("Transcript") },
                  { value: "cut", label: t("Edit order and words") },
                ]}
              />
              {tab === "source" ? (
                <SearchField
                  placeholder={t("Find a line")}
                  aria-label={t("Find a line")}
                  value={words}
                  onChange={(e) => {
                    search(e);
                    more(60);
                  }}
                />
              ) : (
                <p className="text-sm text-fg2">
                  {t("Move the best line first. Changing words only changes the captions.")}
                </p>
              )}
              {tab === "cut" && !order.length && (
                <p className="text-sm text-mute">{t("Choose lines in Transcript first.")}</p>
              )}
              {tab === "source" && !matches.length && (
                <p className="text-sm text-mute">{t("No matching lines.")}</p>
              )}
              {order.length === MAX_SELECTED && (
                <p role="status" className="text-xs text-fg2">
                  {t("Keep up to {count} lines in a short cut.", { count: MAX_SELECTED })}
                </p>
              )}
              <ol
                key={tab + words}
                aria-label={tab === "cut" ? t("Cut order") : t("Transcript")}
                className="max-h-[31vh] sm:max-h-[36vh] divide-y divide-line overflow-y-auto rounded-lg border border-line"
              >
                {matches.slice(0, limit).map((id, i) => {
                  const q = lines[id]!;
                  const rank = order.indexOf(id);
                  const chosen = rank >= 0;
                  const label = { n: id + 1 };
                  return (
                    <li
                      key={id}
                      className={
                        "space-y-1 p-2 " +
                        (audio.active === q ? "bg-accent-soft" : chosen && tab === "source" ? "bg-inner" : "")
                      }
                    >
                      <div className="flex items-center gap-1">
                        {audio.ready && (
                          <IconButton
                            size="sm"
                            icon={audio.active === q ? Square : Play}
                            label={audio.active === q ? t("Stop preview") : t("Play line {n}", label)}
                            onClick={() => (audio.active === q ? audio.stop() : audio.play([q]))}
                          />
                        )}
                        <span className="nums min-w-0 flex-1 text-xs text-fg2">
                          {stamp(q.start_ms)} – {stamp(q.end_ms)}
                        </span>
                        {tab === "source" ? (
                          <Button
                            size="sm"
                            kind={chosen ? "plain" : "ghost"}
                            icon={chosen ? Check : Plus}
                            aria-pressed={chosen}
                            aria-label={chosen ? t("Remove line {n}", label) : t("Keep line {n}", label)}
                            disabled={!chosen && order.length >= MAX_SELECTED}
                            onClick={() => select(chosen ? order.filter((v) => v !== id) : [...order, id])}
                          >
                            {chosen ? rank + 1 : t("Keep")}
                          </Button>
                        ) : (
                          <>
                            <IconButton
                              size="sm"
                              icon={ArrowUp}
                              label={t("Move line {n} earlier", label)}
                              disabled={i === 0}
                              onClick={() => move(i, -1)}
                            />
                            <IconButton
                              size="sm"
                              icon={ArrowDown}
                              label={t("Move line {n} later", label)}
                              disabled={i === order.length - 1}
                              onClick={() => move(i, 1)}
                            />
                            <IconButton
                              size="sm"
                              icon={X}
                              label={t("Remove line {n}", label)}
                              onClick={() => select(order.filter((v) => v !== id))}
                            />
                          </>
                        )}
                      </div>
                      {tab === "source" ? (
                        <p className="px-1 text-sm wrap-anywhere">{q.text}</p>
                      ) : (
                        <Textarea
                          aria-label={t("Caption {n}", { n: i + 1 })}
                          maxLength={MAX_TEXT}
                          rows={2}
                          value={q.text}
                          onChange={(e) => {
                            audio.stop();
                            fill(lines.map((v, k) => (k === id ? { ...q, text: e.target.value } : v)));
                          }}
                        />
                      )}
                    </li>
                  );
                })}
              </ol>
              {matches.length > limit && (
                <Button size="sm" onClick={() => more(limit + 60)}>
                  {t("Show more lines")}
                </Button>
              )}
            </div>
          )}
        </div>
        {ready && (
          <div className="space-y-2">
            <div className="flex flex-wrap items-end gap-2">
              <div className="min-w-40 flex-1">
                {" "}
                <Field label={t("Name")}>
                  <Input value={title} maxLength={200} onChange={(e) => name(e.target.value)} />
                </Field>
              </div>
              <Segmented<FrameShape>
                label={t("Size")}
                value={shape}
                onChange={size}
                options={[
                  { value: "portrait", label: "9:16" },
                  { value: "square", label: "1:1" },
                  { value: "landscape", label: "16:9" },
                ]}
              />
              <div className="flex min-h-8 items-center">
                <Checkbox checked={burn} onChange={burnIn} label={t("Show captions on the video")} />
              </div>
            </div>
            <p className="text-xs text-fg2">
              {t("Saves a new project in this workspace. The original stays unchanged. Nothing is posted.")}
            </p>
          </div>
        )}
        {failure != null && <ErrorNote error={asError(failure)} />}
      </fieldset>
    </Dialog>
  );
}
