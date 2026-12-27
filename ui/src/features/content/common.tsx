/** Pieces the content screens share: previews, choosing from the library, review, and words. */
import { useDeferredValue, useState } from "react";
import type { Asset, AssetKind, ContentProject, ProjectKind, ReviewAction } from "@/contracts";
import { useAction, useOp } from "@/engine";
import { locale, t } from "@/i18n";
import {
  Button,
  Checkbox,
  ErrorNote,
  Field,
  Input,
  Load,
  Segmented,
  SearchField,
  StateLabel,
  Textarea,
  toast,
} from "@/kit";
import { useCan, useOwner } from "@/shell/role";
import { projectWords } from "./words";
import { AddFiles } from "./imports";

/** Content announces its changes under "content", and review steps under its projects table. */
export const TOPICS = ["content", "content_projects"];

export const kindWord: Record<AssetKind, string> = {
  image: "Picture",
  video: "Video",
  audio: "Sound",
  font: "Font",
  document: "Document",
  model3d: "3D model",
  other: "File",
};

export const projectKind: Record<ProjectKind, string> = {
  image: "Picture",
  design: "Design",
  video: "Video",
  campaign: "Campaign",
  walkthrough: "Walkthrough",
};

/**
 * The analyser's small preview, or the kind in words while there is none. Lists use a cropped tile;
 * `whole` shows all of the picture, for anywhere one piece is looked at or judged.
 */
export function Thumb({
  asset,
  small,
  whole,
  label,
}: {
  asset: Asset;
  small?: boolean;
  whole?: boolean;
  label?: string;
}) {
  const pic = useOp("content.thumbnail", { id: asset.id }, { enabled: !!asset.meta.thumb, topics: TOPICS });
  const box = small ? "size-10 rounded-md" : "aspect-square w-full rounded-lg";
  if (pic.data) {
    return (
      <img
        src={`data:${pic.data.mime};base64,${pic.data.base64}`}
        alt={label ?? ""}
        width={whole ? (asset.width ?? undefined) : undefined}
        height={whole ? (asset.height ?? undefined) : undefined}
        className={
          whole
            ? "h-auto w-full rounded-lg border border-line bg-inner object-contain"
            : `${box} border border-line bg-inner object-cover`
        }
      />
    );
  }
  return (
    <div className={`${box} flex items-center justify-center border border-line bg-inner text-xs text-mute`}>
      {small ? null : t(kindWord[asset.kind])}
    </div>
  );
}

/** A preview of one library item by id. */
export function ThumbOf({
  id,
  small,
  whole,
  label,
}: {
  id: string;
  small?: boolean;
  whole?: boolean;
  label?: string;
}) {
  const a = useOp("content.asset_get", { id }, { topics: TOPICS });
  if (!a.data)
    return (
      <div className={small ? "size-10 rounded-md bg-inner" : "aspect-square w-full rounded-lg bg-inner"} />
    );
  return <Thumb asset={a.data.asset} small={small} whole={whole} label={label} />;
}

/** Choose pictures (or other kinds) from the library, by ticking them. */
export function Pick({
  kind = "image",
  chosen,
  onChange,
  one,
  library = false,
  exclude,
  label,
}: {
  kind?: AssetKind;
  chosen: string[];
  onChange: (ids: string[]) => void;
  one?: boolean;
  /** Search the whole library of this kind and import without leaving an editor. */
  library?: boolean;
  exclude?: string;
  label: string;
}) {
  const [search, setSearch] = useState("");
  const words = useDeferredValue(search.trim());
  const q = useOp(
    "content.assets",
    { kind, include_archived: false, limit: 60, search: words || undefined },
    { topics: TOPICS },
  );
  const photos = kind === "image" && !library;
  const brands = useOp("content.brands", {}, { topics: TOPICS, enabled: photos });
  const [all, setAll] = useState(false);
  const logos = new Set((brands.data ?? []).flatMap((b) => (b.kit.logos ?? []).map((l) => l.asset_id)));
  // Photos first: finished designs and logos are pictures too, but rarely what is meant here.
  const photo = (a: Asset) => a.provenance.origin !== "rendered" && !logos.has(a.id);
  const shown = (l: { assets: Asset[] }) =>
    l.assets.filter((a) => a.id !== exclude && (!photos || all || photo(a)));
  return (
    <fieldset className="flex flex-col gap-2">
      <legend className="mb-1 text-sm font-medium">{label}</legend>
      {photos && (
        <div className="flex flex-wrap items-center justify-between gap-2">
          <Segmented
            label={t("Show")}
            className="self-start"
            value={all ? "all" : "photos"}
            onChange={(v) => setAll(v === "all")}
            options={[
              { value: "photos", label: t("Photos") },
              { value: "all", label: t("Also designs and logos") },
            ]}
          />
          <AddFiles photos onAdded={() => void q.refetch()} />
        </div>
      )}
      {library && (
        <div className="flex flex-wrap items-center gap-2">
          <SearchField
            aria-label={t("Search files")}
            placeholder={t("Search files")}
            value={search}
            onChange={setSearch}
            className="flex-1"
          />
          <AddFiles
            onAdded={() => {
              setSearch("");
              void q.refetch();
            }}
          />
        </div>
      )}
      <Load
        query={q}
        isEmpty={(l) => shown(l).length === 0}
        empty={
          <p className="text-sm text-mute">
            {exclude && kind === "video"
              ? t("Choose a different video. Add a file or change your search.")
              : photos && !all
                ? t("No photos in the library yet.")
                : t("Nothing of this kind in the library yet.")}
          </p>
        }
      >
        {(l) => (
          <ul className="grid grid-cols-3 gap-2 sm:grid-cols-4 lg:grid-cols-6">
            {shown(l).map((a) => {
              const on = chosen.includes(a.id);
              return (
                <li key={a.id} className="min-w-0">
                  {library && kind === "audio" ? (
                    <Waveform peaks={a.meta.waveform ?? []} />
                  ) : (
                    <Thumb asset={a} />
                  )}
                  {library && a.duration_ms != null && (
                    <span className="text-xs text-mute nums">{(a.duration_ms / 1000).toFixed(1)} s</span>
                  )}
                  <div className="mt-1 flex min-w-0 items-center gap-1.5">
                    <Checkbox
                      checked={on}
                      hideLabel
                      onChange={(v) =>
                        onChange(
                          one ? (v ? [a.id] : []) : v ? [...chosen, a.id] : chosen.filter((x) => x !== a.id),
                        )
                      }
                      label={a.name}
                    />
                    <span className="truncate text-xs text-fg2" title={a.name} aria-hidden>
                      {a.name}
                    </span>
                  </div>
                </li>
              );
            })}
          </ul>
        )}
      </Load>
    </fieldset>
  );
}

/** Evenly sampled peaks produced by the analyser. */
export function Waveform({ peaks, compact = false }: { peaks: number[]; compact?: boolean }) {
  if (!peaks.length)
    return (
      <div className="flex h-12 items-center justify-center rounded-md bg-inner text-sm text-mute">
        {t("Sound")}
      </div>
    );
  const count = Math.min(peaks.length, compact ? 100 : 40);
  const bars = Array.from({ length: count }, (_, i) => peaks[Math.floor((i * peaks.length) / count)] ?? 0);
  return (
    <svg
      aria-hidden
      className={compact ? "h-6 w-full" : "h-12 w-full rounded-md bg-accent-soft text-accent-text"}
      viewBox={"0 0 " + bars.length * 2 + " 64"}
      preserveAspectRatio="none"
    >
      {bars.map((peak, i) => {
        const level = Math.max(1, peak / 9);
        return (
          <line key={i} x1={i * 2 + 1} x2={i * 2 + 1} y1={32 - level} y2={32 + level} stroke="currentColor" />
        );
      })}
    </svg>
  );
}

/** Lines of a list typed one per line. */
export function Lines({
  label,
  value,
  onChange,
  hint,
}: {
  label: string;
  value: string[];
  onChange: (v: string[]) => void;
  hint?: string;
}) {
  const [text, setText] = useState(value.join("\n"));
  return (
    <Field label={label} hint={hint ?? t("One per line.")} optional>
      <Textarea
        value={text}
        onChange={(e) => {
          setText(e.target.value);
          onChange(
            e.target.value
              .split("\n")
              .map((x) => x.trim())
              .filter(Boolean),
          );
        }}
      />
    </Field>
  );
}

const REVIEW: {
  action: ReviewAction;
  label: string;
  from: ContentProject["state"][];
  owner?: boolean;
  kind?: "primary" | "ghost";
}[] = [
  { action: "submit", label: "Send for review", from: ["draft", "changes_requested"], kind: "primary" },
  {
    action: "approve",
    label: "Approve",
    from: ["draft", "in_review", "changes_requested"],
    owner: true,
    kind: "primary",
  },
  { action: "request_changes", label: "Ask for changes", from: ["in_review"], owner: true },
  { action: "withdraw", label: "Back to draft", from: ["in_review", "approved"], kind: "ghost" },
  { action: "archive", label: "Archive", from: ["draft", "approved", "changes_requested"], kind: "ghost" },
  { action: "restore", label: "Bring back", from: ["archived"] },
];

/** Where a piece of work stands, and the review steps open to this device. */
export function ReviewBar({
  p,
  proof,
  collection = false,
}: {
  collection?: boolean;
  p: Pick<ContentProject, "id" | "version" | "state">;
  proof?: string;
}) {
  const decision = {
    id: p.id,
    expected_version: p.version,
    expected_state: p.state,
    expected_render_id: proof,
  };
  const can = useCan();
  // Approving is the owner's alone; the engine refuses it from anyone else.
  const owner = useOwner() === true;
  const [note, setNote] = useState("");
  const [asking, setAsking] = useState(false);
  const review = useAction("content.review", {
    quiet: true,
    onSuccess: (_, input) => {
      setAsking(false);
      setNote("");
      if (!proof)
        toast({ title: t(REVIEW.find((r) => r.action === input.action)?.label ?? "Done"), tone: "done" });
    },
  });
  const open = REVIEW.filter(
    (r) =>
      r.from.includes(p.state) &&
      (!r.owner || owner) &&
      !(proof && r.action === "archive") &&
      (!collection || ["archive", "restore", "withdraw"].includes(r.action)),
  );
  return (
    <section
      className="flex flex-col gap-2"
      aria-live={proof ? "polite" : undefined}
      aria-label={t("Review")}
    >
      <div className="flex flex-wrap items-center gap-x-3 gap-y-2">
        <StateLabel state={p.state} words={projectWords} />
        {p.state === "approved" && (
          <span className="text-sm text-fg2">{t("Any change sends it back to draft.")}</span>
        )}
        {can("content.review") && !asking && (
          <div className="flex flex-wrap gap-2">
            {open.map((r) => (
              <Button
                key={r.action}
                size="sm"
                kind={
                  r.kind === "primary" && (proof && owner ? r.action !== "approve" : r !== open[0])
                    ? "plain"
                    : (r.kind ?? "plain")
                }
                disabled={review.isPending}
                busy={review.isPending && review.variables?.action === r.action}
                onClick={() =>
                  r.action === "request_changes"
                    ? setAsking(true)
                    : review.mutate({ ...decision, action: r.action })
                }
              >
                {t(r.label)}
              </Button>
            ))}
          </div>
        )}
      </div>
      {asking && (
        <div className="flex max-w-xl flex-col gap-2">
          <Field label={t("What should change")}>
            <Input autoFocus value={note} onChange={(e) => setNote(e.target.value)} />
          </Field>
          <div className="flex gap-2">
            <Button
              size="sm"
              why={!note.trim() && t("Say what should change first")}
              onClick={() => review.mutate({ ...decision, action: "request_changes", note: note.trim() })}
            >
              {t("Ask for changes")}
            </Button>
            <Button size="sm" kind="ghost" onClick={() => setAsking(false)}>
              {t("Cancel")}
            </Button>
          </div>
        </div>
      )}
      {review.error && <ErrorNote error={review.error} />}
    </section>
  );
}

/** A calendar day as people write it ("19 December"), with the year only when it is not this year. */
export function day(iso: string): string {
  const [y, m, d] = iso.slice(0, 10).split("-").map(Number);
  if (!y || !m || !d) return iso;
  const at = new Date(y, m - 1, d);
  return new Intl.DateTimeFormat(locale(), {
    day: "numeric",
    month: "long",
    year: y === new Date().getFullYear() ? undefined : "numeric",
  }).format(at);
}
