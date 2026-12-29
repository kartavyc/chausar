import { Download } from "lucide-react";
import { memo, useLayoutEffect, useRef, useState } from "react";
import type { ContentProject, Cue, Me } from "@/contracts";
import { asError, EngineError, useCall, useOp } from "@/engine";
import { t } from "@/i18n";
import { Button, ErrorNote, Field, Textarea, Waiting } from "@/kit";
import { useCan } from "@/shell/role";
import { go } from "@/shell/router";
import { TOPICS } from "./common";
import { CompareCuts } from "./compare-cuts";
import { useMedia } from "./video-time";
import { stamp } from "./word-sequence";
import {
  type Brief,
  type Sheet,
  checkCut,
  cutSheet,
  differences,
  handoff,
  latestExport,
  mediaIds,
  sourcesReady,
} from "./video-brief";

type Props = {
  editor: Me;
  reuse: (ms: number) => void;
  p: ContentProject;
  source: ContentProject;
  first: ContentProject;
  brief: Brief;
  seek: (ms: number) => void;
};

export function BriefReview({ p, first, source, brief, seek, editor, reuse }: Props) {
  const ids = [...new Set([...mediaIds(first), ...mediaIds(p)])];
  const media = useMedia(ids);
  const call = useCall();
  const [preview, set] = useState<string>();
  const [busy, wait] = useState(false);
  const [error, fail] = useState<unknown>();

  const ctl = useRef<AbortController | null>(null);
  useLayoutEffect(() => () => ctl.current?.abort(), []);
  const valid = sourcesReady(first, media) && sourcesReady(p, media);
  const before = cutSheet(first, media);
  const after = cutSheet(p, media);
  const file = valid && handoff(first, p, media);
  const current = !!preview && preview === file;

  async function download() {
    if (!current || !preview || busy) return;
    wait(true);
    fail(undefined);
    const abort = (ctl.current = new AbortController());
    try {
      if (!(await checkCut(call, p, media, ids, abort.signal, editor))) {
        fail(
          new EngineError({
            code: "conflict",
            message: t("The video or a source changed. Reopen the brief."),
          }),
        );
        return;
      }
      const url = URL.createObjectURL(new Blob([preview], { type: "application/json;charset=utf-8" }));
      const a = Object.assign(document.createElement("a"), {
        href: url,
        download: "Chausar-edit-v" + p.version + ".json",
      });
      a.click();
      window.setTimeout(() => URL.revokeObjectURL(url), 30000);
    } catch (e) {
      fail(e);
    } finally {
      wait(false);
    }
  }
  return (
    <>
      <div className="space-y-2">
        <p className="text-fg2">
          {t("Requested edit at {time}", { time: stamp(brief.at_ms) })} ·{" "}
          {brief.locale === "hi" ? t("Hindi") : t("English")}
        </p>
        <p dir="auto" className="whitespace-pre-wrap wrap-anywhere">
          {brief.instruction}
        </p>
        <Button size="sm" onClick={() => go("/content/projects/" + source.id)}>
          {t("Open original project")}
        </Button>
      </div>
      {!valid ? (
        <p role="status">{t("Check the source files in your library.")}</p>
      ) : (
        <>
          <Comparison
            p={p}
            source={source}
            brief={brief}
            before={before}
            after={after}
            seek={seek}
            reuse={reuse}
          />
          {file ? (
            <div className="grid min-w-0 gap-2 border-t border-line pt-3">
              <p className="text-fg2">
                {t(
                  "For another editor or agent, review the exact file first. It includes both cuts, captions, file IDs and the note. No media, access or approval is included. Nothing is sent or charged.",
                )}
              </p>
              {current && (
                <Field label={t("File to share")}>
                  <Textarea rows={8} className="font-mono text-xs" readOnly value={preview} />
                </Field>
              )}
              {error != null && <ErrorNote error={asError(error)} />}
              <div>
                {current ? (
                  <Button busy={busy} icon={Download} onClick={() => void download()}>
                    {t("Download edit brief")}
                  </Button>
                ) : (
                  <Button onClick={() => set(file)}>{t("Review file to share")}</Button>
                )}
              </div>
            </div>
          ) : (
            <p role="alert">{t("Check private file paths and the marked time before sharing.")}</p>
          )}
        </>
      )}
    </>
  );
}

function Comparison({
  p,
  source,
  brief,
  before,
  after,
  seek,
  reuse,
}: Pick<Props, "p" | "source" | "brief" | "seek" | "reuse"> & { before: Sheet; after: Sheet }) {
  const [at, jump] = useState(brief.at_ms);
  const can = useCan();
  return (
    <>
      <div className="grid min-w-0 grid-cols-2 gap-3">
        <Side p={source} sheet={before} at={at} title={t("Original cut")} />
        <Side p={p} sheet={after} at={at} title={t("Working copy")} />
      </div>
      <input
        type="range"
        aria-label={t("Comparison time")}
        className="w-full accent-current"
        min={0}
        max={Math.max(before.duration_ms, after.duration_ms)}
        step={1}
        value={at}
        onChange={(e) => jump(e.currentTarget.valueAsNumber)}
      />
      <div className="flex flex-wrap gap-2">
        <Button size="sm" onClick={() => seek(Math.min(at, after.duration_ms))}>
          {t("Continue editing at {time}", { time: stamp(Math.min(at, after.duration_ms)) })}
        </Button>
        <Button size="sm" onClick={() => reuse(Math.min(at, after.duration_ms))}>
          {t("Use this brief for another cut")}
        </Button>
        {can("content.renders") && can("content.asset_link") && <Exports source={source} p={p} />}
      </div>
      <Changes before={before} after={after} jump={jump} />
    </>
  );
}

function Side({ p, sheet, at, title }: { p: ContentProject; sheet: Sheet; at: number; title: string }) {
  const can = useCan();
  const [settled, set] = useState(at);
  useLayoutEffect(() => {
    const timer = setTimeout(() => set(at), 160);
    return () => clearTimeout(timer);
  }, [at]);
  const visible = at < sheet.duration_ms && can("content.frame");
  const frame = useOp(
    "content.frame",
    { project_id: p.id, version: p.version, at_ms: settled },
    { enabled: visible && settled === at, topics: TOPICS },
  );
  const cue = sheet.cues.find((q) => q.start_ms <= at && at < q.end_ms);
  return (
    <div className="min-w-0 space-y-1">
      <p className="wrap-anywhere font-medium">
        {title} · {t("Version {n}", { n: p.version })}
      </p>
      <p className="nums text-xs text-fg2">
        {stamp(sheet.duration_ms)} · {sheet.width} × {sheet.height}
      </p>
      {visible && (
        <div className="grid h-36 place-items-center overflow-auto rounded-md bg-inner">
          {frame.error ? (
            <ErrorNote error={frame.error} />
          ) : settled === at && frame.data ? (
            <img
              className="h-36 max-w-full object-contain"
              src={"data:image/png;base64," + frame.data.png_base64}
              alt={title + " · " + stamp(at)}
            />
          ) : (
            <Waiting />
          )}
        </div>
      )}
      <p dir="auto" className="wrap-anywhere">
        {at >= sheet.duration_ms ? t("End of cut") : (cue?.text ?? t("No caption here"))}
      </p>
    </div>
  );
}

const Changes = memo(function Changes({
  before,
  after,
  jump,
}: {
  before: Sheet;
  after: Sheet;
  jump: (at: number) => void;
}) {
  const { clips, added, removed } = differences(before, after);
  const [limit, more] = useState(12);
  const count = added.length + removed.length + clips.length;
  const describe = (c: Sheet["clips"][number]) =>
    [
      stamp(c.start_ms) + " – " + stamp(c.end_ms),
      c.out_ms != null && t("Source {from} to {to}", { from: stamp(c.in_ms), to: stamp(c.out_ms) }),
      c.asset_id && t("File {id}", { id: c.asset_id.slice(-6) }),
      c.speed + "×",
      (c.muted ? 0 : Math.round(c.volume * 100)) + "%",
      c.text,
    ]
      .filter(Boolean)
      .join(" · ");
  const line = (q: Cue) => stamp(q.start_ms) + " – " + stamp(q.end_ms) + " · " + q.text;
  const rows = [
    ...clips.map(({ from, to }) => ({
      at: (to ?? from)!.start_ms,
      before: from && describe(from),
      after: to && describe(to),
    })),
    ...removed.map((q) => ({ at: q.start_ms, before: line(q), after: undefined })),
    ...added.map((q) => ({ at: q.start_ms, before: undefined, after: line(q) })),
  ];
  return (
    <div className="min-w-0 space-y-1">
      <p>
        {t("Clips changed: {clips} · Earlier lines: {removed} · New lines: {added}", {
          clips: clips.length,
          removed: removed.length,
          added: added.length,
        })}
      </p>
      {JSON.stringify(before.caption_style) !== JSON.stringify(after.caption_style) && (
        <p>{t("Caption appearance changed.")}</p>
      )}
      {before.burn_in !== after.burn_in && <p>{after.burn_in ? t("On video") : t("Separate SRT")}</p>}
      <ol className="max-h-48 divide-y divide-line overflow-auto">
        {rows.slice(0, limit).map((r, i) => (
          <li key={i}>
            <button
              type="button"
              className="grid w-full grid-cols-2 gap-3 py-2 text-left text-xs hover:bg-inner"
              onClick={() => jump(r.at)}
            >
              <span className="nums wrap-anywhere">{r.before}</span>
              <span className="nums wrap-anywhere">{r.after}</span>
            </button>
          </li>
        ))}
      </ol>
      {count > limit && (
        <Button size="sm" onClick={() => more(limit + 24)}>
          {t("Show more")}
        </Button>
      )}
    </div>
  );
});

function Exports({ source, p }: Pick<Props, "source" | "p">) {
  const [pair, choose] = useState<[string, string]>();
  const left = useOp("content.renders", { id: source.id }, { topics: TOPICS });
  const right = useOp("content.renders", { id: p.id }, { topics: TOPICS });
  const a = latestExport(source, left.data ?? [])?.asset_id;
  const b = latestExport(p, right.data ?? [])?.asset_id;
  if (left.error || right.error || !a || !b) return null;
  if (a === b) return <p className="text-fg2">{t("Both exports use the same video file.")}</p>;
  return (
    <>
      <Button size="sm" onClick={() => choose([a, b])}>
        {t("Compare latest exports")}
      </Button>
      {pair && <CompareCuts first={pair[0]} initialSecond={pair[1]} close={() => choose(undefined)} />}
    </>
  );
}
