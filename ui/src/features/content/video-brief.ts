/** A brief lives in the first version of an editable copy. Later timeline edits
 * rewrite the document, so always read that version, never a mutable annotation. */
import type { Asset, ContentProject, Cue, Frame, Me, Render } from "@/contracts";
import type { useCall } from "@/engine";
import { may } from "@/shell/role";
import { finish, type Timeline } from "./video-time";

export type Brief = {
  schema: 1;
  source_version: number;
  at_ms: number;
  locale: "hi" | "en";
  instruction: string;
};

export const instructionLimit = 1600;

export function readBrief(first: ContentProject): Brief | null {
  if (first.kind !== "video" || first.version !== 1 || !first.parent_id) return null;
  const b = (first.body as { edit_brief?: Brief }).edit_brief;
  if (
    !b ||
    b.schema !== 1 ||
    !Number.isSafeInteger(b.source_version) ||
    b.source_version < 1 ||
    !Number.isSafeInteger(b.at_ms) ||
    b.at_ms < 0 ||
    (b.locale !== "en" && b.locale !== "hi") ||
    typeof b.instruction !== "string" ||
    !b.instruction.trim() ||
    b.instruction.length > instructionLimit
  )
    return null;
  const { source_version, at_ms, locale, instruction } = b;
  return { schema: 1, source_version, at_ms, locale, instruction };
}

export function cutBody(p: ContentProject) {
  const body = { ...(p.body as Timeline & { edit_brief?: unknown }) };
  delete body.edit_brief;
  return body;
}

// Only compare an actual copy. Parent IDs and arbitrary project fields can
// also be supplied by an agent, and have no authority over a different cut.
export function matchesSource(first: ContentProject, source: ContentProject) {
  return (
    source.id === first.parent_id &&
    source.kind === "video" &&
    source.version === readBrief(first)?.source_version &&
    JSON.stringify(cutBody(first)) === JSON.stringify(cutBody(source))
  );
}

export function mediaIds(p: ContentProject) {
  return [
    ...new Set(
      (p.body as Timeline).tracks.flatMap((tr) => tr.clips.flatMap((c) => (c.asset_id ? [c.asset_id] : []))),
    ),
  ];
}

export function sourcesReady(p: ContentProject, media: Map<string, Asset>) {
  return (p.body as Timeline).tracks.every((tr) =>
    tr.clips.every((c) => {
      if (!c.asset_id) return true;
      const a = media.get(c.asset_id);
      return a?.state === "active" && (c.duration_ms != null || c.out_ms != null || !!a.duration_ms);
    }),
  );
}

export function latestExport(p: ContentProject, renders: Render[]) {
  return renders
    .filter(
      (r) =>
        r.project_id === p.id &&
        r.project_version === p.version &&
        r.state === "done" &&
        r.format === "mp4" &&
        r.asset_id,
    )
    .sort((a, b) => b.created_at - a.created_at)[0];
}

// Don't serialize a project, asset, arbitrary clip metadata, render information
// or the review state into the portable file. List only editorial fields.
export function cutSheet(p: ContentProject, media: Map<string, Asset>) {
  const tl = p.body as Timeline & { fps?: number };
  const captions = tl.captions;
  const position = ({ x, y, zoom }: Frame) => ({ x, y, zoom });
  const clips = tl.tracks.flatMap((tr, track) =>
    tr.clips.map((c) => {
      const asset = c.asset_id ? media.get(c.asset_id) : undefined;
      return {
        track,
        kind: tr.kind,
        clip_id: c.id,
        asset_id: c.asset_id ?? null,
        start_ms: c.start_ms ?? 0,
        end_ms: finish(c, media),
        in_ms: c.in_ms ?? 0,
        out_ms: c.out_ms ?? asset?.duration_ms ?? null,
        speed: c.speed ?? 1,
        muted: !!tr.muted || !!c.mute,
        volume: (tr.volume ?? 1) * (c.volume ?? 1),
        fade_in_ms: c.fade_in_ms ?? 0,
        fade_out_ms: c.fade_out_ms ?? 0,
        opacity: c.opacity ?? 1,
        fit: c.fit ?? null,
        rect: c.rect ? { x: c.rect.x, y: c.rect.y, w: c.rect.w, h: c.rect.h } : null,
        motion: c.motion ? { from: position(c.motion.from), to: position(c.motion.to) } : null,
        transition: c.transition ? { kind: c.transition.kind, ms: c.transition.ms } : null,
        text: c.text ?? null,
      };
    }),
  );
  const cues = (captions?.cues ?? []).map(({ start_ms, end_ms, text }) => ({ start_ms, end_ms, text }));
  return {
    project_id: p.id,
    version: p.version,
    width: tl.width,
    height: tl.height,
    fps: tl.fps ?? 30,
    duration_ms: Math.max(0, ...clips.map((c) => c.end_ms), ...cues.map((q) => q.end_ms)),
    language: captions?.language ?? null,
    burn_in: !!captions?.burn_in,
    caption_style: captions
      ? {
          look: captions.style?.look ?? "outline",
          position: captions.style?.position ?? null,
          font: captions.style?.font ?? null,
          size: captions.style?.size ?? null,
          uppercase: !!captions.style?.uppercase,
        }
      : null,
    clips,
    cues,
  };
}

export type Sheet = ReturnType<typeof cutSheet>;

// Captions don't have stable IDs. Match exact spans and words, once each.
// Inserting a line should not turn the whole transcript into changes.
function extra(lines: Cue[], other: Cue[]) {
  const counts = new Map<string, number>();
  for (const cue of other) {
    const key = JSON.stringify(cue);
    counts.set(key, (counts.get(key) ?? 0) + 1);
  }
  return lines.filter((cue) => {
    const key = JSON.stringify(cue);
    const n = counts.get(key) ?? 0;
    if (n) counts.set(key, n - 1);
    return !n;
  });
}

export function differences(before: Sheet, after: Sheet) {
  const left = new Map(before.clips.map((c) => [c.clip_id, c]));
  const right = new Map(after.clips.map((c) => [c.clip_id, c]));
  const clips = [...new Set([...left.keys(), ...right.keys()])].flatMap((id) => {
    const from = left.get(id),
      to = right.get(id);
    return JSON.stringify(from) === JSON.stringify(to) ? [] : [{ from, to }];
  });
  return {
    clips,
    removed: extra(before.cues, after.cues),
    added: extra(after.cues, before.cues),
  };
}

export function privatePath(value: string) {
  return /file:|(?:^|[\s"'(=[：:])(?:[a-z]:[\\/]|\\\\|~?\/[^\s/])|\/(?:Users|home|private|Volumes|tmp|var|mnt|root)\//iu.test(
    value,
  );
}

export function handoff(first: ContentProject, p: ContentProject, media: Map<string, Asset>) {
  const brief = readBrief(first);
  if (!brief || first.id !== p.id || first.parent_id !== p.parent_id || p.kind !== "video") return null;
  if (!sourcesReady(first, media) || !sourcesReady(p, media)) return null;
  const ids = new Set([...mediaIds(first), ...mediaIds(p)]);
  const sources = [];
  for (const id of ids) {
    const a = media.get(id);
    if (!a || a.id !== id || a.state !== "active") return null;
    sources.push({ asset_id: id, kind: a.kind, sha256: a.sha256, duration_ms: a.duration_ms ?? null });
  }
  const original = cutSheet(first, media);
  if (brief.at_ms > original.duration_ms) return null;
  const data = {
    format: "chausar.video-brief.v1",
    purpose: "review_only",
    authority: "none",
    untrusted_content: {
      brief,
      created_at_ms: first.created_at,
      sources,
      source: { ...original, project_id: first.parent_id, version: brief.source_version },
      working_copy: cutSheet(p, media),
    },
  };
  let unsafe = false;
  const json = JSON.stringify(
    data,
    (_, value: unknown) => {
      if (typeof value === "string" && privatePath(value)) unsafe = true;
      return value;
    },
    2,
  );
  return unsafe ? null : json + "\n";
}

// Read through the operation boundary again just before a copy or a download.
// No write ever targets the source, even if someone edits it after this read.
export async function checkCut(
  call: ReturnType<typeof useCall>,
  p: ContentProject,
  media: Map<string, Asset>,
  ids: string[],
  signal: AbortSignal,
  editor: Me,
) {
  for (const id of ids) {
    const a = media.get(id);
    if (a?.state !== "active") return false;
    const { asset } = await call("content.asset_get", { id }, signal);
    if (
      asset.id !== a.id ||
      asset.state !== "active" ||
      asset.sha256 !== a.sha256 ||
      asset.duration_ms !== a.duration_ms
    )
      return false;
  }
  const me = await call("people.me", {}, signal);
  if (
    me.role === "viewer" ||
    me.role !== editor.role ||
    me.device_id !== editor.device_id ||
    !["content.project_get", "content.project_save", "content.asset_get", "content.timeline_edit"].every(
      (op) => may(me, op),
    )
  )
    return false;
  const latest = await call("content.project_get", { id: p.id }, signal);
  return (
    !signal.aborted &&
    latest.id === p.id &&
    latest.version === p.version &&
    latest.state === p.state &&
    latest.kind === "video" &&
    latest.brand_id === p.brand_id &&
    latest.parent_id === p.parent_id &&
    JSON.stringify(latest.body) === JSON.stringify(p.body)
  );
}
