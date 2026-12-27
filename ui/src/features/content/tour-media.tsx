/** Visitors only see library images. Never feed a room field to src, HTML or a script. */
import { Maximize2 } from "lucide-react";
import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { panorama } from "../../../../crates/content/src/panorama.js";
import { useHasAll, useOp } from "@/engine";
import { t } from "@/i18n";
import { useCan } from "@/shell/role";
import { useAssetFile } from "./assets";
import { Thumb, TOPICS } from "./common";
import type { Spot } from "./hotspots";

const raster = ["image/jpeg", "image/png", "image/webp"];
export const unavailable = () => t("This photo is unavailable. Check it in the library.");

export function usePreviewAsset(id: string | undefined, full = false) {
  const can = useCan();
  const available = useHasAll([
    "content.asset_get",
    "content.rights_check",
    full ? "content.asset_link" : "content.thumbnail",
  ]);
  const allowed =
    available &&
    can("content.asset_get") &&
    can("content.rights_check") &&
    (full ? can("content.asset_link") : can("content.thumbnail"));
  const options = { enabled: !!id && allowed, topics: TOPICS };
  const item = useOp("content.asset_get", { id: id ?? "" }, options);
  const internal = useOp(
    "content.rights_check",
    { asset_ids: [id ?? ""], use: "internal" },
    { ...options, every: full ? 30000 : undefined },
  );
  const web = useOp(
    "content.rights_check",
    { asset_ids: [id ?? ""], use: "web" },
    { ...options, enabled: options.enabled && full, every: 30000 },
  );
  const a = item.data?.asset;
  const problem = (() => {
    if (!id) return t("This room has no photo.");
    if (!allowed) return t("This device cannot preview this photo.");
    if (item.error || (a && (a.kind !== "image" || !raster.includes(a.mime)))) return unavailable();
    if (internal.error) return t("Could not check permission to show this photo.");
    if (internal.data?.some((p) => p.blocking))
      return t("Permission to show this photo is missing or has ended.");
    if (a?.state === "archived") return t("Restore this photo in the library to preview it here.");
    return a && internal.data ? null : t("Opening photo…");
  })();
  const warning =
    web.error || !web.data
      ? t("Web permissions are unverified.")
      : web.data.some((p) => p.blocking)
        ? t("Preview only. Check web permissions in the library.")
        : web.data.length
          ? t("Check the photo credit in the library.")
          : null;
  return { asset: problem ? null : a, problem, warning };
}

/** A link and object URL live only as long as the active image. The caller keys by image. */
export function usePhoto(id: string) {
  const file = useAssetFile();
  const [read] = useState(() => file);
  const [image, setImage] = useState<HTMLImageElement | null>();
  useEffect(() => {
    const controller = new AbortController();
    const { signal } = controller;
    let url: string | undefined;
    const load = async () => {
      const bytes = await read(id, false, signal);
      if (signal.aborted) return;
      if (!raster.includes(bytes.type)) return setImage(null);
      const img = new Image();
      img.src = url = URL.createObjectURL(bytes);
      await img.decode();
      if (!signal.aborted) setImage(img);
    };
    void load().catch(() => {
      if (!signal.aborted) setImage(null);
    });
    return () => {
      controller.abort();
      if (url) URL.revokeObjectURL(url);
    };
  }, [id, read]);
  return image;
}

export function TourThumb({ id }: { id: string }) {
  const { asset } = usePreviewAsset(id);
  return asset ? <Thumb asset={asset} small /> : <span className="block size-10 rounded-md bg-inner" />;
}

function TileView({ source, spot }: { source: string; spot: Spot }) {
  const host = useRef<HTMLSpanElement>(null);
  const [image, setImage] = useState<HTMLImageElement | null>();
  const view = useRef<ReturnType<typeof panorama> | null>(null);
  useLayoutEffect(() => {
    if (!image || !host.current) return;
    try {
      const scene = panorama(host.current, image, { tile: true });
      view.current = scene;
      return () => {
        scene.destroy();
        view.current = null;
      };
    } catch {
      queueMicrotask(() => setImage(null));
    }
  }, [image]);
  useLayoutEffect(() => view.current?.face(spot), [spot, image]);
  return (
    <>
      <img
        hidden
        alt=""
        src={source}
        onLoad={(e) => setImage(e.currentTarget)}
        onError={() => setImage(null)}
      />
      <span ref={host} className="absolute inset-0" />
      {image === null && <span>{unavailable()}</span>}
    </>
  );
}

/** A small view made from the same thumbnail as the editor. Full images only load on demand. */
export function VisitorTile({
  id,
  spot,
  label,
  visit,
}: {
  id: string;
  spot: Spot;
  label: string;
  visit: () => void;
}) {
  const { asset, problem } = usePreviewAsset(id);
  const pic = useOp("content.thumbnail", { id }, { enabled: !!asset?.meta.thumb, topics: TOPICS });
  const thumb = asset && pic.data && raster.includes(pic.data.mime) ? pic.data : null;
  return (
    <button type="button" onClick={visit} className="group w-full text-left">
      <span className="relative flex aspect-video items-center justify-center overflow-hidden rounded-lg border border-line bg-inner text-xs">
        {thumb && <TileView key={id} source={"data:" + thumb.mime + ";base64," + thumb.base64} spot={spot} />}
        {!thumb && (
          <span className="absolute inset-x-2 top-2 text-center text-fg2">
            {problem ?? t("Open the tour to see this view.")}
          </span>
        )}
        <span className="relative max-w-[90%] truncate rounded-full border border-on-selected bg-selected px-3 py-1.5 text-on-selected shadow">
          {label}
        </span>
      </span>
      <span className="mt-1.5 inline-flex items-center gap-1.5 text-sm font-medium text-accent-text group-hover:underline">
        <Maximize2 aria-hidden size={14} />
        {t("Preview from this spot")}
      </span>
    </button>
  );
}
