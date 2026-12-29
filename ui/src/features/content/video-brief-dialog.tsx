import { useLayoutEffect, useRef, useState } from "react";
import type { Asset, ContentProject, Me } from "@/contracts";
import { asError, EngineError, useCall, useOp } from "@/engine";
import { language, t } from "@/i18n";
import { Button, Dialog, ErrorNote, Field, Input, Textarea, Waiting } from "@/kit";
import { useCan } from "@/shell/role";
import { go } from "@/shell/router";
import { TOPICS } from "./common";
import { readDraft, useDraftId, writeDraft } from "./draft";
import { stamp } from "./word-sequence";
import {
  type Brief,
  checkCut,
  cutBody,
  instructionLimit,
  matchesSource,
  mediaIds,
  privatePath,
  readBrief,
  sourcesReady,
} from "./video-brief";
import { BriefReview } from "./video-brief-review";

type Props = {
  editor: Me;
  p: ContentProject;
  media: Map<string, Asset>;
  at: number;
  total: number;
  busy: boolean;
  seek: (ms: number) => void;
};

export function VideoBrief(props: Props) {
  const [session, open] = useState<{ p: ContentProject; at: number }>();
  const draft = useDraftId(JSON.stringify(["video-brief", props.editor.device_id, props.p.id]));
  return (
    <div>
      <Button
        size="sm"
        disabled={props.busy || !draft}
        onClick={() => {
          props.seek(props.at);
          open({ p: props.p, at: props.at });
        }}
      >
        {t("Edit brief")}
      </Button>
      {session && draft && (
        <BriefDialog
          key={draft}
          {...props}
          {...session}
          draft={draft}
          close={() => open(undefined)}
          stale={props.p.version !== session.p.version || props.p.state !== session.p.state}
        />
      )}
    </div>
  );
}

type Draft = { title: string; instruction: string; locale: Brief["locale"]; version: number; at: number };
function recovery(key: string): Draft | undefined {
  const d = readDraft<Draft>(key);
  if (
    d &&
    (d.locale === "hi" || d.locale === "en") &&
    typeof d.title === "string" &&
    d.title.length <= 160 &&
    typeof d.instruction === "string" &&
    d.instruction.length <= instructionLimit &&
    Number.isSafeInteger(d.version) &&
    d.version > 0 &&
    Number.isSafeInteger(d.at) &&
    d.at >= 0
  )
    return d;
}

function BriefDialog({
  editor,
  p,
  media,
  at,
  total,
  seek,
  stale,
  close,
  draft,
}: Props & {
  stale: boolean;
  close: () => void;
  draft: string;
}) {
  const can = useCan();
  const call = useCall();
  const first = useOp("content.project_get", { id: p.id, version: 1 }, { enabled: !!p.parent_id });
  const brief = first.data && readBrief(first.data);
  const original = useOp(
    "content.project_get",
    { id: p.parent_id ?? "", version: brief?.source_version },
    {
      enabled: !!brief,
      topics: TOPICS,
    },
  );
  const copies = useOp(
    "content.projects",
    { kind: "video", parent_id: p.id },
    { enabled: can("content.projects"), topics: TOPICS },
  );
  const [recovered] = useState(() => recovery(draft));
  const [next, edit] = useState<Draft>(
    () =>
      recovered ?? {
        title: t("{name} · Edit", { name: p.title }).slice(0, 160),
        instruction: "",
        locale: language(),
        version: p.version,
        at,
      },
  );
  const [compose, show] = useState(!!recovered);
  const [stored, storage] = useState(true);
  const [saved, done] = useState<ContentProject>();
  const [busy, wait] = useState(false);
  const [failure, fail] = useState<unknown>();
  const ctl = useRef<AbortController | null>(null);
  useLayoutEffect(() => () => ctl.current?.abort(), []);
  const changed = next.version !== p.version || next.at > total;
  const linked = !!brief && !!original.data && !!first.data && matchesSource(first.data, original.data);
  const forming = compose || !brief;
  const tl = cutBody(p);
  const ids = mediaIds(p);
  const unavailable = !sourcesReady(p, media);
  const cue = tl.captions?.cues.find((q) => q.start_ms <= next.at && q.end_ms > next.at);
  const why =
    stale || changed
      ? t("Review the latest cut first.")
      : !tl.tracks.some((tr) => tr.clips.length) || unavailable
        ? t("Check the source files in your library.")
        : !next.title.trim()
          ? t("Give it a name first")
          : !next.instruction.trim()
            ? t("Describe the next edit.")
            : privatePath(next.instruction) || privatePath(next.title)
              ? t("Remove private file paths first.")
              : undefined;

  function update(fields: Partial<Draft>) {
    const value = { ...next, ...fields };
    edit(value);
    storage(writeDraft(draft, value));
  }

  async function save() {
    if (why || busy) return;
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
      const edit_brief: Brief = {
        schema: 1,
        source_version: p.version,
        at_ms: next.at,
        locale: next.locale,
        instruction: next.instruction.trim(),
      };
      const result = await call(
        "content.project_save",
        {
          kind: "video",
          parent_id: p.id,
          title: next.title.trim(),
          brand_id: p.brand_id,
          body: { ...tl, edit_brief },
        },
        abort.signal,
      );
      if (!abort.signal.aborted) {
        writeDraft(draft, null);
        done(result);
      }
    } catch (e) {
      fail(e);
    } finally {
      wait(false);
    }
  }
  const loading = !!p.parent_id && (first.isPending || (!!brief && original.isPending));
  const error = p.parent_id && (first.error || (brief && original.error));
  return (
    <Dialog open width="lg" title={t("Edit brief")} onOpenChange={(o) => !o && !busy && close()}>
      <div className="grid min-w-0 gap-4 text-sm">
        {saved ? (
          <>
            <p role="status">{t("Saved a working copy. Your original is unchanged.")}</p>
            <Button kind="primary" onClick={() => go("/content/projects/" + saved.id)}>
              {t("Open working copy")}
            </Button>
          </>
        ) : stale ? (
          <p role="alert">{t("The video or a source changed. Reopen the brief.")}</p>
        ) : loading ? (
          <Waiting />
        ) : error ? (
          <ErrorNote error={error} />
        ) : (
          <>
            <p className="wrap-anywhere font-medium">
              {p.title} · {t("Version {n}", { n: p.version })} · {stamp(total)}
            </p>
            {brief && !linked && <p role="alert">{t("The original cut does not match this brief.")}</p>}
            {linked && brief && first.data && original.data && !forming && (
              <>
                <BriefReview
                  editor={editor}
                  reuse={(ms) => {
                    update({ instruction: brief.instruction, locale: brief.locale, at: ms });
                    show(true);
                  }}
                  p={p}
                  first={first.data}
                  source={original.data}
                  brief={brief}
                  seek={(ms) => {
                    close();
                    seek(ms);
                  }}
                />
              </>
            )}
            {(forming || !linked) && (
              <>
                <p className="text-fg2">
                  {t(
                    "Save a new video in this workspace with the saved cut, captions and your instruction. People with project access can read it. Unsaved edits stay here.",
                  )}
                </p>
                {changed ? (
                  <div role="alert" className="space-y-2">
                    <p>
                      {t("This note was for version {n}. Review the latest cut first.", { n: next.version })}
                    </p>
                    <Button onClick={() => update({ version: p.version, at })}>
                      {t("Use this cut at {time}", { time: stamp(at) })}
                    </Button>
                  </div>
                ) : (
                  <div className="space-y-1">
                    <p className="nums wrap-anywhere">
                      {stamp(next.at)} · {cue?.text ?? t("No caption here")}
                    </p>
                    {next.at !== at && (
                      <Button size="sm" onClick={() => update({ at })}>
                        {t("Use playhead at {time}", { time: stamp(at) })}
                      </Button>
                    )}
                  </div>
                )}
                <Field label={t("Working copy name")}>
                  <Input
                    maxLength={160}
                    value={next.title}
                    disabled={busy}
                    onChange={(e) => update({ title: e.target.value })}
                  />
                </Field>
                <Field label={t("What should change next?")}>
                  <Textarea
                    rows={3}
                    maxLength={instructionLimit}
                    value={next.instruction}
                    disabled={busy}
                    onChange={(e) => update({ instruction: e.target.value, locale: language() })}
                  />
                </Field>
                {!stored && (
                  <p role="alert">{t("This tab could not keep your note. Save before leaving.")}</p>
                )}
                {failure != null && <ErrorNote error={asError(failure)} />}
                <div className="flex flex-wrap gap-2">
                  <Button kind="primary" why={why} busy={busy} onClick={() => void save()}>
                    {t("Save working copy")}
                  </Button>
                  {(recovered || next.instruction || compose) && (
                    <Button
                      kind="ghost"
                      disabled={busy}
                      onClick={() => {
                        writeDraft(draft, null);
                        close();
                      }}
                    >
                      {t("Discard note")}
                    </Button>
                  )}
                </div>
              </>
            )}
            {can("content.projects") && !copies.error && !!copies.data?.length && (
              <div className="grid justify-items-start gap-1">
                <h3 className="font-medium">{t("Working copies")}</h3>
                {copies.data.map((c) => (
                  <Button
                    key={c.id}
                    disabled={busy}
                    size="sm"
                    className="max-w-full"
                    onClick={() => go("/content/projects/" + c.id)}
                  >
                    <span className="truncate">
                      {c.title} · {t("Version {n}", { n: c.version })}
                    </span>
                  </Button>
                ))}
              </div>
            )}
          </>
        )}
      </div>
    </Dialog>
  );
}
