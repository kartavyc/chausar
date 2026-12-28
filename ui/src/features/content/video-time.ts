/** The timeline and library references shared by setup and editing. */
import { useQueries } from "@tanstack/react-query";
import type { Asset, CaptionStyle, Clip, Cue, TimelineEdit, TrackKind } from "@/contracts";
import { opQuery, useEngine, useWorkspace } from "@/engine";
import { TOPICS } from "./common";

export type Edit = TimelineEdit["edits"][number];

export type Track = {
  id: string;
  kind: TrackKind;
  name?: string | null;
  clips: Clip[];
  muted?: boolean;
  volume?: number | null;
};
export type Timeline = {
  width: number;
  height: number;
  tracks: Track[];
  captions?: { cues: Cue[]; style?: CaptionStyle; burn_in: boolean; language?: string | null } | null;
};

export const TRACK: Record<TrackKind, string> = {
  video: "Picture",
  overlay: "Over the picture",
  text: "Titles",
  audio: "Sound",
  voiceover: "Narration",
  music: "Music",
};

export const secs = (ms: number) => `${(ms / 1000).toFixed(1)} s`;

/** Source lengths and labels must survive a search, page change or archival. */
export function useMedia(ids: string[]) {
  const engine = useEngine();
  const ws = useWorkspace().id;
  const unique = [...new Set(ids)];
  const results = useQueries({
    queries: unique.map((id) => opQuery(engine, ws, "content.asset_get", { id }, TOPICS)),
  });
  const media = new Map<string, Asset>();
  for (const result of results) {
    const asset = result.data?.asset;
    if (asset) media.set(asset.id, asset);
  }
  return media;
}

export function length(c: Clip, media: Map<string, Asset>): number {
  if (c.duration_ms != null) return Math.max(1, c.duration_ms);
  // Same fallbacks as Timeline::duration in the engine.
  const from = c.in_ms ?? 0;
  const until = c.out_ms ?? media.get(c.asset_id ?? "")?.duration_ms ?? from + 5000;
  return Math.round(Math.max(1, until - from) / Math.max(0.25, Math.min(4, c.speed ?? 1)));
}
export function finish(c: Clip, media: Map<string, Asset>) {
  return (c.start_ms ?? 0) + length(c, media);
}
