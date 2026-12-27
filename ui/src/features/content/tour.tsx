/** Read-only walkthrough of the snapshot the owner was editing. The camera and controls
 * are the same code that ships inside the approved HTML, without running any HTML here. */
import { ArrowUpRight, LocateFixed, Minus, Plus, RotateCcw } from "lucide-react";
import { type KeyboardEvent, useId, useLayoutEffect, useRef, useState } from "react";
import { panorama, projectSpot, type View } from "../../../../crates/content/src/panorama.js";
import { t } from "@/i18n";
import { Button, Dialog, IconButton } from "@/kit";
import type { Room, Spot } from "./hotspots";
import { TourThumb, unavailable, usePhoto, usePreviewAsset } from "./tour-media";

export type Body = {
  property: string;
  area?: string | null;
  price?: string | null;
  rooms: Room[];
  details?: string[];
  disclosure?: string | null;
};
export type TourSnapshot = { body: Body; version: number; draft: boolean; room: Room; spot?: Spot };
type Camera = ReturnType<typeof panorama>;

export function Tour({
  snapshot,
  latest,
  close,
}: {
  snapshot: TourSnapshot;
  latest: number;
  close: () => void;
}) {
  const { body, version, draft } = snapshot;
  const { rooms } = body;
  const [stop, setStop] = useState({
    turn: 0,
    room: snapshot.room,
    start: snapshot.spot,
    photo: 0,
    around: !!snapshot.room.panorama,
  });
  const { room, start, photo, around } = stop;
  const current = rooms.indexOf(room);
  const photos = room.photos ?? [];
  const id = around ? room.panorama : photos[photo];
  const { asset, problem, warning } = usePreviewAsset(id ?? undefined, true);
  const stage = useRef<HTMLDivElement>(null);
  const nav = useRef<HTMLDivElement>(null);
  const thumbs = useRef<HTMLDivElement>(null);
  const cameraRef = useRef<Camera | null>(null);
  const focusRef = useRef<number | null>(null);
  const [active, setActive] = useState(false);
  const spots = (room.hotspots ?? []).filter((h) => rooms.some((r) => r.id === h.to));
  const find = useRef(0);
  const guide = useId();
  const stretch = !!(
    around &&
    asset?.width &&
    asset.height &&
    Math.abs(asset.width / asset.height - 2) > 0.1
  );
  useLayoutEffect(() => {
    for (const strip of [nav.current, thumbs.current]) {
      const choice = strip?.querySelector<HTMLElement>('[aria-current="true"]');
      if (strip && choice)
        strip.scrollLeft = choice.offsetLeft - (strip.clientWidth - choice.offsetWidth) / 2;
    }
    find.current = 0;
    focusRef.current = null;
    stage.current?.focus({ preventScroll: true });
  }, [stop, current]);
  const visit = (next: Room) =>
    setStop({ turn: stop.turn + 1, room: next, photo: 0, around: !!next.panorama, start: undefined });
  const choose = (index: number) => setStop({ ...stop, around: false, photo: index, start: undefined });
  const keys = (e: KeyboardEvent) => {
    if (e.ctrlKey || e.altKey || e.metaKey) return;
    if (e.key === "PageDown" || e.key === "PageUp")
      visit(rooms[(current + (e.key === "PageDown" ? 1 : -1) + rooms.length) % rooms.length]!);
    else if (!around && photos.length && ["ArrowLeft", "ArrowRight"].includes(e.key))
      choose((photo + (e.key === "ArrowRight" ? 1 : -1) + photos.length) % photos.length);
    else if (!cameraRef.current?.command(e.key)) return;
    stage.current?.focus({ preventScroll: true });
    e.preventDefault();
  };
  const property = body.property || t("Walkthrough");
  const area = body.area
    ?.split(",")
    .map((s) => s.trim())
    .filter((s) => s && !property.toLowerCase().includes(s.toLowerCase()))
    .join(", ");
  const provenance = asset?.provenance;
  const badge = [
    provenance?.virtually_staged && t("Virtually staged"),
    provenance?.origin === "generated"
      ? t("AI-generated image")
      : provenance?.synthetic && !provenance.virtually_staged && t("Includes AI edits"),
  ]
    .filter(Boolean)
    .join(" · ");
  return (
    <Dialog
      open
      onOpenChange={(o) => {
        if (!o) close();
      }}
      title={t("Preview tour")}
      width="lg"
      onOpenAutoFocus={(e) => {
        e.preventDefault();
        stage.current?.focus({ preventScroll: true });
      }}
    >
      <div role="group" className="flex flex-col gap-3 wrap-anywhere" onKeyDown={keys}>
        <div className="flex flex-wrap items-start justify-between gap-x-4 gap-y-1">
          <div className="min-w-0">
            <h2 className="font-semibold">{property}</h2>
            <p className="text-sm text-fg2">{[area, body.price].filter(Boolean).join(" · ")}</p>
          </div>
          <span className="text-sm text-fg2">
            {draft ? t("Unsaved changes to version {n}", { n: version }) : t("Version {n}", { n: version })}
          </span>
        </div>
        {latest > version && (
          <p role="status" className="text-sm">
            {t("A newer version was saved. This preview has stayed on your version.")}
          </p>
        )}
        <div
          ref={nav}
          role="group"
          aria-label={t("Rooms")}
          className="relative flex gap-2 overflow-x-auto py-1"
        >
          {rooms.map((r, i) => (
            <Button
              key={i}
              size="sm"
              kind={r === room ? "primary" : "plain"}
              aria-current={r === room}
              className="max-w-[90%] rounded-full"
              onClick={() => visit(r)}
            >
              <span className="truncate">{r.name || t("Room {n}", { n: i + 1 })}</span>
            </Button>
          ))}
        </div>
        <div
          ref={stage}
          role="group"
          aria-label={t("Room view · {room}", { room: room.name })}
          aria-describedby={around && active ? guide : undefined}
          tabIndex={0}
          className="relative aspect-video w-full overflow-hidden rounded-xl bg-inner text-fg max-[600px]:aspect-[4/3]"
        >
          {asset ? (
            <Scene
              key={JSON.stringify([stop.turn, around, asset.id])}
              id={asset.id}
              cameraRef={cameraRef}
              focusRef={focusRef}
              ready={setActive}
              start={start}
              spots={spots}
              rooms={rooms}
              visit={visit}
              photo={around ? undefined : t("{room}, photo {n}", { room: room.name, n: photo + 1 })}
            />
          ) : (
            <Message text={problem} />
          )}
          {badge && (
            <span className="pointer-events-none absolute top-2 left-2 max-w-[92%] rounded-md border border-wait-ring bg-wait-soft px-2 py-1 text-sm font-semibold text-wait-strong shadow">
              {badge}
            </span>
          )}
        </div>
        <div className="flex flex-wrap items-center gap-2">
          {room.panorama && !!photos.length && (
            <Button size="sm" onClick={() => setStop({ ...stop, around: !around, start: undefined })}>
              {around ? t("Show photos") : t("Show 360 view")}
            </Button>
          )}
          {around && active && (
            <>
              <div className="flex items-center gap-1">
                <IconButton
                  kind="plain"
                  size="sm"
                  icon={Minus}
                  label={t("Zoom out")}
                  onClick={() => cameraRef.current?.command("-")}
                />
                <IconButton
                  kind="plain"
                  size="sm"
                  icon={Plus}
                  label={t("Zoom in")}
                  onClick={() => cameraRef.current?.command("+")}
                />
                <IconButton
                  kind="plain"
                  size="sm"
                  icon={RotateCcw}
                  label={t("Reset view")}
                  onClick={() => cameraRef.current?.command("Home")}
                />
              </div>
              {spots.length > 0 && (
                <Button
                  size="sm"
                  icon={LocateFixed}
                  onClick={() => {
                    const next = find.current++ % spots.length;
                    focusRef.current = next;
                    cameraRef.current?.face(spots[next]!);
                  }}
                >
                  {t("Find a spot")}
                </Button>
              )}
            </>
          )}
          {!around && photos.length > 1 && (
            <div ref={thumbs} className="relative flex min-w-0 gap-1 overflow-x-auto">
              {photos.map((item, i) => (
                <button
                  type="button"
                  key={i}
                  aria-label={t("Photo {n}", { n: i + 1 })}
                  aria-current={i === photo}
                  onClick={() => choose(i)}
                  className="shrink-0 rounded-lg border-2 border-transparent aria-[current=true]:border-accent"
                >
                  <TourThumb id={item} />
                </button>
              ))}
            </div>
          )}
        </div>
        {asset && (warning || stretch) && (
          <div role="status" className="rounded-lg border border-line bg-inner px-3 py-2 text-sm">
            {warning && <p>{warning}</p>}
            {stretch && <p>{t("This view may stretch. Use a photo twice as wide as it is tall.")}</p>}
          </div>
        )}
        {around && active && (
          <p className="text-sm text-fg2" id={guide}>
            {t("Drag or use the arrow keys to look around. Use + or − to zoom and Home to reset.")}
          </p>
        )}
        {asset?.rights.attribution && <p className="text-sm text-fg2">{asset.rights.attribution}</p>}
        {room.note && (
          <p className="text-sm" aria-live="polite">
            {room.note}
          </p>
        )}
        {!!body.details?.length && (
          <ul className="list-inside list-disc text-sm text-fg2">
            {body.details.map((detail, i) => (
              <li key={i}>{detail}</li>
            ))}
          </ul>
        )}
        {body.disclosure && <p className="text-sm text-fg2">{body.disclosure}</p>}
      </div>
    </Dialog>
  );
}

function Message({ text }: { text: string | null }) {
  return (
    <div className="grid h-full place-items-center p-4 text-center text-sm" role="status">
      {text}
    </div>
  );
}

function Scene({
  id,
  cameraRef,
  focusRef,
  ready,
  start,
  spots,
  rooms,
  visit,
  photo,
}: {
  id: string;
  cameraRef: { current: Camera | null };
  focusRef: { current: number | null };
  ready: (active: boolean) => void;
  start?: Spot;
  spots: Spot[];
  rooms: Room[];
  visit: (room: Room) => void;
  photo?: string;
}) {
  const image = usePhoto(id);
  const host = useRef<HTMLDivElement>(null);
  const [frame, setFrame] = useState<{ camera: View; aspect: number } | null>(null);
  const [failed, setFailed] = useState(false);
  useLayoutEffect(() => {
    if (!host.current || !image || photo) return;
    try {
      const scene = panorama(host.current, image, {
        initial: start,
        onMove: (camera, aspect) => setFrame({ camera, aspect }),
      });
      cameraRef.current = scene;
      ready(true);
      return () => {
        scene.destroy();
        cameraRef.current = null;
        ready(false);
      };
    } catch {
      queueMicrotask(() => setFailed(true));
    }
  }, [image, photo, start, cameraRef, ready]);
  useLayoutEffect(() => {
    if (!frame || focusRef.current === null) return;
    host.current?.parentElement
      ?.querySelector<HTMLButtonElement>('[data-spot="' + focusRef.current + '"]')
      ?.focus({ preventScroll: true });
    focusRef.current = null;
  }, [focusRef, frame]);
  if (!image || failed)
    return <Message text={image === null || failed ? unavailable() : t("Opening photo…")} />;
  if (photo) return <img alt={photo} src={image.src} className="size-full object-contain" />;
  return (
    <>
      <div ref={host} className="absolute inset-0 cursor-grab touch-none active:cursor-grabbing" />
      {frame &&
        spots.map((spot, i) => {
          const at = projectSpot(spot, frame.camera, frame.aspect);
          if (!at) return null;
          const target = rooms.find((r) => r.id === spot.to)!;
          const label = spot.label || t("Go to {room}", { room: target.name });
          return (
            <button
              key={i}
              type="button"
              title={label}
              data-spot={i}
              onClick={() => visit(target)}
              className="absolute flex max-w-[75%] -translate-x-1/2 -translate-y-1/2 items-center gap-1.5 rounded-full border-2 border-on-selected bg-selected px-3 py-1.5 text-sm font-semibold text-on-selected shadow-lg focus:z-10"
              style={{ left: at[0] + "%", top: at[1] + "%" }}
            >
              <ArrowUpRight size={16} aria-hidden className="shrink-0" />
              <span className="truncate">{label}</span>
            </button>
          );
        })}
    </>
  );
}
