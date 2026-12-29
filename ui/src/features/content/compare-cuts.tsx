import { Download, Pause, Play, Volume2, X } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import type { Asset } from "@/contracts";
import { useCurrentServer, useOp, useWorkspace } from "@/engine";
import { t } from "@/i18n";
import { Button, Dialog, ErrorNote, Field, IconButton, Textarea, Waiting, confirm, cx } from "@/kit";
import { Player } from "./assets";
import { Pick, TOPICS } from "./common";
import { stamp } from "./word-sequence";

type Side = "A" | "B";
type Mark = { side: Side; time: number };
type Note = { side: Side; time: number; text: string };
type Pair = Record<Side, Asset>;
const sides = ["A", "B"] as const;

type CompareProps = { first: string; initialSecond?: string; close: () => void };
export function CompareCuts({ first, initialSecond, close }: CompareProps) {
  const me = useOp("people.me", {}).data;
  const key = [useCurrentServer().id, useWorkspace().id, me?.device_id, me?.role, first, initialSecond].join(
    "/",
  );
  return <Review key={key} first={first} initialSecond={initialSecond} close={close} />;
}

function Review({ first, initialSecond, close }: CompareProps) {
  const [second, choose] = useState(initialSecond ?? "");
  const left = useOp("content.asset_get", { id: first }, { topics: TOPICS });
  const right = useOp("content.asset_get", { id: second }, { topics: TOPICS, enabled: !!second });
  const a = left.data?.asset;
  const b = right.data?.asset;
  const error = left.error || (second && right.error);
  const gone = (v?: Asset) => v && (v.state !== "active" || v.kind !== "video");
  const [notes, change] = useState<Note[]>([]);
  const [draft, edit] = useState("");
  const [mark, at] = useState<Mark>();
  const section = useRef<HTMLDivElement>(null);
  const valid = !error && !gone(a) && !gone(b) && a?.id === first && b?.id === second && first !== second;
  const leave = async (back: boolean) => {
    for (const video of section.current?.querySelectorAll("video") ?? []) video.pause();
    if (
      (notes.length || draft.trim()) &&
      !(await confirm({
        title: t("Close this review?"),
        about: t("Your notes only live in this review. Download a copy before leaving."),
        action: t("Discard notes"),
        danger: true,
      }))
    )
      return;
    if (!back) return close();
    change([]);
    at(undefined);
    edit("");
    choose("");
  };
  return (
    <Dialog
      open
      title={t("Compare cuts")}
      width="lg"
      onOpenChange={(open) => !open && void leave(false)}
      actions={
        second && (
          <>
            {a && b && (notes.length > 0 || !!mark) && !error && (
              <Button
                icon={Download}
                onClick={() =>
                  saveNotes({ A: a, B: b }, mark ? [...notes, { ...mark, text: draft.trim() }] : notes)
                }
              >
                {t("Download notes")}
              </Button>
            )}
            <Button onClick={() => void leave(true)}>{t("Change second video")}</Button>
          </>
        )
      }
    >
      <div ref={section}>
        {error ? (
          <ErrorNote
            error={error}
            onRetry={() => {
              void left.refetch();
              if (second) void right.refetch();
            }}
          />
        ) : gone(a) || gone(b) ? (
          <p role="alert">{t("One video is unavailable. Restore it in the library to continue.")}</p>
        ) : !second && a ? (
          <div className="space-y-3">
            <p className="wrap-anywhere">
              <strong>A</strong> · {a.name}
            </p>
            <Pick
              label={t("Choose a second video")}
              kind="video"
              one
              library
              exclude={first}
              chosen={[]}
              onChange={(ids) => choose(ids[0] ?? "")}
            />
          </div>
        ) : valid ? (
          <PairPlayer
            key={second}
            pair={{ A: a, B: b }}
            mark={mark}
            at={at}
            draft={draft}
            edit={edit}
            notes={notes}
            change={change}
          />
        ) : (
          <Waiting />
        )}
      </div>
    </Dialog>
  );
}

function saveNotes(pair: Pair, notes: Note[]) {
  const lines = [
    ...sides.map(
      (side) =>
        side + " · " + pair[side].name.replace(/[\r\n]+/gu, " ") + " · " + pair[side].sha256.slice(0, 12),
    ),
    "",
    ...notes.map((n) => n.side + " · " + stamp(n.time) + "  " + n.text),
  ];
  const url = URL.createObjectURL(new Blob([lines.join("\n") + "\n"], { type: "text/plain;charset=utf-8" }));
  const link = Object.assign(document.createElement("a"), { href: url, download: "Chausar-review.txt" });
  link.click();
  window.setTimeout(() => URL.revokeObjectURL(url), 30000);
}

const ms = (video: HTMLVideoElement) => Math.round(video.currentTime * 1000);
function PairPlayer({
  pair,
  mark,
  at,
  draft,
  edit,
  notes,
  change,
}: {
  pair: Pair;
  mark?: Mark;
  at: (v: Mark | undefined) => void;
  draft: string;
  edit: (s: string) => void;
  notes: Note[];
  change: (next: Note[]) => void;
}) {
  const a = useRef<HTMLVideoElement>(null);
  const b = useRef<HTMLVideoElement>(null);
  const epoch = useRef(0);
  const [lengths, know] = useState({ A: 0, B: 0 });
  const [side, listen] = useState<Side>("A");
  const [position, positionAt] = useState(0);
  const [playing, play] = useState(false);
  const [error, fail] = useState(false);
  const selected = side === "A" ? a : b;
  const ready = lengths.A > 0 && lengths.B > 0;
  const end = Math.max(lengths.A, lengths.B);
  const common = Math.min(lengths.A, lengths.B);
  const longer: Side = lengths.A > lengths.B ? "A" : "B";
  const solo = ready && position >= common && end > common;
  const label = solo ? longer : side;

  function stop() {
    epoch.current++;
    a.current?.pause();
    b.current?.pause();
    play(false);
  }
  function seek(time: number) {
    stop();
    const point = Math.max(0, Math.min(end, time));
    if (a.current) a.current.currentTime = Math.min(point, lengths.A) / 1000;
    if (b.current) b.current.currentTime = Math.min(point, lengths.B) / 1000;
    positionAt(point);
  }
  function enable(s: Side) {
    const v = s === "A" ? a.current : b.current;
    if (!v || !Number.isFinite(v.duration) || v.duration <= 0) {
      fail(true);
      return;
    }
    v.muted = s !== side;
    know((old) => ({ ...old, [s]: Math.round(v.duration * 1000) }));
  }
  function sound(s: Side) {
    if (!a.current || !b.current) return;
    a.current.muted = s !== "A";
    b.current.muted = s !== "B";
    listen(s);
  }
  // One time axis. Hold the shorter cut's last frame while reviewing the longer ending.
  // Invalidate every prior play promise on seek, pause, unmount or a change of video.
  function start() {
    if (!a.current || !b.current || !ready) return;
    const tail = solo && position < end;
    const until = tail ? end : common;
    const leader = tail && longer === "B" ? b.current : a.current;
    const follower = tail ? null : b.current;
    if (position >= end) seek(0);
    sound(tail ? longer : side);
    const run = ++epoch.current;
    play(true);
    fail(false);
    function tick() {
      if (epoch.current !== run) return;
      const now = ms(leader);
      if (now >= until || leader.ended || follower?.ended) {
        seek(until);
        return;
      }
      if (leader.paused || follower?.paused) {
        stop();
        return;
      }
      if (follower && Math.abs(ms(follower) - now) > 120 && !follower.seeking)
        follower.currentTime = leader.currentTime;
      positionAt(now);
      requestAnimationFrame(tick);
    }
    void Promise.all([leader.play(), follower?.play()]).then(
      () => {
        if (epoch.current === run) requestAnimationFrame(tick);
      },
      () => {
        if (epoch.current === run) {
          stop();
          fail(true);
        }
      },
    );
  }
  useEffect(() => {
    const left = a.current,
      right = b.current,
      token = epoch;
    const hide = () => {
      if (document.hidden) {
        token.current++;
        left?.pause();
        right?.pause();
        play(false);
      }
    };
    document.addEventListener("visibilitychange", hide);
    return () => {
      token.current++;
      left?.pause();
      right?.pause();
      document.removeEventListener("visibilitychange", hide);
    };
  }, [ready]);
  const add = () => {
    if (!mark || !draft.trim()) return;
    change([...notes, { ...mark, text: draft.trim() }]);
    edit("");
    at(undefined);
  };
  return (
    <div className="grid min-w-0 gap-3">
      <div className="grid min-w-0 grid-cols-2 gap-3 narrow:grid-cols-1">
        {sides.map((s) => (
          <div
            key={s}
            className={cx(
              "min-w-0 rounded-lg border p-2",
              s === label ? "border-fg" : "border-line",
              s !== label && "narrow:hidden",
            )}
          >
            <p dir="auto" className="mb-2 truncate text-sm font-medium" title={pair[s].name}>
              {s} · {pair[s].name}
            </p>
            <div className="flex aspect-video items-center justify-center overflow-hidden rounded-md bg-black [&_video]:max-h-full">
              <Player asset={pair[s]} linked videoRef={s === "A" ? a : b} onReady={() => enable(s)} />
            </div>
            <div className="mt-1 text-xs nums text-fg2">{stamp(lengths[s])}</div>
          </div>
        ))}
      </div>
      <div className="flex min-w-0 flex-wrap items-center gap-2">
        <Button
          kind="primary"
          disabled={!ready}
          icon={playing ? Pause : Play}
          onClick={playing ? stop : start}
        >
          {playing ? t("Pause") : solo && position < end ? t("Play ending") : t("Play both")}
        </Button>
        <div className="flex grow justify-end gap-1">
          {sides.map((s) => (
            <Button
              key={s}
              size="sm"
              disabled={!ready || (solo && s !== longer)}
              aria-pressed={label === s}
              icon={label === s ? Volume2 : undefined}
              onClick={() => sound(s)}
            >
              {t("Listen to {cut}", { cut: s })}
            </Button>
          ))}
        </div>
      </div>
      <div className="flex items-center gap-2 text-sm nums">
        <span>{stamp(position)}</span>
        <input
          type="range"
          className="min-w-0 grow"
          aria-label={t("Comparison time")}
          disabled={!ready}
          min={0}
          max={end}
          step={1}
          value={position}
          onChange={(e) => seek(e.currentTarget.valueAsNumber)}
        />
        <span>{stamp(end)}</span>
      </div>
      {error && <p role="alert">{t("Playback stopped. Check that both files play on this device.")}</p>}
      {ready && common < end && (
        <p className="text-sm text-fg2">
          {t("Both play up to {time}. Continue to see the ending of {cut}.", {
            time: stamp(common),
            cut: longer,
          })}
        </p>
      )}
      <Field
        label={
          mark
            ? t("Note for {cut} at {time}", { cut: mark.side, time: stamp(mark.time) })
            : t("Add a note to {cut}", { cut: label })
        }
      >
        <Textarea
          rows={2}
          disabled={!ready}
          maxLength={1600}
          value={draft}
          onFocus={() => stop()}
          onChange={(e) => {
            const v = e.target.value;
            if (!v.trim()) at(undefined);
            else if (!mark) {
              stop();
              const current = solo ? position : selected.current ? ms(selected.current) : position;
              at({ time: current, side: label });
            }
            edit(v);
          }}
        />
      </Field>
      <div className="flex flex-wrap items-center justify-between gap-2">
        <span className="text-sm text-fg2">{t("Notes stay in this review until you download them.")}</span>
        <Button size="sm" disabled={!mark || !draft.trim()} onClick={add}>
          {t("Keep note")}
        </Button>
      </div>
      {notes.length > 0 && (
        <ol className="divide-y divide-line">
          {notes.map((n, i) => (
            <li key={i} className="flex items-center gap-2 py-1">
              <Button
                size="sm"
                kind="ghost"
                onClick={() => {
                  seek(n.time);
                  sound(n.side);
                }}
              >
                {n.side} · {stamp(n.time)}
              </Button>
              <span className="min-w-0 grow whitespace-pre-wrap wrap-anywhere">{n.text}</span>
              <IconButton
                label={t("Remove note {n}", { n: i + 1 })}
                icon={X}
                onClick={() => change(notes.filter((_, j) => i !== j))}
              />
            </li>
          ))}
        </ol>
      )}
    </div>
  );
}
