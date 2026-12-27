import { RotateCcw } from "lucide-react";
import { useState } from "react";
import type { Adjust, Asset, Rect } from "@/contracts";
import { useAction, useOp } from "@/engine";
import { t } from "@/i18n";
import { Button, Dialog, ErrorNote, Field, Segmented, Select, Waiting } from "@/kit";
import { go, useQueryValue } from "@/shell/router";
import { useCan } from "@/shell/role";
import { Canvas } from "./canvas";
import { Pick, TOPICS } from "./common";
import { PhotoAdjustments, Range, type PhotoLayer } from "./layer-style";
import { formats } from "./starts";

export function PhotoEditor({ close, cutout = false }: { close: () => void; cutout?: boolean }) {
  const [id, pick] = useState("");
  const can = useCan();
  const source = useOp("content.asset_get", { id }, { enabled: !!id, topics: TOPICS });
  const asset = source.data?.asset;
  if (
    id &&
    !source.error &&
    asset?.id === id &&
    asset.state === "active" &&
    asset.kind === "image" &&
    asset.width &&
    asset.height
  )
    return (
      <Edit
        key={asset.id + asset.sha256}
        asset={asset}
        close={close}
        change={() => pick("")}
        cutout={cutout}
      />
    );
  return (
    <Dialog
      open
      width="lg"
      title={t("Photo editor")}
      about={
        can("content.asset_import")
          ? t("Choose a picture. Adding files saves them to this workspace’s library, even if you cancel.")
          : t("Choose a picture from the workspace library.")
      }
      onOpenChange={(o) => !o && close()}
      actions={
        <Button kind="ghost" onClick={close}>
          {t("Cancel")}
        </Button>
      }
    >
      {id &&
        (source.error ? (
          <ErrorNote error={source.error} onRetry={() => void source.refetch()} />
        ) : source.isPending ? (
          <Waiting />
        ) : (
          <p role="status" className="mb-3 text-sm">
            {t("That photo is unavailable. Choose another.")}
          </p>
        ))}
      <Pick
        library
        one
        label={t("Choose a photo")}
        chosen={id ? [id] : []}
        onChange={(ids) => pick(ids[0] ?? "")}
      />
    </Dialog>
  );
}

const whole = { x: 0, y: 0, w: 1, h: 1 };
const defaults = {
  format: "original",
  fit: "cover" as "cover" | "contain",
  zoom: 100,
  left: 50,
  top: 50,
  adjust: {} as Adjust,
  remove_background: false,
};

// Expand the photo beyond the frame to pan the crop without destroying the original.
// The preview renderer permits layers up to three times the canvas in either direction.
function frame(ratio: number, settings: typeof defaults): Rect {
  if (settings.fit === "contain") return whole;
  const w = Math.min(3, (Math.max(1, ratio) * settings.zoom) / 100);
  const h = Math.min(3, (Math.max(1, 1 / ratio) * settings.zoom) / 100);
  return { x: ((1 - w) * settings.left) / 100, y: ((1 - h) * settings.top) / 100, w, h };
}

function Edit({
  asset,
  close,
  change,
  cutout,
}: {
  asset: Asset;
  close: () => void;
  change: () => void;
  cutout: boolean;
}) {
  const [tool] = useQueryValue("tool");
  const [settings, write] = useState(defaults);
  const update = (patch: Partial<typeof defaults>) => write((old) => ({ ...old, ...patch }));
  const [view, switchView] = useState<"before" | "after">("after");
  const [ready, shown] = useState("");
  const presets = useOp("content.presets", {}, { topics: TOPICS });
  const sizes = formats().flatMap((f) => {
    const p = presets.data?.find((x) => x.id === f.value);
    return p ? [{ ...f, width: p.width, height: p.height }] : [];
  });
  const source = { width: asset.width!, height: asset.height! };
  const normal = {
    ...source,
    background: "transparent",
    steps: [{ op: "image", asset_id: asset.id, rect: whole }],
  };
  const shape = sizes.find((s) => s.value === settings.format);
  const width = shape?.width ?? source.width;
  const height = shape?.height ?? source.height;
  const rect = frame((source.width * height) / (source.height * width), settings);
  const layer: PhotoLayer = {
    op: "image",
    asset_id: asset.id,
    rect,
    fit: settings.fit,
    adjust: settings.adjust,
    remove_background: settings.remove_background,
  };
  const body = { ...normal, ...(shape ? { preset: shape.value } : {}), width, height, steps: [layer] };
  const original = view === "before";
  const save = useAction("content.project_save", { quiet: true });
  const why = original
    ? t("Switch to After to check your changes")
    : ready !== JSON.stringify(body)
      ? t("Wait for the edited preview")
      : false;
  return (
    <Dialog
      open
      width="lg"
      title={t("Photo editor")}
      onOpenChange={(open) => {
        if (!open && !save.isPending) close();
      }}
      about={t("Save an editable design. Your original stays in the library.")}
      actions={
        <>
          <Button kind="ghost" disabled={save.isPending} onClick={close}>
            {t("Cancel")}
          </Button>
          <Button
            kind="primary"
            busy={save.isPending}
            why={why}
            onClick={() => {
              if (why || save.isPending) return;
              save.mutate(
                { kind: "design", title: t("Edit of {name}", { name: asset.name.slice(0, 90) }), body },
                {
                  onSuccess: (project) =>
                    go("/content/projects/" + encodeURIComponent(project.id), { replace: !!tool }),
                },
              );
            }}
          >
            {t("Save as design")}
          </Button>
        </>
      }
    >
      <div className="grid min-w-0 items-start gap-4 sm:grid-cols-[minmax(0,1fr)_minmax(0,17rem)]">
        <div className="flex min-w-0 flex-col gap-3 sm:sticky sm:top-0">
          <div className="flex flex-wrap items-center justify-between gap-2">
            <Segmented
              label={t("Compare photo")}
              value={view}
              onChange={(next) => {
                if (next !== view) {
                  shown("");
                  switchView(next);
                }
              }}
              options={[
                { value: "before", label: t("Before") },
                { value: "after", label: t("After") },
              ]}
            />
            <span className="text-xs text-fg2 nums">
              {original ? source.width : width} × {original ? source.height : height} px
            </span>
          </div>
          <div className="flex min-h-44 items-center justify-center overflow-hidden rounded-xl border border-line bg-inner p-3 [--poster-height:12rem] sm:min-h-72 sm:[--poster-height:min(42vh,21rem)] [background-image:radial-gradient(color-mix(in_srgb,currentColor_14%,transparent)_1px,transparent_1px)] [background-size:12px_12px]">
            <Canvas
              key={view}
              presentation="poster"
              body={original ? normal : body}
              title={original ? t("Original photo") : t("Edited photo")}
              onShown={original ? undefined : shown}
            />
          </div>
          <div className="flex items-center justify-between gap-2">
            <span className="truncate text-xs text-fg2" dir="auto" title={asset.name}>
              {asset.name}
            </span>
            <Button kind="ghost" size="sm" onClick={change} disabled={save.isPending}>
              {t("Change photo")}
            </Button>
          </div>
        </div>
        <fieldset className="flex min-w-0 flex-col gap-3" disabled={save.isPending || original}>
          <Field label={t("Size")}>
            <Select
              value={settings.format}
              onChange={(format) => update({ format })}
              options={[
                { value: "original", label: t("Original size") },
                ...sizes.map((s) => ({
                  value: s.value,
                  label: s.label + " · " + s.width + " × " + s.height,
                })),
              ]}
            />
          </Field>
          {presets.error && <ErrorNote error={presets.error} onRetry={() => void presets.refetch()} />}
          <Segmented
            className="h-auto! flex-wrap"
            value={settings.fit}
            label={t("Fit image")}
            onChange={(fit) => update({ fit })}
            options={[
              { value: "cover", label: t("Crop to fill") },
              { value: "contain", label: t("Show whole image") },
            ]}
          />
          {settings.fit === "cover" && (
            <div className="space-y-2">
              <Range
                label={t("Zoom")}
                value={settings.zoom}
                min={100}
                percent
                reset={100}
                max={250}
                change={(zoom) => update({ zoom })}
              />
              {rect.w > 1 && (
                <Range
                  label={t("Horizontal position")}
                  value={settings.left}
                  percent
                  reset={50}
                  change={(left) => update({ left })}
                />
              )}
              {rect.h > 1 && (
                <Range
                  label={t("Vertical position")}
                  value={settings.top}
                  percent
                  reset={50}
                  change={(top) => update({ top })}
                />
              )}
            </div>
          )}
          <div className={cutout ? "order-first" : undefined}>
            <PhotoAdjustments
              layer={layer}
              cutout={cutout}
              put={(next) =>
                update({ adjust: next.adjust ?? {}, remove_background: !!next.remove_background })
              }
            />
          </div>
          <Button
            className="self-start"
            kind="ghost"
            icon={RotateCcw}
            size="sm"
            onClick={() => write(defaults)}
          >
            {t("Reset edits")}
          </Button>
        </fieldset>
      </div>
      {save.error && <ErrorNote error={save.error} />}
    </Dialog>
  );
}
