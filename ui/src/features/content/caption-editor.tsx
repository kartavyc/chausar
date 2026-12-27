import { ChevronLeft, ChevronRight, Plus, Split, Trash2 } from "lucide-react";
import { useLayoutEffect, useMemo, useRef, useState } from "react";
import type { CaptionStyle, ContentProject } from "@/contracts";
import { useAction } from "@/engine";
import { t } from "@/i18n";
import {
  Button,
  Checkbox,
  Dialog,
  ErrorNote,
  Field,
  IconButton,
  Input,
  Segmented,
  Select,
  Textarea,
} from "@/kit";
import {
  type CaptionLine,
  copyForRecovery,
  checkLines,
  captionProof,
  insertion,
  line,
  millis,
  seconds,
  startingLine,
} from "./caption-edit";
import { DraftPlayer } from "./video-draft";
import type { Timeline } from "./video-time";
import { MAX_LINES, MAX_TEXT, stamp } from "./word-sequence";

export type CaptionSession = {
  key: string;
  scope: string;
  project: ContentProject;
  index: number;
  at: number;
  total: number;
  limit: number;
};

export function CaptionEditor({
  session,
  stale,
  muted,
  mute,
  close,
  saved,
}: {
  session: CaptionSession;
  stale: boolean;
  muted: boolean;
  mute: (value: boolean) => void;
  close: () => void;
  saved: (cursor: number, version: number) => void;
}) {
  const { project: p, total, limit } = session;
  const tl = p.body as Timeline;
  const base = tl.captions;
  const original = useMemo(() => base?.cues ?? [], [base]);
  const [lines, set] = useState<CaptionLine[]>(() =>
    original.length ? original.map(line) : [startingLine(session.at, limit)],
  );
  const [index, select] = useState(session.index);
  const [at, move] = useState(session.at);
  const [burn, setBurn] = useState(base?.burn_in ?? true);
  const [style, look] = useState<CaptionStyle>(base?.style ?? {});
  const [confirm, discard] = useState(false);
  const seek = useRef<(ms: number) => void>(null);
  const words = useRef<HTMLTextAreaElement>(null);
  const active = lines[index];
  const { cues, error } = useMemo(() => checkLines(lines, limit), [lines, limit]);
  const add = error ? null : insertion(cues, at, limit);
  const [layer] = useState(() => crypto.randomUUID());
  const now = cues.find((q) => q.start_ms <= at && at < q.end_ms);
  const dirty = useMemo(
    () =>
      !original.length
        ? lines.some((l) => !!l.text.trim())
        : lines.length !== original.length ||
          lines.some(
            ({ text, start, end }, i) =>
              text !== original[i]?.text ||
              millis(start) !== original[i]?.start_ms ||
              millis(end) !== original[i]?.end_ms,
          ) ||
          (style !== base?.style && Object.keys(style).length > 0) ||
          burn !== (base?.burn_in ?? true),
    [lines, original, style, base, burn],
  );
  const save = useAction("content.project_save", {
    quiet: true,
    onSuccess: (result) => {
      // Keep the playhead well inside a corrected line, away from frame rounding at the boundary.
      const q = cues[index];
      saved(q ? Math.floor((q.start_ms + q.end_ms) / 2) : Math.min(at, limit), result.version);
    },
  });
  const conflict = stale || save.error?.code === "conflict";
  const busy = save.isPending;
  const saving = useRef(false);
  const canSave = dirty && !conflict && !error && !busy && !save.error && !confirm;
  function apply() {
    if (!canSave || saving.current) return;
    saving.current = true;
    seek.current?.(at);
    const captions = cues.length
      ? {
          language: null,
          ...base,
          cues,
          burn_in: burn,
          // Use the engine defaults so a later trim doesn't change the caption document.
          style: { look: "outline", font: null, size: null, uppercase: false, position: null, ...style },
        }
      : null;
    save.mutate({ id: p.id, version: p.version, body: { ...tl, captions }, note: t("Captions updated") });
  }
  function requestClose() {
    if (busy) return;
    if (!dirty) return close();
    if (confirm) return discard(false);
    seek.current?.(at);
    discard(true);
  }
  function focus() {
    words.current?.focus();
    words.current?.select();
  }
  // Select the new value as soon as React installs it. A frame callback can
  // arrive after the first keystroke and select that character a second time.
  const focusOnChange = useRef(false);
  useLayoutEffect(() => {
    if (focusOnChange.current) {
      focusOnChange.current = false;
      focus();
    }
  });
  function jump(i: number, target = lines[i]) {
    if (!target) return;
    if (target === active) focus();
    else focusOnChange.current = true;
    select(i);
    const start = millis(target.start);
    if (start >= 0 && start < total) seek.current?.(start);
  }
  function update(change: Partial<CaptionLine>) {
    if (!active) return;
    const next = lines.slice();
    next[index] = { ...active, ...change };
    set(next);
  }
  function insert() {
    if (!add) return;
    const next = lines.slice();
    if (add.split) next[add.index - 1] = { ...next[add.index - 1]!, end: seconds(at) };
    next.splice(add.index, 0, add.entry);
    set(next);
    jump(add.index, add.entry);
  }
  function remove() {
    const next = lines.filter((_, i) => i !== index);
    set(next);
    if (next.length) {
      const i = Math.min(index, next.length - 1);
      jump(i, next[i]);
    } else select(0);
  }
  return (
    <Dialog
      open
      width="lg"
      title={t("Edit captions")}
      onOpenChange={(o) => !o && requestClose()}
      onOpenAutoFocus={(e) => {
        e.preventDefault();
        focus();
      }}
      actions={
        confirm ? (
          <>
            <Button
              onClick={() => {
                discard(false);
                focus();
              }}
            >
              {t("Keep editing")}
            </Button>
            <Button kind="danger" onClick={close}>
              {t("Discard changes")}
            </Button>
          </>
        ) : (
          <>
            <Button kind="ghost" disabled={busy} onClick={requestClose}>
              {t("Cancel")}
            </Button>
            <Button kind="primary" disabled={!canSave} busy={busy} onClick={apply}>
              {t("Save captions")}
            </Button>
          </>
        )
      }
    >
      {confirm && (
        <p role="alert" className="mb-3 rounded-lg bg-wash p-3 text-fg2">
          {t("Discard your caption edits?")}
        </p>
      )}
      <div className="grid min-w-0 gap-4 sm:grid-cols-2">
        <div className="min-w-0">
          {!conflict && (
            <DraftPlayer
              compact
              caption={burn && now && !error && !base?.burn_in ? captionProof(now, style, layer) : undefined}
              p={p}
              total={total}
              at={at}
              update={move}
              muted={muted}
              mute={mute}
              ref={seek}
            >
              <div className="rounded-lg bg-wash px-3 py-2">
                <p className="nums mb-1 text-xs text-fg2">
                  {t("New captions at {time}", { time: stamp(at) })}
                </p>
                <p className="whitespace-pre-wrap wrap-anywhere font-medium">
                  {now
                    ? burn && (style.look === "bold" || style.uppercase)
                      ? now.text.toUpperCase()
                      : now.text
                    : t("No caption here")}
                </p>
              </div>
              <p className="hidden text-xs text-mute sm:block pb-2">
                {t("Alt + ↑ or ↓ changes lines. Ctrl or ⌘ + Enter saves.")}
              </p>
            </DraftPlayer>
          )}
          {conflict && (
            <p role="alert" className="rounded-lg bg-fail-soft p-3 text-sm">
              {t("This draft changed. Reopen the editor to use the latest version.")}
            </p>
          )}
          {(conflict || save.error) && (
            <Field label={t("Unsaved captions to copy")}>
              <Textarea
                value={copyForRecovery(lines)}
                readOnly
                onFocus={(e) => e.currentTarget.select()}
                rows={4}
                maxRows={9}
              />
            </Field>
          )}
        </div>
        <fieldset
          disabled={busy || confirm}
          className="min-w-0 space-y-2 pb-2"
          onKeyDown={(e) => {
            if (e.nativeEvent.isComposing) return;
            if ((e.ctrlKey || e.metaKey) && e.key === "Enter") {
              e.preventDefault();
              e.stopPropagation();
              apply();
            }
            if (e.target === words.current && e.altKey && (e.key === "ArrowDown" || e.key === "ArrowUp")) {
              e.preventDefault();
              jump(index + (e.key === "ArrowDown" ? 1 : -1));
            }
          }}
        >
          {active && (
            <>
              <div className="flex flex-wrap items-center justify-between gap-2">
                <IconButton
                  icon={ChevronLeft}
                  label={t("Previous caption")}
                  disabled={index === 0}
                  onClick={() => jump(index - 1)}
                />
                <Button size="sm" kind="ghost" onClick={() => jump(index)}>
                  {t("Line {n} of {total}", { n: index + 1, total: lines.length })}
                </Button>
                <IconButton
                  icon={ChevronRight}
                  label={t("Next caption")}
                  disabled={index >= lines.length - 1}
                  onClick={() => jump(index + 1)}
                />
              </div>
              <Field label={t("Caption text")}>
                <Textarea
                  rows={1}
                  maxRows={5}
                  value={active.text}
                  ref={words}
                  maxLength={MAX_TEXT}
                  onChange={(e) => update({ text: e.target.value })}
                />
              </Field>
              <div className="grid grid-cols-2 gap-2">
                {(["start", "end"] as const).map((which) => (
                  <div className="min-w-0 space-y-1" key={which}>
                    <Field label={which === "start" ? t("Start in seconds") : t("End in seconds")}>
                      <Input
                        value={active[which]}
                        inputMode="decimal"
                        maxLength={11}
                        className="nums"
                        onChange={(e) => update({ [which]: e.target.value })}
                      />
                    </Field>
                    <Button
                      size="sm"
                      kind="ghost"
                      onClick={() => {
                        seek.current?.(at);
                        update({ [which]: seconds(at) });
                      }}
                    >
                      {which === "start" ? t("Start here") : t("End here")}
                    </Button>
                  </div>
                ))}
              </div>
            </>
          )}
          <div className="flex flex-wrap items-center justify-between gap-1">
            <Button size="sm" icon={add?.split ? Split : Plus} onClick={insert} disabled={!add || conflict}>
              {add?.split ? t("Split here") : t("Add line here")}
            </Button>
            {active && (
              <Button kind="ghost" size="sm" icon={Trash2} onClick={remove}>
                {t("Remove line")}
              </Button>
            )}
          </div>
          {error ? (
            <div role="alert" className="text-sm text-fail">
              {error.reason}
              {error.index !== index && (
                <Button kind="ghost" size="sm" onClick={() => jump(error.index)}>
                  {t("Go to line {n}", { n: error.index + 1 })}
                </Button>
              )}
            </div>
          ) : !lines.length ? (
            <p role="status" className="text-sm text-fg2">
              {t("Saving will remove all captions from this video.")}
            </p>
          ) : (
            !add &&
            !conflict && (
              <p className="text-xs text-fg2">
                {lines.length >= MAX_LINES
                  ? t("This video already has 6,000 lines.")
                  : t("Move the slider inside a line to split it, or to a gap to add a line.")}
              </p>
            )
          )}
          {!!lines.length && <Appearance burn={burn} setBurn={setBurn} style={style} look={look} />}
        </fieldset>
      </div>
      {save.error && !conflict && <ErrorNote error={save.error} />}
    </Dialog>
  );
}

function Appearance({
  burn,
  setBurn,
  style,
  look,
}: {
  burn: boolean;
  setBurn: (on: boolean) => void;
  style: CaptionStyle;
  look: (s: CaptionStyle) => void;
}) {
  const bold = style.look === "bold";
  const size = style.size ?? (bold ? 76 : 54);
  return (
    <div className="space-y-2 border-t border-line pt-2">
      <Segmented
        label={t("Caption output")}
        value={burn ? "burn" : "file"}
        onChange={(v) => setBurn(v === "burn")}
        options={[
          { value: "burn", label: t("On video") },
          { value: "file", label: t("Separate SRT") },
        ]}
      />
      {burn ? (
        <>
          <div className="grid grid-cols-2 gap-2">
            <Field label={t("Caption look")}>
              <Select
                value={style.look ?? "outline"}
                onChange={(v) => look({ ...style, look: v as CaptionStyle["look"] })}
                options={[
                  { value: "outline", label: t("Outline") },
                  { value: "boxed", label: t("Dark box") },
                  { value: "bold", label: t("Bold capitals") },
                  { value: "brand", label: t("Brand colours") },
                ]}
              />
            </Field>
            <Field label={t("Position")}>
              <Select
                value={style.position ?? (bold ? "middle" : "bottom")}
                onChange={(v) => look({ ...style, position: v })}
                options={[
                  { value: "top", label: t("Top") },
                  { value: "middle", label: t("Middle") },
                  { value: "bottom", label: t("Bottom") },
                ]}
              />
            </Field>
          </div>
          <label className="flex min-w-0 items-center gap-2 text-sm">
            {t("Text size")}
            <input
              aria-label={t("Caption size")}
              className="min-w-0 flex-1 accent-current"
              type="range"
              min={24}
              max={110}
              value={size}
              onChange={(e) => look({ ...style, size: Number(e.target.value) })}
            />
            <span className="nums">{size}</span>
          </label>
          {!bold && (
            <Checkbox
              checked={style.uppercase ?? false}
              onChange={(on) => look({ ...style, uppercase: on })}
              label={t("Uppercase")}
            />
          )}
        </>
      ) : (
        <p className="text-sm text-fg2">
          {t("The video stays clear. The exported captions file carries the words and timing.")}
        </p>
      )}
    </div>
  );
}
