/** The campaign's contact sheet. Tiles, review and the ZIP all use the same
 * production attempt for the current version, size and file type. */
import { ChevronLeft, ChevronRight, FileText, PlayCircle, Pencil } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import type { CarouselCopy } from "./carousel-summary";
import { PackSection } from "./campaign-pack";
import type { CampaignProof, ContentProject } from "@/contracts";
import { useAction, useOp } from "@/engine";
import { t } from "@/i18n";
import { said } from "@/i18n/said";
import {
  Button,
  Dialog,
  ErrorNote,
  confirm,
  Field,
  Input,
  Section,
  Spinner,
  StateLabel,
  Textarea,
  Waiting,
  toast,
} from "@/kit";
import { go } from "@/shell/router";
import { useCan } from "@/shell/role";
import { PostDraft, usePostDraft, type Handoff } from "./post-draft";
import { Download, Player } from "./assets";
import type { Piece } from "./campaign";
import { day, ReviewBar, ThumbOf, TOPICS } from "./common";
import { Retry } from "./export-set";
import { projectWords, renderWords } from "./words";

type Tile = { piece: Piece; preset: string; project: string; label: string; proof?: CampaignProof };
type Ready = Tile & { proof: CampaignProof; renderId: string; assetId: string };

function ready(tile: Tile): Ready | null {
  const proof = tile.proof;
  const file = proof?.render;
  if (
    !proof ||
    proof.project_id !== tile.project ||
    !file ||
    file.project_version !== proof.version ||
    file.project_id !== tile.project ||
    file.preset !== tile.preset ||
    file.state !== "done" ||
    !file.asset_id
  )
    return null;
  return { ...tile, proof, renderId: file.id, assetId: file.asset_id };
}

export function CampaignPieces({
  p,
  pieces,
  carousel,
  channel,
}: {
  p: ContentProject;
  pieces: Piece[];
  carousel?: CarouselCopy;
  channel: (key: string) => string;
}) {
  const can = useCan();
  const cal = useOp(
    "content.campaign_calendar",
    { id: p.id },
    { topics: TOPICS, enabled: pieces.length > 0 },
  );
  const presets = useOp("content.presets", {}, { topics: TOPICS, enabled: pieces.length > 0 });
  const [editing, edit] = useState<{ piece: Piece; project: ContentProject }>();
  const [selected, select] = useState("");
  const [draft, handOver] = useState<Handoff>();
  const mayDraft = usePostDraft();
  const pageNumber = useRef<HTMLSpanElement>(null);
  const [notes, setNotes] = useState<string[]>([]);
  const produce = useAction("content.campaign_produce", {
    quiet: true,
    onSuccess: (r) => {
      setNotes(r.notes);
      if (r.renders.length)
        toast({
          title: t("Creating campaign assets. Review each file when it’s ready."),
          tone: "done",
        });
    },
  });
  const groups = pieces.map((piece) => {
    const entry = cal.data?.find((e) => e.piece_id === piece.id);
    const tiles = Object.entries(piece.projects ?? {}).map(([preset, project]): Tile => {
      const size = presets.data?.find((s) => s.id === preset);
      const proof = entry?.proofs?.[preset];
      const label = size
        ? t("{name}, {w} by {h}", { name: said(size.title), w: size.width, h: size.height })
        : preset;
      return { piece, project, preset, label, proof: proof?.project_id === project ? proof : undefined };
    });
    return { piece, tiles };
  });

  const all = groups.flatMap((g) => g.tiles);
  const files = all.map(ready).filter((row): row is Ready => !!row);
  const open = all.find((a) => a.proof && a.proof.state !== "approved" && a.proof.state !== "archived");
  const approved = files.filter((x) => x.proof.state === "approved").map((x) => x.renderId);
  const total = groups.reduce((n, g) => n + Math.max(g.piece.formats?.length ?? 0, g.tiles.length, 1), 0);
  const making = all.some(
    (x) => x.proof?.render?.state === "queued" || x.proof?.render?.state === "rendering",
  );
  const index = files.findIndex((x) => x.renderId === selected);
  const current = files[index];
  const close = () => select("");
  const stage =
    !carousel && mayDraft
      ? (file: Ready) => {
          close();
          handOver({
            campaign: p.id,
            version: p.version,
            piece: file.piece.id,
            format: file.preset,
            render: file.renderId,
            asset: file.assetId,
            label: file.label,
          });
        }
      : undefined;
  const show = (n: number) => {
    const tile = files[n];
    if (tile) select(tile.renderId);
  };
  useEffect(() => {
    if (!selected) return;
    const move = (e: KeyboardEvent) => {
      if (
        e.defaultPrevented ||
        e.ctrlKey ||
        e.altKey ||
        e.shiftKey ||
        e.metaKey ||
        !(e.target instanceof HTMLElement) ||
        e.target.closest("input,textarea,video,[contenteditable=true]") ||
        e.target.closest("[role=dialog]") !== pageNumber.current?.closest("[role=dialog]")
      )
        return;
      const step = e.key === "ArrowRight" ? 1 : e.key === "ArrowLeft" ? -1 : 0;
      if (step) {
        e.preventDefault();
        show(index + step);
      }
    };
    document.addEventListener("keydown", move);
    return () => document.removeEventListener("keydown", move);
  });
  if (!pieces.length) return null;
  const may = can("content.campaign_produce");
  const canSee = can("content.asset_get") && can("content.asset_link");
  const nextSlide = files.find((file) => file.proof.state !== "approved" && file.proof.state !== "archived");
  const refresh = async () => {
    if (
      carousel &&
      approved.length &&
      !(await confirm({
        title: t("Replace the carousel files?"),
        about: t(
          "New images use the latest designs and brand. Review every replacement before downloading another ZIP.",
        ),
        action: t("Replace files"),
      }))
    )
      return;
    produce.mutate({ project_id: p.id });
  };
  return (
    <>
      <Section
        title={carousel ? t("Slides") : t("Campaign assets")}
        aside={
          <div className="flex flex-wrap gap-2">
            {carousel && canSee && nextSlide && (
              <Button kind="primary" size="sm" onClick={() => select(nextSlide.renderId)}>
                {t("Review slides")}
              </Button>
            )}
            {!carousel && open && (
              <Button kind="primary" size="sm" onClick={() => go("/content/projects/" + open.project)}>
                {t("Review assets")}
              </Button>
            )}
            {may && (
              <Button
                size="sm"
                kind={all.length ? "plain" : "primary"}
                busy={produce.isPending}
                disabled={making || cal.isPending || !!cal.error}
                onClick={() => void refresh()}
              >
                {all.length ? t("Refresh files") : t("Create assets")}
              </Button>
            )}
          </div>
        }
      >
        {all.length > 0 && may && (
          <p className="mb-3 text-sm text-mute">
            {carousel
              ? t("Refresh all files to apply the latest brand. New files need a fresh review.")
              : t("Refresh to use the latest designs. Your edits and approvals stay in place.")}
          </p>
        )}
        {cal.error && <ErrorNote error={cal.error} onRetry={() => void cal.refetch()} />}
        {produce.error && <ErrorNote error={produce.error} />}
        {!!notes.length && (
          <ul className="mb-3 text-sm text-fg2">
            {notes.map((n, i) => (
              <li key={i}>{said(n)}</li>
            ))}
          </ul>
        )}
        <div className="grid gap-4">
          {groups.map(({ piece, tiles }, index) => (
            <article
              key={piece.id}
              className="grid gap-4 rounded-xl border border-line bg-surface p-4 lg:grid-cols-[minmax(11rem,1fr)_2fr]"
            >
              <div className="min-w-0 space-y-2 wrap-anywhere">
                <div className="flex flex-wrap items-center gap-2 text-sm text-fg2">
                  {piece.channel && (
                    <span className="rounded-md bg-inner px-2 py-1 font-medium">
                      {channel(piece.channel)}
                    </span>
                  )}
                  {piece.publish_on && <span>{day(piece.publish_on)}</span>}
                </div>
                <h3 className="text-base font-semibold">
                  {carousel ? t("Slide {n}", { n: index + 1 }) : piece.title}
                </h3>
                {carousel && may && tiles.some(({ proof }) => proof && !proof.render) && (
                  <Button
                    size="sm"
                    busy={produce.isPending}
                    disabled={making || !!cal.error}
                    onClick={() => produce.mutate({ project_id: p.id, piece_ids: [piece.id] })}
                  >
                    {t("Refresh this slide")}
                  </Button>
                )}
                {carousel?.alt[piece.id] && <p className="text-sm text-fg2">{carousel.alt[piece.id]}</p>}
                {piece.post_text && <p className="whitespace-pre-line text-sm text-fg2">{piece.post_text}</p>}
                {!carousel && can("content.project_save") && (
                  <Button size="sm" icon={Pencil} kind="ghost" onClick={() => edit({ piece, project: p })}>
                    {t("Caption and date")}
                  </Button>
                )}
              </div>
              {tiles.length ? (
                <ul
                  className="grid min-w-0 grid-cols-[repeat(auto-fit,minmax(min(100%,12rem),1fr))] gap-3"
                  aria-label={t("Sizes of {title}", { title: piece.title })}
                >
                  {tiles.map((tile) => (
                    <TileView
                      key={tile.preset}
                      tile={tile}
                      loading={cal.isPending}
                      onPreview={canSee ? select : undefined}
                      stage={stage}
                    />
                  ))}
                </ul>
              ) : (
                <div className="flex flex-wrap items-center gap-2 text-sm text-mute">
                  <span>{t("Not made yet")}</span>
                  {piece.formats?.map((f) => (
                    <span className="rounded-lg border border-line px-3 py-2" key={f}>
                      {said(presets.data?.find((x) => x.id === f)?.title ?? f)}
                    </span>
                  ))}
                </div>
              )}
            </article>
          ))}
        </div>
      </Section>
      {can("content.campaign_pack") && (
        <PackSection
          carousel={!!carousel}
          p={p}
          approved={approved}
          total={total}
          blocked={!!cal.error || cal.isPending}
        />
      )}
      {draft && mayDraft && <PostDraft source={draft} close={() => handOver(undefined)} />}
      {editing && <PostEditor {...editing} close={() => edit(undefined)} />}
      {selected && canSee && (
        <Dialog
          open
          title={
            carousel && current
              ? t("Slide {n}", { n: pieces.findIndex((piece) => piece.id === current.piece.id) + 1 })
              : (current?.piece.title ?? t("Review"))
          }
          about={current?.label}
          width="lg"
          onOpenChange={(v) => !v && close()}
          actions={
            <>
              {current && (
                <Button kind="ghost" size="sm" onClick={() => go("/content/projects/" + current.project)}>
                  {t("Open editor")}
                </Button>
              )}
              <Button size="sm" icon={ChevronLeft} onClick={() => show(index - 1)} disabled={index < 1}>
                {t("Previous")}
              </Button>
              <span ref={pageNumber} className="nums self-center text-sm text-mute">
                {current ? t("{n} of {total}", { n: index + 1, total: files.length }) : null}
              </span>
              <Button
                size="sm"
                icon={ChevronRight}
                onClick={() => show(index + 1)}
                disabled={index + 1 >= files.length}
              >
                {t("Next")}
              </Button>
            </>
          }
        >
          {current && !cal.error ? (
            <ProofViewer key={current.renderId} item={current} stage={stage} />
          ) : (
            <p role="alert">{t("This file changed. Reopen it from the campaign.")}</p>
          )}
        </Dialog>
      )}
    </>
  );
}

function TileView({
  tile,
  loading,
  onPreview,
  stage,
}: {
  stage?: (file: Ready) => void;
  tile: Tile;
  loading: boolean;
  onPreview?: (id: string) => void;
}) {
  const can = useCan();
  const { proof, project, label } = tile;
  const file = ready(tile);
  const render = proof?.render;
  const picture = file && (
    <div
      aria-hidden
      className="relative grid h-48 w-full place-items-center overflow-hidden rounded-lg bg-inner [&_img]:h-44 [&_img]:w-auto [&_img]:max-w-full [&_img]:rounded-sm [&_img]:border-0 [&_img]:object-contain [&_img]:shadow-xs"
    >
      {render?.format === "pdf" ? <FileText size={28} /> : <ThumbOf id={file.assetId} whole />}
      {render?.format === "mp4" && (
        <PlayCircle size={40} className="absolute rounded-full bg-surface shadow-xs" />
      )}
    </div>
  );
  return (
    <li className="flex min-w-0 flex-col gap-2">
      {file ? (
        onPreview ? (
          <button
            type="button"
            aria-label={t("Preview {name}", { name: label })}
            className="rounded-lg focus-visible:outline-2 focus-visible:outline-focus hover:ring-2 hover:ring-line-strong"
            onClick={() => onPreview(file.renderId)}
          >
            {picture}
          </button>
        ) : (
          picture
        )
      ) : (
        <div className="flex min-h-28 flex-col items-center justify-center gap-2 rounded-lg bg-inner px-3 text-center text-sm text-fg2">
          {loading || render?.state === "rendering" || render?.state === "queued" ? (
            <>
              <Spinner label={t("Being made")} />
              {render?.state === "rendering" && <span className="nums">{render.progress}%</span>}
            </>
          ) : render ? (
            <>
              <StateLabel state={render.state} words={renderWords} />
              {render.error && <p className="wrap-anywhere">{said(render.error)}</p>}
              {render.state === "failed" && can("content.render_retry") && <Retry id={render.id} />}
            </>
          ) : (
            <p>{proof ? t("Refresh files to see this version.") : t("No file available")}</p>
          )}
        </div>
      )}
      <button
        type="button"
        aria-label={label + (proof ? " " + t(projectWords[proof.state]![1]) : "")}
        onClick={() => go("/content/projects/" + project)}
        className="flex w-full flex-wrap items-center justify-between gap-1 rounded-md text-left text-sm focus-visible:outline-2 focus-visible:outline-focus hover:bg-hover"
      >
        <span className="font-medium">{label}</span>
        {proof && <StateLabel state={proof.state} words={projectWords} />}
      </button>
      {file && stage && file.proof.state === "approved" && render?.format === "jpeg" && (
        <Button size="sm" onClick={() => stage(file)}>
          {t("Add to Posts")}
        </Button>
      )}
    </li>
  );
}

function ProofViewer({ item, stage }: { item: Ready; stage?: (file: Ready) => void }) {
  const asset = useOp("content.asset_get", { id: item.assetId }, { topics: TOPICS });
  const [loaded, show] = useState(false);
  const a = asset.data?.asset;
  if (asset.error) return <ErrorNote error={asset.error} />;
  if (!a) return <Waiting />;
  const playable = a.kind === "image" || a.kind === "video";
  return (
    <div className="grid gap-4 sm:grid-cols-[minmax(0,1.35fr)_minmax(0,1fr)]">
      {playable ? (
        <div className="grid place-items-center rounded-lg bg-inner p-2">
          <Player asset={a} onReady={() => show(true)} />
        </div>
      ) : (
        <p>{t("Download this file to review it in full.")}</p>
      )}
      <div className="min-w-0 space-y-4">
        <div className="flex flex-wrap items-center justify-between gap-2 text-sm">
          <span className="text-mute">
            {t("Version {n}", { n: item.proof.version })} · {item.proof.render?.format.toUpperCase()}
          </span>
          <Download id={a.id} name={a.name} />
        </div>
        {item.piece.publish_on && <p className="text-sm text-mute">{day(item.piece.publish_on)}</p>}
        {item.piece.post_text && <p className="whitespace-pre-line wrap-anywhere">{item.piece.post_text}</p>}
        {loaded && (
          <ReviewBar
            key={item.proof.state}
            p={{ id: item.project, state: item.proof.state, version: item.proof.version }}
            proof={item.renderId}
          />
        )}
        {loaded && stage && a.kind === "image" && item.proof.state === "approved" && (
          <Button kind="primary" onClick={() => stage(item)}>
            {t("Add to Posts")}
          </Button>
        )}
      </div>
    </div>
  );
}

function PostEditor({ piece, project, close }: { piece: Piece; project: ContentProject; close: () => void }) {
  const [caption, setCaption] = useState(piece.post_text ?? "");
  const [date, setDate] = useState(piece.publish_on ?? "");
  const save = useAction("content.project_save", { quiet: true, onSuccess: close });
  const body = project.body as { pieces: Piece[] };
  const apply = () =>
    save.mutate({
      id: project.id,
      version: project.version,
      body: {
        ...body,
        pieces: body.pieces.map((x) =>
          x.id === piece.id ? { ...x, post_text: caption.trim() || null, publish_on: date || null } : x,
        ),
      },
      note: t("Changed the caption or date"),
    });
  return (
    <Dialog
      open
      title={t("Caption and date")}
      about={piece.title}
      onOpenChange={(v) => !v && !save.isPending && close()}
      actions={
        <>
          <Button kind="ghost" disabled={save.isPending} onClick={close}>
            {t("Cancel")}
          </Button>
          <Button kind="primary" busy={save.isPending} onClick={apply}>
            {t("Save")}
          </Button>
        </>
      }
    >
      <div className="space-y-4">
        <Field label={t("Post text")}>
          <Textarea rows={5} value={caption} onChange={(e) => setCaption(e.target.value)} />
        </Field>
        <Field
          label={t("Planned date")}
          optional
          hint={t(
            "File approvals stay in place. This updates the calendar and the next ZIP without posting.",
          )}
        >
          <Input type="date" value={date} onChange={(e) => setDate(e.target.value)} />
        </Field>
        {save.error && <ErrorNote error={save.error} />}
      </div>
    </Dialog>
  );
}
